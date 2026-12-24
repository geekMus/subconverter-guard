use std::collections::HashMap;
use std::sync::OnceLock;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    Zh,
    En,
}

tokio::task_local! {
    static CURRENT_LOCALE: Locale;
}

#[derive(Deserialize)]
struct RawEntry {
    zh: String,
    en: String,
}

struct PatternEntry {
    literals: Vec<String>,
    en: String,
    placeholder_count: usize,
    specificity: usize,
}

struct Catalog {
    exact: HashMap<String, String>,
    patterns: Vec<PatternEntry>,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

fn parse_template(template: &str) -> (Vec<String>, usize) {
    let bytes = template.as_bytes();
    let mut literals = Vec::new();
    let mut current = String::new();
    let mut placeholders = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'{'
            && let Some(rel_end) = bytes[index + 1..].iter().position(|byte| *byte == b'}')
        {
            literal_push(&mut literals, &mut current);
            placeholders += 1;
            index = index + 1 + rel_end + 1;
            continue;
        }
        let ch = template[index..].chars().next().unwrap_or_default();
        current.push(ch);
        index += ch.len_utf8();
    }
    literal_push(&mut literals, &mut current);
    (literals, placeholders)
}
fn literal_push(literals: &mut Vec<String>, current: &mut String) {
    literals.push(std::mem::take(current));
}

fn build_catalog() -> Catalog {
    let raw: Vec<RawEntry> =
        serde_json::from_str(include_str!("i18n_messages.json")).unwrap_or_default();
    let mut exact = HashMap::new();
    let mut patterns = Vec::new();
    for entry in raw {
        let (literals, placeholder_count) = parse_template(&entry.zh);
        if placeholder_count == 0 {
            exact.insert(entry.zh, entry.en);
        } else {
            let specificity: usize = literals.iter().map(|segment| segment.chars().count()).sum();
            patterns.push(PatternEntry {
                literals,
                en: entry.en,
                placeholder_count,
                specificity,
            });
        }
    }
    patterns.sort_by_key(|pattern| std::cmp::Reverse(pattern.specificity));
    Catalog { exact, patterns }
}

fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(build_catalog)
}

pub fn locale_from_headers(headers: &HeaderMap) -> Locale {
    let Some(value) = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
    else {
        return Locale::Zh;
    };
    for part in value.split(',') {
        let tag = part.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if tag == "en" || tag.starts_with("en-") {
            return Locale::En;
        }
        if tag == "zh" || tag.starts_with("zh-") {
            return Locale::Zh;
        }
    }
    Locale::Zh
}

pub fn current_locale() -> Locale {
    CURRENT_LOCALE.try_with(|locale| *locale).unwrap_or(Locale::Zh)
}

fn match_pattern<'a>(pattern: &PatternEntry, text: &'a str) -> Option<Vec<&'a str>> {
    let mut captures = Vec::with_capacity(pattern.placeholder_count);
    let mut rest = text;
    let first = pattern.literals.first().map(String::as_str).unwrap_or("");
    rest = rest.strip_prefix(first)?;
    for (index, literal) in pattern.literals.iter().enumerate().skip(1) {
        if index + 1 == pattern.literals.len() {
            let capture = rest.strip_suffix(literal.as_str())?;
            captures.push(capture);
            rest = "";
        } else {
            if literal.is_empty() {
                return None;
            }
            let pos = rest.find(literal.as_str())?;
            captures.push(&rest[..pos]);
            rest = &rest[pos + literal.len()..];
        }
    }
    if pattern.literals.len() == 1 {
        captures.push(rest);
    }
    Some(captures)
}

fn render_english(template: &str, captures: &[&str], depth: usize) -> String {
    let mut output = String::new();
    let mut rest = template;
    let mut capture_index = 0usize;
    while let Some(start) = rest.find('{') {
        let Some(rel_end) = rest[start + 1..].find('}') else {
            break;
        };
        let end = start + 1 + rel_end;
        output.push_str(&rest[..start]);
        if let Some(capture) = captures.get(capture_index) {
            output.push_str(&localize_depth(capture, depth + 1));
        }
        capture_index += 1;
        rest = &rest[end + 1..];
    }
    output.push_str(rest);
    output
}

fn contains_han(text: &str) -> bool {
    text.chars().any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch))
}

