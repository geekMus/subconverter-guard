use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use axum::http::HeaderMap;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::models::{BackendAction, BackendCapabilities};
use crate::parser::{ParsedSubRequest, decode_base64_loose};
use crate::upstream::Backend;

pub const ADAPTER_PROTOCOL_VERSION: u32 = 1;
const ADAPTER_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const ADAPTER_TOKEN_HEADER: &str = "x-subgate-token";

#[derive(Debug, Clone)]
pub struct AdapterAttemptError {
    pub outcome: &'static str,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AdapterConvertRequest<'a> {
    version: u32,
    path: &'a str,
    method: &'a str,
    query_raw: &'a str,
    target: &'a str,
    query: BTreeMap<String, Vec<String>>,
    urls: &'a [String],
    config: &'a str,
    user_agent: &'a str,
    client_ip: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdapterConvertResponse {
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    body_base64: Option<String>,
}

#[derive(Deserialize)]
struct AdapterCapabilitiesResponse {
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    features: Vec<String>,
}

fn query_map(query_raw: &str) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        let key = key.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        map.entry(key).or_default().push(value.trim().to_string());
    }
    map
}

fn safe_adapter_headers(headers: HashMap<String, String>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, value) in headers {
        let lower = name.trim().to_ascii_lowercase();
        if lower.is_empty()
            || lower.len() > 64
            || value.len() > 4096
            || !lower
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        {
            continue;
        }
        if matches!(
            lower.as_str(),
            "set-cookie"
                | "connection"
                | "keep-alive"
                | "proxy-authenticate"
                | "proxy-authorization"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
                | "content-length"
                | "location"
        ) {
            continue;
        }
        if matches!(
            lower.as_str(),
            "content-type"
                | "subscription-userinfo"
                | "profile-update-interval"
                | "content-disposition"
                | "content-language"
                | "cache-control"
        ) {
            out.push((lower, value));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn parse_convert_response(
    status: u16,
    text: &str,
) -> Result<(u16, Vec<(String, String)>, Vec<u8>), AdapterAttemptError> {
    if !(200..300).contains(&status) {
        return Err(AdapterAttemptError {
            outcome: "adapter_error",
            message: format!(
                "adapter HTTP {}: {}",
                status,
                text.chars().take(160).collect::<String>()
            ),
        });
    }
    let parsed: AdapterConvertResponse =
        serde_json::from_str(text).map_err(|error| AdapterAttemptError {
            outcome: "adapter_error",
            message: format!("adapter response JSON invalid: {error}"),
        })?;
    let response_status = parsed.status.unwrap_or(200);
    if !(100..=599).contains(&response_status) {
        return Err(AdapterAttemptError {
            outcome: "adapter_error",
            message: format!("adapter returned invalid status {response_status}"),
        });
    }
    let body = if let Some(encoded) = parsed.body_base64.filter(|v| !v.trim().is_empty()) {
        decode_base64_loose(encoded.trim()).ok_or_else(|| AdapterAttemptError {
            outcome: "adapter_error",
            message: "adapter bodyBase64 decode failed".into(),
        })?
    } else {
        parsed.body.unwrap_or_default().into_bytes()
    };
    if body.len() > ADAPTER_MAX_BODY_BYTES {
        return Err(AdapterAttemptError {
            outcome: "adapter_error",
            message: format!("adapter response body too large ({} bytes)", body.len()),
        });
    }
    Ok((
        response_status,
        safe_adapter_headers(parsed.headers),
        body,
    ))
}

/// 调用自定义转换器适配器的标准 /convert 接口。
#[allow(clippy::too_many_arguments)]
pub async fn call_adapter_convert(
    http: &Client,
    backend: &Backend,
    method: &str,
    path: &str,
    query_raw: &str,
    parsed: &ParsedSubRequest,
    headers: &HeaderMap,
    client_ip: &str,
    timeout_ms: u64,
) -> Result<(u16, Vec<(String, String)>, Vec<u8>), AdapterAttemptError> {
    let base = backend.url.trim_end_matches('/');
    let url = format!("{base}/convert");
    let user_agent = headers
        .get("user-agent")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let request = AdapterConvertRequest {
        version: ADAPTER_PROTOCOL_VERSION,
        path,
        method,
        query_raw,
        target: &parsed.target,
        query: query_map(query_raw),
        urls: &parsed.sub_urls,
        config: &parsed.config_url,
        user_agent,
        client_ip,
    };
    let mut builder = http
        .post(&url)
        .timeout(Duration::from_millis(timeout_ms.clamp(100, 120_000)))
        .header("x-subgate-adapter", ADAPTER_PROTOCOL_VERSION.to_string())
        .json(&request);
    if !backend.token.is_empty() {
        builder = builder.header(ADAPTER_TOKEN_HEADER, &backend.token);
    }
    let response = builder.send().await.map_err(|error| AdapterAttemptError {
        outcome: if error.is_timeout() { "timeout" } else { "connect_error" },
        message: error.without_url().to_string(),
    })?;
    let status = response.status().as_u16();
    let text = response.text().await.map_err(|error| AdapterAttemptError {
        outcome: "body_error",
        message: error.without_url().to_string(),
    })?;
    parse_convert_response(status, &text)
}

pub async fn fetch_adapter_capabilities(
    http: &Client,
    backend: &Backend,
) -> Result<(Option<String>, BackendCapabilities), String> {
    let base = backend.url.trim_end_matches('/');
    let url = format!("{base}/capabilities");
    let mut builder = http
        .get(&url)
        .timeout(Duration::from_secs(5))
        .header("x-subgate-adapter", ADAPTER_PROTOCOL_VERSION.to_string());
    if !backend.token.is_empty() {
        builder = builder.header(ADAPTER_TOKEN_HEADER, &backend.token);
    }
    let response = builder
        .send()
        .await
        .map_err(|error| format!("适配器能力探测失败：{}", error.without_url().to_string()))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "适配器能力接口返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(160).collect::<String>()
        ));
    }
    let parsed: AdapterCapabilitiesResponse = serde_json::from_str(&text)
        .map_err(|error| format!("适配器能力响应 JSON 无效：{error}"))?;
    if parsed.targets.is_empty() && parsed.features.is_empty() {
        return Err("适配器能力响应为空（targets 与 features 均未声明）".into());
    }
    let engine = parsed
        .engine
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    let capabilities = BackendCapabilities {
        targets: parsed.targets,
        features: parsed.features,
        verified: true,
        source: "adapter".into(),
    }
    .normalized();
    Ok((engine, capabilities))
}

