use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::Response;
use reqwest::Client;

use crate::app::AppState;
use crate::config::ServerConfig;
use crate::db::now_ms;
use crate::models::{BackendAction, BackendStatus, NewRequestLog, RequestAction};
use crate::parser::{parse_subscription_request, parse_subscription_userinfo};

pub fn is_guarded_path(path: &str) -> bool {
    matches!(
        path,
        "/sub"
            | "/getprofile"
            | "/getruleset"
            | "/render"
            | "/qx-rewrite"
            | "/qx-script"
            | "/sub2clashr"
            | "/surge2clash"
    )
}

pub fn is_blocked_public_admin_path(path: &str) -> bool {
    matches!(path, "/readconf" | "/updateconf" | "/refreshrules" | "/flushcache")
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "host"
            | "content-length"
    )
}

pub async fn handle_guarded_proxy(
    state: &AppState,
    method: Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
) -> Response {
    let start = Instant::now();
    let ts = now_ms();
    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let settings = state.get_settings();
    let parsed = parse_subscription_request(
        path,
        query_raw,
        &settings.sub_id_params,
        &settings.sub_id_regex,
    );

    let decision = state
        .guard
        .evaluate(&client_ip, &user_agent, &parsed, &settings);

    if !decision.allowed {
        let latency_ms = start.elapsed().as_millis() as u64;
        let matched = decision.matched_rule;
        if let Ok(log) = state.db.insert_log(NewRequestLog {
            ts,
            client_ip,
            user_agent,
            method: method.to_string(),
            path: parsed.path,
            query_raw: parsed.query_raw,
            target: parsed.target,
            config_url: parsed.config_url,
            sub_urls: parsed.sub_urls,
            sub_domains: parsed.sub_domains,
            sub_ids: parsed.sub_ids,
            status_code: decision.status_code,
            upstream_status: None,
            latency_ms,
            response_bytes: 0,
            action: decision.action,
            matched_rule_id: matched.as_ref().map(|r| r.id),
            matched_rule_type: matched.as_ref().map(|r| r.rule_type),
            matched_rule_value: matched.map(|r| r.pattern),
            error_message: Some(decision.message.to_string()),
            userinfo: None,
        }) {
            let _ = state.log_tx.send(log);
        }

        return Response::builder()
            .status(StatusCode::from_u16(decision.status_code).unwrap_or(StatusCode::FORBIDDEN))
            .header("content-type", "text/plain; charset=utf-8")
            .header("x-guard-action", decision.action.as_str())
            .body(Body::from(decision.message))
            .unwrap();
    }

    let upstream_url = if query_raw.is_empty() {
        format!("{}{}", state.config.upstream_url, path)
    } else {
        format!("{}{}?{}", state.config.upstream_url, path, query_raw)
    };

    let req_method = reqwest::Method::from_bytes(method.as_str().as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let mut req_builder = state
        .http
        .request(req_method, &upstream_url)
        .timeout(Duration::from_millis(state.config.upstream_timeout_ms));

    for (name, value) in headers.iter() {
        let lower = name.as_str().to_lowercase();
        if is_hop_by_hop(&lower) || lower == "cookie" || lower == "authorization" {
            continue;
        }
        req_builder = req_builder.header(name, value);
    }
    req_builder = req_builder
        .header("x-forwarded-for", &client_ip)
        .header("x-real-ip", &client_ip);

    if method != Method::GET && method != Method::HEAD && !body_bytes.is_empty() {
        req_builder = req_builder.body(body_bytes);
    }

    match req_builder.send().await {
        Ok(upstream_res) => {
            let status_code = upstream_res.status().as_u16();
            let resp_headers = upstream_res.headers().clone();
            let userinfo = parse_subscription_userinfo(
                resp_headers
                    .get("subscription-userinfo")
                    .and_then(|v| v.to_str().ok()),
            );
            let bytes = upstream_res.bytes().await.unwrap_or_default();
            let latency_ms = start.elapsed().as_millis() as u64;

            let is_err = status_code >= 400;
            let error_message = if is_err && !bytes.is_empty() {
                let sample = &bytes[..bytes.len().min(300)];
                let text = String::from_utf8_lossy(sample).trim().to_string();
                (!text.is_empty()).then_some(text)
            } else {
                None
            };

            let action = if is_err {
                RequestAction::Error
            } else {
                RequestAction::Allow
            };

            if let Ok(log) = state.db.insert_log(NewRequestLog {
                ts,
                client_ip,
                user_agent,
                method: method.to_string(),
                path: parsed.path,
                query_raw: parsed.query_raw,
                target: parsed.target,
                config_url: parsed.config_url,
                sub_urls: parsed.sub_urls,
                sub_domains: parsed.sub_domains,
                sub_ids: parsed.sub_ids,
                status_code,
                upstream_status: Some(status_code),
                latency_ms,
                response_bytes: bytes.len() as u64,
                action,
                matched_rule_id: None,
                matched_rule_type: None,
                matched_rule_value: None,
                error_message,
                userinfo,
            }) {
                let _ = state.log_tx.send(log);
            }

            let mut builder = Response::builder()
                .status(StatusCode::from_u16(status_code).unwrap_or(StatusCode::OK));
            for (name, value) in resp_headers.iter() {
                let lower = name.as_str().to_lowercase();
                if is_hop_by_hop(&lower) {
                    continue;
                }
                if let (Ok(hn), Ok(hv)) = (
                    HeaderName::from_bytes(name.as_str().as_bytes()),
                    HeaderValue::from_bytes(value.as_bytes()),
                ) {
                    builder = builder.header(hn, hv);
                }
            }
            builder = builder.header("x-guard-action", "allow");
            builder.body(Body::from(bytes)).unwrap()
        }
        Err(err) => {
            let latency_ms = start.elapsed().as_millis() as u64;
            let message = err.to_string();
            if let Ok(log) = state.db.insert_log(NewRequestLog {
                ts,
                client_ip,
                user_agent,
                method: method.to_string(),
                path: parsed.path,
                query_raw: parsed.query_raw,
                target: parsed.target,
                config_url: parsed.config_url,
                sub_urls: parsed.sub_urls,
                sub_domains: parsed.sub_domains,
                sub_ids: parsed.sub_ids,
                status_code: 502,
                upstream_status: None,
                latency_ms,
                response_bytes: 0,
                action: RequestAction::Error,
                matched_rule_id: None,
                matched_rule_type: None,
                matched_rule_value: None,
                error_message: Some(message.clone()),
                userinfo: None,
            }) {
                let _ = state.log_tx.send(log);
            }

            Response::builder()
                .status(StatusCode::BAD_GATEWAY)
                .header("content-type", "text/plain; charset=utf-8")
                .header("x-guard-action", "error")
                .body(Body::from(format!("Bad Gateway: {message}")))
                .unwrap()
        }
    }
}

pub async fn fetch_backend_status(http: &Client, config: &ServerConfig) -> BackendStatus {
    let checked_at = now_ms();
    let start = Instant::now();
    let url = format!("{}/version", config.upstream_url);

    match http.get(&url).timeout(Duration::from_secs(5)).send().await {
        Ok(res) => {
            let status = res.status();
            let text = res.text().await.unwrap_or_default().trim().to_string();
            let latency_ms = start.elapsed().as_millis() as u64;
            if !status.is_success() {
                BackendStatus {
                    online: false,
                    upstream_url: config.upstream_url.clone(),
                    version: None,
                    latency_ms: Some(latency_ms),
                    has_upstream_token: !config.upstream_token.is_empty(),
                    error: Some(format!(
                        "HTTP {}: {}",
                        status.as_u16(),
                        text.chars().take(120).collect::<String>()
                    )),
                    checked_at,
                }
            } else {
                BackendStatus {
                    online: true,
                    upstream_url: config.upstream_url.clone(),
                    version: Some(if text.is_empty() {
                        "unknown".into()
                    } else {
                        text
                    }),
                    latency_ms: Some(latency_ms),
                    has_upstream_token: !config.upstream_token.is_empty(),
                    error: None,
                    checked_at,
                }
            }
        }
        Err(err) => BackendStatus {
            online: false,
            upstream_url: config.upstream_url.clone(),
            version: None,
            latency_ms: None,
            has_upstream_token: !config.upstream_token.is_empty(),
            error: Some(err.to_string()),
            checked_at,
        },
    }
}

pub async fn execute_backend_action(
    http: &Client,
    config: &ServerConfig,
    action: BackendAction,
) -> (bool, u16, String) {
    let path = match action {
        BackendAction::Readconf => "/readconf",
        BackendAction::Refreshrules => "/refreshrules",
        BackendAction::Flushcache => "/flushcache",
    };

    let Ok(mut url) = url::Url::parse(&format!("{}{}", config.upstream_url, path)) else {
        return (false, 502, "Invalid upstream URL".into());
    };
    if !config.upstream_token.is_empty() {
        url.query_pairs_mut()
            .append_pair("token", &config.upstream_token);
    }

    match http
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
    {
        Ok(res) => {
            let status = res.status().as_u16();
            let ok = res.status().is_success();
            let body = res.text().await.unwrap_or_default().trim().to_string();
            (ok, status, body)
        }
        Err(err) => (false, 502, err.to_string()),
    }
}