fn localize_depth(text: &str, depth: usize) -> String {
    if current_locale() != Locale::En || depth > 4 || !contains_han(text) {
        return text.to_string();
    }
    let catalog = catalog();
    if let Some(exact) = catalog.exact.get(text) {
        return exact.clone();
    }
    for pattern in &catalog.patterns {
        if let Some(captures) = match_pattern(pattern, text) {
            return render_english(&pattern.en, &captures, depth);
        }
    }
    text.to_string()
}

pub fn localize(text: &str) -> String {
    localize_depth(text, 0)
}

const MESSAGE_KEYS: &[&str] = &[
    "error",
    "errorMessage",
    "message",
    "stageLabel",
    "lastError",
    "parserError",
    "detail",
    "rationale",
    "special",
];

fn localize_json_value(
    node: &mut Value,
    field_name: Option<&str>,
    container_name: Option<&str>,
) -> bool {
    match node {
        Value::String(text) => {
            let message_key = field_name.is_some_and(|key| MESSAGE_KEYS.contains(&key));
            let event_field = container_name == Some("events")
                && matches!(field_name, Some("label") | Some("detail"));
            let log_text = container_name == Some("logs") && field_name == Some("text");
            let note_item = container_name == Some("notes");
            let group_name = container_name == Some("groups") && field_name == Some("name");
            if message_key || event_field || log_text || note_item || group_name {
                let localized = localize(text);
                if localized != *text {
                    *text = localized;
                    return true;
                }
            }
            false
        }
        Value::Array(items) => {
            let next_container = field_name.or(container_name);
            let mut changed = false;
            for item in items {
                changed |= localize_json_value(item, None, next_container);
            }
            changed
        }
        Value::Object(map) => {
            let object_container = container_name.or(field_name);
            let mut changed = false;
            for (key, value) in map.iter_mut() {
                changed |= localize_json_value(value, Some(key.as_str()), object_container);
            }
            changed
        }
        _ => false,
    }
}

async fn localize_json_body(response: Response, path: &str) -> Response {
    if path.contains("/export") {
        return response;
    }
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"));
    if !is_json {
        return response;
    }
    if response
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|len| len > 32 * 1024 * 1024)
    {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 32 * 1024 * 1024).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    if !localize_json_value(&mut value, None, None) {
        return Response::from_parts(parts, Body::from(bytes));
    }
    let Ok(payload) = serde_json::to_vec(&value) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    if let Ok(value) = HeaderValue::from_str(&payload.len().to_string()) {
        parts.headers.insert(header::CONTENT_LENGTH, value);
    }
    Response::from_parts(parts, Body::from(payload))
}