pub async fn call_adapter_action(
    http: &Client,
    backend: &Backend,
    action: BackendAction,
) -> (bool, u16, String) {
    let base = backend.url.trim_end_matches('/');
    let url = format!("{base}/action");
    let action_name = match action {
        BackendAction::Readconf => "readconf",
        BackendAction::Refreshrules => "refreshrules",
        BackendAction::Flushcache => "flushcache",
    };
    let mut builder = http
        .post(&url)
        .timeout(Duration::from_secs(10))
        .header("x-subgate-adapter", ADAPTER_PROTOCOL_VERSION.to_string())
        .json(&json!({ "version": ADAPTER_PROTOCOL_VERSION, "action": action_name }));
    if !backend.token.is_empty() {
        builder = builder.header(ADAPTER_TOKEN_HEADER, &backend.token);
    }
    match builder.send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let ok = response.status().is_success();
            let text = response.text().await.unwrap_or_default();
            let body = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|value| value.get("body").and_then(|v| v.as_str()).map(str::to_string))
                .unwrap_or(text);
            (ok, status, body.chars().take(400).collect())
        }
        Err(error) => (false, 502, error.without_url().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adapter_response_and_filters_headers() {
        let body = json!({
            "status": 200,
            "headers": {
                "Content-Type": "text/yaml; charset=utf-8",
                "Subscription-UserInfo": "upload=1; download=2; total=3",
                "Set-Cookie": "secret=1",
                "Location": "http://evil.example",
                "X-Ignored": "value"
            },
            "body": "proxies: []"
        })
        .to_string();
        let (status, headers, bytes) =
            parse_convert_response(200, &body).expect("parse adapter response");
        assert_eq!(status, 200);
        assert_eq!(bytes, b"proxies: []");
        assert!(headers.iter().any(|(k, _)| k == "content-type"));
        assert!(headers.iter().any(|(k, _)| k == "subscription-userinfo"));
        assert!(!headers.iter().any(|(k, _)| k == "set-cookie" || k == "location"));

        let base64_body = json!({
            "status": 403,
            "headers": {"Content-Type": "text/plain"},
            "bodyBase64": "Zm9yYmlkZGVu"
        })
        .to_string();
        let (status, _, bytes) = parse_convert_response(200, &base64_body).unwrap();
        assert_eq!(status, 403);
        assert_eq!(bytes, b"forbidden");
        assert!(parse_convert_response(500, "oops").is_err());
        assert!(parse_convert_response(200, "not-json").is_err());
    }

    #[test]
    fn query_map_groups_repeated_keys() {
        let map = query_map("target=clash&url=a&url=b&Include=HK");
        assert_eq!(map.get("target").unwrap(), &vec!["clash".to_string()]);
        assert_eq!(map.get("url").unwrap().len(), 2);
        assert_eq!(map.get("include").unwrap(), &vec!["HK".to_string()]);
    }
}