/// Request-scoped locale middleware. Reads Accept-Language (defaults to Chinese),
/// exposes it to handlers through a task-local, and localizes JSON message fields
/// for English clients.
pub async fn locale_middleware(req: Request, next: Next) -> Response {
    let locale = locale_from_headers(req.headers());
    let path = req.uri().path().to_string();
    CURRENT_LOCALE
        .scope(locale, async move {
            let response = next.run(req).await;
            if locale == Locale::En {
                localize_json_body(response, &path).await
            } else {
                response
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_accept_language() {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
        assert_eq!(locale_from_headers(&headers), Locale::En);
        headers.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static("zh-CN,zh;q=0.9"));
        assert_eq!(locale_from_headers(&headers), Locale::Zh);
        assert_eq!(locale_from_headers(&HeaderMap::new()), Locale::Zh);
    }

    #[test]
    fn localizes_static_and_dynamic_messages_in_english() {
        CURRENT_LOCALE.sync_scope(Locale::En, || {
            assert_eq!(localize("未登录或会话已过期"), "Not signed in or session expired");
            assert_eq!(
                localize("认证失败次数过多，请 30 秒后再试"),
                "Too many failed authentication attempts. Try again in 30 seconds."
            );
            assert_eq!(
                localize("远程配置第 2 项：请填写配置名称"),
                "Remote configuration item 2: enter a configuration name"
            );
            assert_eq!(
                localize("blacklist 条目无效：IP 地址格式不正确"),
                "Invalid blacklist entry: Invalid IP address format"
            );
            assert_eq!(
                localize("还原后仍残留假值标记 sgm-abc123（第 2 行第 11 列）"),
                "Placeholder marker sgm-abc123 remains after restore (line 2, column 11)"
            );
            assert_eq!(localize("Untouched English text"), "Untouched English text");
        });
    }

    #[test]
    fn chinese_locale_keeps_original_text() {
        CURRENT_LOCALE.sync_scope(Locale::Zh, || {
            assert_eq!(localize("未登录或会话已过期"), "未登录或会话已过期");
        });
    }

    #[test]
    fn localizes_json_message_fields_only() {
        CURRENT_LOCALE.sync_scope(Locale::En, || {
            let mut value = serde_json::json!({
                "error": "密码错误",
                "name": "未登录或会话已过期",
                "events": [{ "label": "准备脱敏", "detail": "已脱敏并还原节点", "stage": "fetch" }],
                "logs": [{ "at": 1, "level": "info", "text": "已是最新版本" }],
                "notes": ["基于成功率、EWMA 延迟与熔断状态计算，不会自动修改后端权重。"],
                "groups": [{ "name": "香港", "count": 3 }],
                "special": "本机回环"
            });
            localize_json_value(&mut value, None, None);
            assert_eq!(value["error"], "Incorrect password");
            assert_eq!(value["name"], "未登录或会话已过期");
            assert_eq!(value["events"][0]["label"], "Prepare Masking");
            assert_eq!(value["events"][0]["detail"], "Masked and restored nodes");
            assert_eq!(value["logs"][0]["text"], "Already up to date");
            assert_eq!(value["notes"][0], "Calculated from success rate, EWMA latency, and circuit state; backend weights are not changed automatically.");
            assert_eq!(value["groups"][0]["name"], "Hong Kong");
            assert_eq!(value["special"], "Loopback");
        });
    }
    #[tokio::test]
    async fn middleware_localizes_errors_by_accept_language() {
        async fn probe() -> axum::Json<serde_json::Value> {
            axum::Json(serde_json::json!({ "error": "密码错误", "name": "未登录或会话已过期" }))
        }
        let app = axum::Router::new()
            .route("/probe", axum::routing::get(probe))
            .layer(axum::middleware::from_fn(locale_middleware));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = reqwest::Client::new();
        let en: serde_json::Value = client
            .get(format!("http://{addr}/probe"))
            .header("accept-language", "en-US,en;q=0.9")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(en["error"], "Incorrect password");
        assert_eq!(en["name"], "未登录或会话已过期");
        let zh: serde_json::Value = client
            .get(format!("http://{addr}/probe"))
            .header("accept-language", "zh-CN,zh;q=0.9")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(zh["error"], "密码错误");
    }
    #[tokio::test]
    async fn public_and_admin_routers_localize_errors_by_accept_language() {
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.default_settings.rate_limit_enabled = false;
        cfg.admin_password = Some("correct-admin-secret".into());
        let state = crate::app::AppState::new(cfg).unwrap();

        let public_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let public_addr = public_listener.local_addr().unwrap();
        let public_app = crate::app::build_public_router(state.clone());
        tokio::spawn(async move {
            axum::serve(
                public_listener,
                public_app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let admin_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let admin_addr = admin_listener.local_addr().unwrap();
        let admin_app = crate::app::build_admin_router(state);
        tokio::spawn(async move {
            axum::serve(
                admin_listener,
                admin_app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let client = reqwest::Client::new();
        let en_public_res = client
            .post(format!("http://{public_addr}/api/public/short-links"))
            .header("accept-language", "en-US,en;q=0.9")
            .json(&serde_json::json!({ "targetPath": "/admin" }))
            .send()
            .await
            .unwrap();
        let en_public_status = en_public_res.status();
        let en_public_body = en_public_res.text().await.unwrap();
        assert_eq!(en_public_status, reqwest::StatusCode::BAD_REQUEST, "body: {en_public_body}");
        let en_public: serde_json::Value = serde_json::from_str(&en_public_body).unwrap();
        assert_eq!(en_public["error"], "Conversion link has no query parameters");
        let zh_public: serde_json::Value = client
            .post(format!("http://{public_addr}/api/public/short-links"))
            .header("accept-language", "zh-CN,zh;q=0.9")
            .json(&serde_json::json!({ "targetPath": "/admin" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(zh_public["error"], "转换链接里没有查询参数");

        let en_login: serde_json::Value = client
            .post(format!("http://{admin_addr}/api/admin/login"))
            .header("accept-language", "en-US,en;q=0.9")
            .json(&serde_json::json!({ "password": "wrong-password" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(en_login["error"], "Incorrect password");
        let zh_login: serde_json::Value = client
            .post(format!("http://{admin_addr}/api/admin/login"))
            .header("accept-language", "zh-CN,zh;q=0.9")
            .json(&serde_json::json!({ "password": "wrong-password" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(zh_login["error"], "密码错误");
    }
}
