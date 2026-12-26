use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use url::form_urlencoded;

use crate::app::AppState;
use crate::cache::{CachedHit, CachedResponse, FlightResult, FlightRole, ResponseMeta};
use crate::db::now_ms;
use crate::models::{AttemptRecord, NewRequestLog, RequestAction, SubscriptionUserInfo};
use crate::parser::{
    ParsedSubRequest, ResponseKind, classify_upstream_response, extract_node_count,
    parse_subscription_request, parse_subscription_userinfo, rewrite_auto_target_query,
    rewrite_config_query,
};
use crate::upstream::SelectionContext;

pub fn is_guarded_path(path: &str) -> bool {
    matches!(
        path,
        "/sub"
            | "/getprofile"
            | "/getruleset"
            | "/render"
            | "/convert"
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
    const HOP_BY_HOP: &[&str] = &[
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "host",
        "content-length",
    ];
    HOP_BY_HOP
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

fn is_blocked_forward_header(name: &str) -> bool {
    const BLOCKED: &[&str] = &[
        "cookie",
        "authorization",
        "x-forwarded-for",
        "x-real-ip",
        "forwarded",
        "user-agent",
        // Strip the legacy anti-nesting marker and the internal depth marker
        // supplied by clients; forwarding adds its own depth value.
        "x-subgate-hop",
        "x-subgate-depth",
        "referer",
    ];
    BLOCKED
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

const BROWSER_FALLBACK_USER_AGENT: &str = "clash-verge/v2.6.0";
const MAX_EMPTY_NODE_RETRIES_PER_REQUEST: usize = 16;

pub(crate) fn upstream_user_agent(headers: &HeaderMap) -> Option<HeaderValue> {
    let value = headers.get("user-agent")?;
    let is_browser = value
        .to_str()
        .map(|ua| {
            ua.trim_start()
                .as_bytes()
                .get(..8)
                .is_some_and(|head| head.eq_ignore_ascii_case(b"mozilla/"))
        })
        .unwrap_or(false);
    if is_browser {
        Some(HeaderValue::from_static(BROWSER_FALLBACK_USER_AGENT))
    } else {
        Some(value.clone())
    }
}

fn header_first_token<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(',').next().unwrap_or("").trim())
        .filter(|value| !value.is_empty())
}

fn sanitize_request_host(raw: &str) -> Option<String> {
    let host = raw.trim();
    if host.is_empty() || host.len() > 255 {
        return None;
    }
    if host
        .bytes()
        .any(|c| c.is_ascii_control() || c.is_ascii_whitespace() || matches!(c, b'/' | b'?' | b'#' | b'@' | b'\\'))
    {
        return None;
    }
    Some(host.to_string())
}

pub(crate) fn extract_url_origin(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?;
    let host_port = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    Some(format!("{}://{host_port}", parsed.scheme()))
}

pub(crate) fn is_loopback_origin(origin: &str) -> bool {
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    lower == "localhost"
        || lower == "::1"
        || lower == "0.0.0.0"
        || lower.starts_with("127.")
}

pub(crate) fn is_trusted_callback_origin(
    origin: &str,
    state: &AppState,
    settings: &crate::models::RuntimeSettings,
    peer_trusted_proxy: bool,
) -> bool {
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower_host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if matches!(
        lower_host.as_str(),
        "metadata.google.internal"
            | "metadata.goog"
            | "metadata"
            | "instance-data"
            | "instance-data.ec2.internal"
            | "metadata.azure.internal"
    ) {
        return false;
    }
    if let Ok(ip) = lower_host.parse::<std::net::IpAddr>() {
        let blocked_always = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || v4 == std::net::Ipv4Addr::new(100, 100, 100, 200)
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_unicast_link_local()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || v6 == std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
            }
        };
        if blocked_always {
            return false;
        }
    }
    let matches_base = |raw: &str| {
        extract_url_origin(raw)
            .and_then(|o| url::Url::parse(&o).ok())
            .is_some_and(|base| {
                base.host_str()
                    .is_some_and(|bh| bh.eq_ignore_ascii_case(host))
                    && base.port_or_known_default() == parsed.port_or_known_default()
            })
    };
    if matches_base(&settings.node_mask_public_base_url)
        || matches_base(&settings.public_base_url)
        || matches_base(&settings.short_link_public_base_url)
    {
        return true;
    }
    if is_loopback_origin(origin) {
        let port = parsed.port_or_known_default().unwrap_or(0);
        return state.config.port == 0 || port == state.config.port;
    }
    if !peer_trusted_proxy {
        return false;
    }
    if let Ok(ip) = lower_host.parse::<std::net::IpAddr>() {
        let is_private_literal = match ip {
            std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
            std::net::IpAddr::V6(v6) => v6.is_unique_local() || v6.is_loopback(),
        };
        if is_private_literal {
            return false;
        }
    }
    true
}

pub(crate) fn resolve_service_callback_origin_for_peer(
    state: &AppState,
    settings: &crate::models::RuntimeSettings,
    headers: &HeaderMap,
    peer_trusted_proxy: bool,
) -> String {
    let explicit = settings.node_mask_public_base_url.trim().trim_end_matches('/');
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    let req_url = build_request_url(headers, "/", "", peer_trusted_proxy);
    if let Some(origin) = extract_url_origin(&req_url)
        && is_trusted_callback_origin(&origin, state, settings, peer_trusted_proxy)
    {
        return origin;
    }
    format!("http://127.0.0.1:{}", state.config.port)
}

/// Reconstruct the client-facing request URL for audit logs. Forwarded headers
/// are only trusted when the TCP peer is a configured trusted reverse proxy.
fn build_request_url(
    headers: &HeaderMap,
    path: &str,
    query_raw: &str,
    trust_forwarded: bool,
) -> String {
    let host = if trust_forwarded {
        header_first_token(headers, "x-forwarded-host").or_else(|| header_first_token(headers, "host"))
    } else {
        header_first_token(headers, "host")
    };
    let scheme = if trust_forwarded {
        header_first_token(headers, "x-forwarded-proto")
            .filter(|value| value.eq_ignore_ascii_case("http") || value.eq_ignore_ascii_case("https"))
            .map(|value| if value.eq_ignore_ascii_case("https") { "https" } else { "http" })
            .unwrap_or("http")
    } else {
        "http"
    };
    let mut url = String::with_capacity(path.len() + query_raw.len() + 32);
    if let Some(host) = host.and_then(sanitize_request_host) {
        url.push_str(scheme);
        url.push_str("://");
        url.push_str(&host);
    }
    url.push_str(path);
    if !query_raw.is_empty() {
        url.push('?');
        url.push_str(query_raw);
    }
    url
}

fn cache_key_for(
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    policy_fingerprint: Option<&str>,
) -> String {
    let user_agent: Cow<'_, str> = match headers.get("user-agent") {
        Some(value) => match value.to_str() {
            Ok(ua) => {
                let is_browser = ua
                    .trim_start()
                    .as_bytes()
                    .get(..8)
                    .is_some_and(|head| head.eq_ignore_ascii_case(b"mozilla/"));
                if is_browser {
                    Cow::Borrowed(BROWSER_FALLBACK_USER_AGENT)
                } else {
                    Cow::Borrowed(ua)
                }
            }
            Err(_) => Cow::Owned(String::from_utf8_lossy(value.as_bytes()).into_owned()),
        },
        None => Cow::Borrowed(""),
    };
    let mut key = String::with_capacity(path.len() + query_raw.len() + user_agent.len() + 8);
    key.push_str(path);
    key.push('?');
    key.push_str(query_raw);
    key.push_str("\nua=");
    key.push_str(&user_agent);
    if let Some(fingerprint) = policy_fingerprint {
        key.push_str("\nregion-policy=");
        key.push_str(fingerprint);
    }
    key
}

fn builtin_region_policy_fingerprint(
    rule: &crate::builtin_rules::BuiltinRule,
    settings: &crate::models::RuntimeSettings,
) -> String {
    let profile_json = serde_json::to_string(&settings.rule_postprocess).unwrap_or_default();
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    sha2::Digest::update(&mut hasher, profile_json.as_bytes());
    let profile_hash = hex::encode(sha2::Digest::finalize(hasher));
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}",
        rule.id,
        crate::builtin_rules::asset_hash(rule),
        settings.region_policy_geo_fallback,
        settings.region_policy_conflict,
        settings.region_priority.join(","),
        settings.geo_mode,
        settings.geo_local_db_path,
        profile_hash
    )
}

fn policy_fingerprint_for(
    parsed: &ParsedSubRequest,
    settings: &crate::models::RuntimeSettings,
    dynamic_rule: Option<&crate::rule_center::DynamicRule>,
) -> Option<String> {
    if let Some(rule) = dynamic_rule {
        return Some(crate::rule_center::dynamic_rule_cache_fingerprint(
            rule, settings,
        ));
    }
    if !settings.builtin_rules_enabled {
        return None;
    }
    crate::builtin_rules::rule_from_config_url(&parsed.config_url)
        .map(|rule| builtin_region_policy_fingerprint(rule, settings))
}

fn collect_response_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(headers.len());
    for (name, value) in headers.iter() {
        if is_hop_by_hop(name.as_str()) {
            continue;
        }
        if let Ok(v) = value.to_str() {
            out.push((name.as_str().to_string(), v.to_string()));
        }
    }
    out
}

fn header_from_pairs<'a>(headers: &'a [(String, String)], key: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn sample_text(bytes: &[u8]) -> String {
    let sample = &bytes[..bytes.len().min(300)];
    String::from_utf8_lossy(sample).trim().to_string()
}

fn response_from_cached(
    cached: &CachedResponse,
    action: &str,
    attempts: usize,
    cache_header: Option<&str>,
) -> Response {
    let mut builder =
        Response::builder().status(StatusCode::from_u16(cached.status).unwrap_or(StatusCode::OK));
    for (name, value) in &cached.headers {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            builder = builder.header(hn, hv);
        }
    }
    builder = builder.header("x-subgate-action", action);
    if attempts > 0 {
        builder = builder.header("x-subgate-attempts", attempts.to_string());
    }
    if let Some(tag) = cache_header {
        builder = builder.header("x-subgate-cache", tag);
    }
    builder.body(Body::from(cached.body.clone())).unwrap()
}

struct RequestMeta<'a> {
    ts: i64,
    start: Instant,
    method: &'a Method,
    query_raw: &'a str,
    origin_path: &'a str,
    origin_query: &'a str,
    request_url: &'a str,
    resolved_url: Option<&'a str>,
    short_code: Option<&'a str>,
    client_ip: &'a str,
    user_agent: &'a str,
    parsed: &'a ParsedSubRequest,
}

struct LogDetails {
    status_code: u16,
    upstream_status: Option<u16>,
    response_bytes: u64,
    action: RequestAction,
    error_message: Option<String>,
    userinfo: Option<SubscriptionUserInfo>,
    response_kind: Option<String>,
    node_count: Option<u32>,
    matched_rule_id: Option<i64>,
    matched_rule_type: Option<crate::models::BlacklistType>,
    matched_rule_value: Option<String>,
    backend_id: Option<i64>,
    backend_name: Option<String>,
    attempts: Vec<AttemptRecord>,
    cache_status: Option<String>,
}

struct SubscriptionLogFields {
    sub_urls: Vec<String>,
    sub_domains: Vec<String>,
    sub_ids: Vec<String>,
    userinfo: Option<SubscriptionUserInfo>,
    node_count: Option<u32>,
}

/// 只有后端明确返回可识别的订阅配置时才确认订阅身份；
/// 仅记录订阅链接、域名、订阅 ID、节点数量与流量 / 到期信息，不保存响应原文。
fn confirmed_subscription_fields(
    response_kind: Option<&str>,
    parsed: &ParsedSubRequest,
    userinfo: Option<SubscriptionUserInfo>,
    node_count: Option<u32>,
) -> SubscriptionLogFields {
    if response_kind == Some("subscription") {
        SubscriptionLogFields {
            sub_urls: parsed.sub_urls.clone(),
            sub_domains: parsed.sub_domains.clone(),
            sub_ids: parsed.sub_ids.clone(),
            userinfo,
            node_count,
        }
    } else {
        SubscriptionLogFields {
            sub_urls: Vec::new(),
            sub_domains: Vec::new(),
            sub_ids: Vec::new(),
            userinfo: None,
            node_count: None,
        }
    }
}

fn write_log(state: &AppState, meta: &RequestMeta<'_>, details: LogDetails) {
    let latency_ms = meta.start.elapsed().as_millis() as u64;
    state.metrics.observe_latency(latency_ms);
    let failover = details.attempts.len() > 1;
    let attempt_count = if details.attempts.is_empty() {
        if details.cache_status.is_some() { 0 } else { 1 }
    } else {
        details.attempts.len() as i64
    };
    let confirmed = {
        let mut c = confirmed_subscription_fields(
            details.response_kind.as_deref(),
            meta.parsed,
            details.userinfo,
            details.node_count,
        );
        // Never persist ephemeral internal callback URLs (/__sg/f/<token>) into logs or analytics.
        let before_len = c.sub_urls.len();
        c.sub_urls.retain(|u| !is_internal_callback_url(u));
        if c.sub_urls.len() != before_len {
            c.sub_domains.clear();
            c.sub_ids.clear();
            for u in &c.sub_urls {
                if let Ok(parsed_url) = url::Url::parse(u)
                    && let Some(host) = parsed_url.host_str()
                {
                    let h = host.trim_end_matches('.').to_ascii_lowercase();
                    if !c.sub_domains.contains(&h) {
                        c.sub_domains.push(h);
                    }
                }
            }
        }
        c
    };
    let sanitized_config_url = sanitize_public_rule_url(&meta.parsed.config_url);
    if let Ok(log) = state.db.insert_log(NewRequestLog {
        ts: meta.ts,
        client_ip: meta.client_ip.to_string(),
        user_agent: meta.user_agent.to_string(),
        method: meta.method.to_string(),
        path: meta.origin_path.to_string(),
        query_raw: public_log_query(meta.origin_query),
        request_url: public_log_url(meta.request_url),
        target: meta.parsed.target.clone(),
        config_url: sanitized_config_url.clone(),
        sub_urls: confirmed.sub_urls,
        sub_domains: confirmed.sub_domains,
        sub_ids: confirmed.sub_ids,
        status_code: details.status_code,
        upstream_status: details.upstream_status,
        latency_ms,
        response_bytes: details.response_bytes,
        action: details.action,
        matched_rule_id: details.matched_rule_id,
        matched_rule_type: details.matched_rule_type,
        matched_rule_value: details.matched_rule_value,
        error_message: details.error_message,
        userinfo: confirmed.userinfo,
        response_kind: details.response_kind,
        node_count: confirmed.node_count,
        backend_id: details.backend_id,
        backend_name: details.backend_name,
        attempt_count,
        failover,
        attempts: details.attempts,
        cache_status: details.cache_status,
        short_code: meta.short_code.map(str::to_string),
        resolved_url: meta.resolved_url.map(public_log_url),
    }) {
        let _ = state.log_tx.send(log);
    }
    if details.status_code < 500 && !meta.parsed.sub_urls.is_empty() {
        let mut seen_tokens = std::collections::HashSet::new();
        for sub_url in &meta.parsed.sub_urls {
            if is_internal_callback_url(sub_url) {
                continue;
            }
            if let Some(token) = crate::short_links::extract_direct_agg_token(sub_url)
                && seen_tokens.insert(token.clone())
            {
                let via = if meta.short_code.is_some() {
                    "short_link"
                } else {
                    "convert"
                };
                crate::aggregation::record_profile_access_by_token(
                    &state.db,
                    &token,
                    crate::aggregation::AggAccessLogInput {
                        client_ip: meta.client_ip,
                        user_agent: meta.user_agent,
                        format: &meta.parsed.target,
                        via,
                        short_code: meta.short_code.unwrap_or(""),
                        rule_url: &sanitized_config_url,
                        node_count: confirmed.node_count.unwrap_or(0) as usize,
                        status: details.status_code,
                        ts: meta.ts,
                    },
                );
            }
        }
    }
    let _ = meta.query_raw;
}

struct DispatchResult {
    response: CachedResponse,
    attempts: Vec<AttemptRecord>,
    backend_id: Option<i64>,
    backend_name: Option<String>,
    from_upstream: bool,
    /// Original upstream status code, if an upstream response was received.
    upstream_status: Option<u16>,
    /// Detailed failure reason for admin logs; never sent in the public response body.
    error_detail: Option<String>,
}

/// Public response body for failed gateway requests. Internal connection errors,
/// upstream addresses and error strings stay in admin-only logs.
const BAD_GATEWAY_BODY: &str = "Bad Gateway";

fn text_response(status: u16, body: String) -> CachedResponse {
    CachedResponse {
        status,
        headers: vec![("content-type".into(), "text/plain; charset=utf-8".into())],
        body: Bytes::from(body.into_bytes()),
    }
}

fn is_retryable_status(status: u16) -> bool {
    status == 429 || status >= 500
}

/// Forward one guarded request through the backend pool with failover, circuit
/// breaker accounting and optional per-backend pinning (admin test console).
#[allow(clippy::too_many_arguments)]
async fn dispatch_upstream(
    state: &AppState,
    method: &Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: &[u8],
    client_ip: &str,
    parsed: &ParsedSubRequest,
    pinned_backend: Option<i64>,
    ctx: &SelectionContext,
) -> DispatchResult {
    let routing = state.pool.routing();
    let started = Instant::now();
    let deadline = started + Duration::from_millis(routing.total_timeout_ms);
    let retryable_method = matches!(*method, Method::GET | Method::HEAD);
    let mut max_attempts = routing.max_attempts.max(1) as usize;
    if pinned_backend.is_some() || !retryable_method {
        max_attempts = 1;
    }
    let allow_empty_retry = retryable_method && pinned_backend.is_none();
    let max_empty_retries = if allow_empty_retry {
        MAX_EMPTY_NODE_RETRIES_PER_REQUEST
    } else {
        0
    };
    let mut empty_retries_used = 0usize;

    let req_method =
        reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);
    let mut ctx = ctx.clone();
    if ctx.sticky_url.is_empty() {
        ctx.sticky_url = if !parsed.sub_urls.is_empty() {
            parsed.sub_urls.join("|")
        } else {
            parsed.config_url.clone()
        };
    }

    let forward_headers: Vec<(HeaderName, HeaderValue)> = headers
        .iter()
        .filter(|(name, _)| {
            let name = name.as_str();
            !is_hop_by_hop(name) && !is_blocked_forward_header(name)
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let user_agent_header = upstream_user_agent(headers);
    let forward_depth = crate::short_links::request_forward_depth(headers).saturating_add(1);
    let forward_depth_header = forward_depth.to_string();
    let request_body: Option<Bytes> =
        if *method != Method::GET && *method != Method::HEAD && !body_bytes.is_empty() {
            Some(Bytes::copy_from_slice(body_bytes))
        } else {
            None
        };

    let mut attempts: Vec<AttemptRecord> = Vec::new();
    let mut tried: Vec<i64> = Vec::new();
    let mut last_response: Option<(CachedResponse, Option<i64>, Option<String>)> = None;
    let mut last_error: Option<String> = None;

    for attempt_idx in 0..(max_attempts + max_empty_retries) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            last_error = Some("total timeout budget exhausted".into());
            break;
        }
        let lease = if let Some(id) = pinned_backend {
            if attempt_idx > 0 {
                break;
            }
            state.pool.reserve_specific(id)
        } else {
            state.pool.pick_next(&ctx, &tried)
        };
        let Some(lease) = lease else {
            if attempts.is_empty() {
                last_error = Some("no available upstream backend".into());
            }
            break;
        };
        let backend = lease.backend_arc();
        tried.push(backend.id);

        let attempt_timeout_ms = backend
            .timeout_ms
            .unwrap_or(routing.attempt_timeout_ms)
            .min(remaining.as_millis().max(100) as u64)
            .max(100);
        let attempt_start = Instant::now();
        let can_retry = retryable_method && attempt_idx + 1 < max_attempts;
        type UpstreamSendResult =
            Result<(u16, Vec<(String, String)>, Bytes), (&'static str, String)>;
        let adapter = backend.adapter();
        let send_result: UpstreamSendResult = match adapter.build_proxy_request(
            &backend.url,
            path,
            query_raw,
            &backend.token,
        ) {
            Err(err) => Err(("adapter_error", err)),
            Ok(target) => {
                let upstream_http = if backend.source == "managed" {
                    crate::converters::direct_http()
                } else {
                    state.http.current()
                };
                let mut req_builder = upstream_http
                    .request(req_method.clone(), &target.url)
                    .timeout(Duration::from_millis(attempt_timeout_ms));
                for (name, value) in &target.headers {
                    req_builder = req_builder.header(name, value);
                }
                for (name, value) in &forward_headers {
                    req_builder = req_builder.header(name, value);
                }
                if let Some(user_agent) = &user_agent_header {
                    req_builder = req_builder.header("user-agent", user_agent);
                }
                req_builder = req_builder
                    .header(
                        crate::short_links::SUBGATE_DEPTH_HEADER,
                        forward_depth_header.as_str(),
                    )
                    .header("x-forwarded-for", client_ip)
                    .header("x-real-ip", client_ip);
                if let Some(body) = &request_body {
                    req_builder = req_builder.body(body.clone());
                }
                match req_builder.send().await {
                    Ok(upstream_res) => {
                        let status_code = upstream_res.status().as_u16();
                        let resp_headers = collect_response_headers(upstream_res.headers());
                        match upstream_res.bytes().await {
                            Ok(bytes) => Ok((status_code, resp_headers, bytes)),
                            Err(err) => Err((
                                "body_error",
                                format!("response body error: {}", err.without_url()),
                            )),
                        }
                    }
                    Err(err) => {
                        let outcome = if err.is_timeout() {
                            "timeout"
                        } else {
                            "connect_error"
                        };
                        let message = if err.is_timeout() {
                            format!("upstream timeout after {attempt_timeout_ms}ms")
                        } else {
                            // Never include the request URL in logs/API responses: it carries the upstream token.
                            err.without_url().to_string()
                        };
                        Err((outcome, message))
                    }
                }
            }
        };
        match send_result {
            Ok((status_code, resp_headers, body_bytes)) => {
                let latency_ms = attempt_start.elapsed().as_millis() as u64;
                if is_retryable_status(status_code) {
                    let sample = sample_text(&body_bytes);
                    let outcome = if status_code == 429 {
                        "rate_limited"
                    } else {
                        "http_5xx"
                    };
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: outcome.into(),
                        error: if sample.is_empty() {
                            None
                        } else {
                            Some(sample.clone())
                        },
                    });
                    let failure_message = format!("HTTP {status_code}: {sample}");
                    lease.finish_failure(latency_ms, &failure_message);
                    last_error = Some(failure_message);
                    last_response = Some((
                        CachedResponse {
                            status: status_code,
                            headers: resp_headers,
                            body: body_bytes,
                        },
                        Some(backend.id),
                        Some(backend.name.clone()),
                    ));
                    if can_retry
                        && !deadline.saturating_duration_since(Instant::now()).is_zero()
                    {
                        state.pool.mark_failover_out(backend.id);
                        continue;
                    }
                    break;
                }
                let response = CachedResponse {
                    status: status_code,
                    headers: resp_headers,
                    body: body_bytes,
                };
                let adapter_retry_limit = adapter.empty_nodes_retry_limit();
                if allow_empty_retry
                    && adapter.is_empty_nodes_response(status_code, &response.body)
                    && empty_retries_used
                        < adapter_retry_limit.min(MAX_EMPTY_NODE_RETRIES_PER_REQUEST)
                    && !deadline.saturating_duration_since(Instant::now()).is_zero()
                {
                    empty_retries_used += 1;
                    let message = adapter.empty_nodes_message();
                    state
                        .metrics
                        .empty_nodes_retries_total
                        .fetch_add(1, Ordering::Relaxed);
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: "empty_nodes".into(),
                        error: Some(message.into()),
                    });
                    lease.finish_neutral(latency_ms);
                    last_error = Some(message.into());
                    last_response = Some((response, Some(backend.id), Some(backend.name.clone())));
                    tried.retain(|id| *id != backend.id);
                    continue;
                }
                let (response, error_detail) = if status_code >= 400 {
                    let raw_error = sample_text(&response.body);
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: "client_error".into(),
                        error: Some(raw_error.clone()),
                    });
                    lease.finish_neutral(latency_ms);
                    let sanitized = scrub_upstream_client_error(state, response);
                    let detail = if sanitized.1 { Some(raw_error) } else { None };
                    (sanitized.0, detail)
                } else {
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: "success".into(),
                        error: None,
                    });
                    lease.finish_success(latency_ms);
                    (response, None)
                };
                return DispatchResult {
                    response,
                    attempts,
                    backend_id: Some(backend.id),
                    backend_name: Some(backend.name.clone()),
                    from_upstream: true,
                    upstream_status: Some(status_code),
                    error_detail,
                };
            }
            Err((outcome, message)) => {
                let latency_ms = attempt_start.elapsed().as_millis() as u64;
                attempts.push(AttemptRecord {
                    backend_id: backend.id,
                    backend_name: backend.name.clone(),
                    status: None,
                    latency_ms,
                    outcome: outcome.into(),
                    error: Some(message.clone()),
                });
                lease.finish_failure(latency_ms, &message);
                last_error = Some(message);
                if can_retry && !deadline.saturating_duration_since(Instant::now()).is_zero() {
                    state.pool.mark_failover_out(backend.id);
                    continue;
                }
                break;
            }
        }
    }

    if let Some((mut response, backend_id, backend_name)) = last_response {
        let original_status = response.status;
        let error_detail = if original_status >= 500 {
            Some(last_error.unwrap_or_else(|| format!("upstream returned HTTP {original_status}")))
        } else {
            None
        };
        let (from_upstream, upstream_status) = if original_status >= 500 {
            response = text_response(502, BAD_GATEWAY_BODY.into());
            (false, Some(original_status))
        } else {
            (true, Some(original_status))
        };
        return DispatchResult {
            response,
            attempts,
            backend_id,
            backend_name,
            from_upstream,
            upstream_status,
            error_detail,
        };
    }

    let detail = last_error.unwrap_or_else(|| "upstream request failed".into());
    let last_attempt = attempts.last();
    DispatchResult {
        response: text_response(502, BAD_GATEWAY_BODY.into()),
        backend_id: last_attempt.map(|a| a.backend_id),
        backend_name: last_attempt.map(|a| a.backend_name.clone()),
        attempts,
        from_upstream: false,
        upstream_status: None,
        error_detail: Some(detail),
    }
}

fn build_response_meta(response: &CachedResponse) -> ResponseMeta {
    let status = response.status;
    let userinfo = parse_subscription_userinfo(header_from_pairs(
        &response.headers,
        "subscription-userinfo",
    ));
    let response_kind =
        classify_upstream_response(status, &response.headers, &response.body);
    let node_count = if response_kind == ResponseKind::Subscription {
        extract_node_count(&response.headers, &response.body)
    } else {
        None
    };
    let error_sample = if status >= 400 {
        let sample = sample_text(&response.body);
        (!sample.is_empty()).then_some(sample)
    } else {
        None
    };
    ResponseMeta {
        response_kind,
        node_count,
        userinfo,
        error_sample,
    }
}

fn bump_response_metrics(state: &AppState, status: u16, failover: bool) {
    if status >= 400 {
        state.metrics.errors_total.fetch_add(1, Ordering::Relaxed);
    } else {
        state.metrics.allowed_total.fetch_add(1, Ordering::Relaxed);
    }
    if failover {
        state.metrics.failover_requests.fetch_add(1, Ordering::Relaxed);
    }
}

fn log_flight(
    state: &AppState,
    meta: &RequestMeta<'_>,
    flight: &FlightResult,
    cache_status: Option<&str>,
    header_cache_tag: Option<&str>,
) -> Response {
    let response = flight.response.as_ref();
    let status = response.status;
    let action = if status >= 400 {
        RequestAction::Error
    } else {
        RequestAction::Allow
    };
    let error_message = if status >= 400 {
        flight
            .error_message
            .clone()
            .or_else(|| flight.meta.error_sample.clone())
    } else {
        None
    };
    write_log(
        state,
        meta,
        LogDetails {
            status_code: status,
            upstream_status: flight.upstream_status,
            response_bytes: response.body.len() as u64,
            action,
            error_message,
            userinfo: flight.meta.userinfo.clone(),
            response_kind: Some(flight.meta.response_kind.as_str().into()),
            node_count: flight.meta.node_count,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            backend_id: flight.backend_id,
            backend_name: flight.backend_name.clone(),
            attempts: flight.attempts.clone(),
            cache_status: cache_status.map(str::to_string),
        },
    );
    bump_response_metrics(state, status, flight.failover());
    response_from_cached(
        response,
        action.as_str(),
        flight.attempt_count() as usize,
        header_cache_tag,
    )
}

fn finish_dispatch_response(
    state: &AppState,
    meta: &RequestMeta<'_>,
    result: DispatchResult,
) -> Response {
    let DispatchResult {
        response,
        attempts,
        backend_id,
        backend_name,
        upstream_status,
        error_detail,
        ..
    } = result;
    let response = Arc::new(response);
    let response_meta = Arc::new(build_response_meta(&response));
    let flight = FlightResult {
        response,
        meta: response_meta,
        used_stale: false,
        backend_id,
        backend_name,
        attempts,
        upstream_status,
        error_message: error_detail,
    };
    log_flight(state, meta, &flight, None, None)
}

fn log_cache_hit(
    state: &AppState,
    meta: &RequestMeta<'_>,
    cached: &CachedHit,
    cache_status: &str,
) {
    let response = cached.response.as_ref();
    let status = response.status;
    let action = if status >= 400 {
        RequestAction::Error
    } else {
        RequestAction::Allow
    };
    let error_message = if status >= 400 {
        cached.meta.error_sample.clone()
    } else {
        None
    };
    write_log(
        state,
        meta,
        LogDetails {
            status_code: status,
            upstream_status: Some(status),
            response_bytes: response.body.len() as u64,
            action,
            error_message,
            userinfo: cached.meta.userinfo.clone(),
            response_kind: Some(cached.meta.response_kind.as_str().into()),
            node_count: cached.meta.node_count,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            backend_id: None,
            backend_name: None,
            attempts: Vec::new(),
            cache_status: Some(cache_status.to_string()),
        },
    );
}

fn mask_block_response(
    state: &AppState,
    meta: &RequestMeta<'_>,
    status: StatusCode,
    message: &str,
) -> Response {
    let status_code = status.as_u16();
    state.metrics.blocked_total.fetch_add(1, Ordering::Relaxed);
    write_log(
        state,
        meta,
        LogDetails {
            status_code,
            upstream_status: None,
            response_bytes: message.len() as u64,
            action: RequestAction::Block,
            error_message: Some(message.to_string()),
            userinfo: None,
            response_kind: None,
            node_count: None,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            backend_id: None,
            backend_name: None,
            attempts: Vec::new(),
            cache_status: None,
        },
    );
    Response::builder()
        .status(status)
        .header("content-type", "text/plain; charset=utf-8")
        .header("x-subgate-action", "block")
        .body(Body::from(message.to_string()))
        .unwrap()
}

fn query_target_lower(query_raw: &str) -> String {
    form_urlencoded::parse(query_raw.as_bytes())
        .find(|(key, _)| key.eq_ignore_ascii_case("target"))
        .map(|(_, value)| value.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_clash_family_target(target: &str) -> bool {
    matches!(target, "clash" | "clashr" | "mihomo")
}

/// 解析本次响应实际对应的输出格式：`target=auto` 由后端按 UA 改写为具体目标，
/// 后处理必须用同一套解析结果判断，否则客户端拿到的 Clash 配置会跳过地区策略。
fn effective_output_target(query_raw: &str, headers: &HeaderMap) -> String {
    let requested = query_target_lower(query_raw);
    if requested != "auto" {
        return requested;
    }
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    crate::parser::resolve_auto_target(user_agent)
        .target
        .to_string()
}

fn decode_percent_twice(raw: &str) -> String {
    let once = percent_encoding::percent_decode_str(raw).decode_utf8_lossy();
    let twice = percent_encoding::percent_decode_str(&once).decode_utf8_lossy();
    twice.into_owned()
}

pub(crate) fn is_internal_callback_url(raw: &str) -> bool {
    let decoded = decode_percent_twice(raw.trim()).to_ascii_lowercase();
    decoded.contains("/__sg/f/")
        || decoded.ends_with("/__sg/f")
        || decoded.contains("node-mask.invalid")
}

pub(crate) fn is_internal_rule_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if crate::builtin_rules::rule_from_config_url(trimmed).is_some()
        || crate::rule_center::dynamic_rule_id_from_config_url(trimmed).is_some()
    {
        return true;
    }
    let decoded = decode_percent_twice(trimmed).to_ascii_lowercase();
    decoded.contains("/__sg/")
        || decoded.contains("rules.subgate.invalid")
        || decoded.contains("hidden.invalid")
}

pub(crate) fn sanitize_public_rule_url(raw: &str) -> String {
    if is_internal_rule_url(raw) {
        String::new()
    } else {
        raw.trim().to_string()
    }
}

/// Scrub upstream 4xx response bodies that would otherwise expose internal
/// callback origins, `/__sg/` routes, or `sgmask-` placeholders to public clients.
fn scrub_upstream_client_error(state: &AppState, response: CachedResponse) -> (CachedResponse, bool) {
    let body_text = String::from_utf8_lossy(&response.body);
    let lower = body_text.to_ascii_lowercase();
    let settings = state.get_settings();
    let callback_base = settings
        .node_mask_public_base_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let leaks_internal = lower.contains("/__sg/")
        || lower.contains("rules.subgate.invalid")
        || lower.contains("hidden.invalid")
        || lower.contains("sgmask-")
        || lower.contains("host.docker.internal")
        || lower.contains("127.0.0.1")
        || lower.contains("0.0.0.0")
        || lower.contains("[::1]")
        || lower.contains("localhost")
        || (!callback_base.is_empty() && lower.contains(&callback_base));
    if !leaks_internal {
        return (response, false);
    }
    (
        text_response(
            response.status,
            crate::i18n::localize("上游转换服务处理请求失败"),
        ),
        true,
    )
}

/// 判断查询对中是否为指向内部规则渲染的 config 参数（`__sg` 路径或内部占位域名）。
fn is_internal_config_pair(pair: &str) -> bool {
    let mut parts = pair.splitn(2, '=');
    let key = parts.next().unwrap_or("");
    if !key.eq_ignore_ascii_case("config") {
        return false;
    }
    let value = parts.next().unwrap_or("");
    is_internal_rule_url(value)
}

/// 日志与界面不展示内部 `__sg` 规则地址：去掉这类 config 参数，其余参数原样保留。
fn public_log_query(query: &str) -> String {
    if query.is_empty() {
        return String::new();
    }
    query
        .split('&')
        .filter(|pair| !is_internal_config_pair(pair))
        .collect::<Vec<_>>()
        .join("&")
}

fn public_log_url(url: &str) -> String {
    if is_internal_rule_url(url) && !url.contains('?') {
        return String::new();
    }
    match url.split_once('?') {
        Some((base, query)) => {
            let cleaned = public_log_query(query);
            if cleaned.is_empty() {
                base.to_string()
            } else {
                format!("{base}?{cleaned}")
            }
        }
        None => url.to_string(),
    }
}

fn has_multiple_config_params(query_raw: &str) -> bool {
    let mut seen: Option<String> = None;
    for (key, value) in form_urlencoded::parse(query_raw.as_bytes()) {
        if key.eq_ignore_ascii_case("config") {
            let trimmed = value.trim().to_string();
            if let Some(prev) = &seen {
                if prev != &trimmed {
                    return true;
                }
            } else {
                seen = Some(trimmed);
            }
        }
    }
    false
}

fn has_explicit_filename(query_raw: &str) -> bool {
    form_urlencoded::parse(query_raw.as_bytes())
        .any(|(key, value)| key.eq_ignore_ascii_case("filename") && !value.trim().is_empty())
}

fn default_filename_extension(path: &str, target: &str) -> &'static str {
    if path.eq_ignore_ascii_case("/getruleset") {
        return "list";
    }
    match target {
        "clash" | "clashr" | "mihomo" => "yaml",
        "singbox" | "sing-box" => "json",
        _ => "txt",
    }
}

/// 用户没有自定义 `filename` 时，用设置里的默认名称补 `content-disposition`，
/// 让客户端导入后显示「品牌 + 日期时间」而不是后端自带的默认名。
fn apply_default_subscription_filename(
    state: &AppState,
    response: &mut Response,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
) {
    if !is_guarded_path(path) || !(200..300).contains(&response.status().as_u16()) {
        return;
    }
    if has_explicit_filename(query_raw) {
        return;
    }
    let settings = state.get_settings();
    let name = crate::naming::render(
        &settings.default_subscription_name,
        &settings.brand_name,
        crate::naming::now_shanghai(),
    );
    let target = effective_output_target(query_raw, headers);
    let file_name = crate::naming::profile_filename(
        &name,
        &name,
        default_filename_extension(path, &target),
    );
    let value = crate::naming::content_disposition(&file_name);
    if let Ok(header) = HeaderValue::from_str(&value) {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_DISPOSITION, header);
    }
}

fn is_default_remote_config(
    requested: &str,
    configs: &[crate::models::RemoteConfigItem],
) -> bool {
    let requested = requested.trim();
    if requested.is_empty() {
        return false;
    }
    configs
        .iter()
        .find(|item| item.is_default)
        .or_else(|| configs.first())
        .is_some_and(|item| item.url.trim() == requested)
}

fn allow_create_region_groups(state: &AppState, parsed: &ParsedSubRequest) -> bool {
    let settings = state.get_settings();
    is_default_remote_config(&parsed.config_url, &settings.remote_configs)
}

fn apply_region_group_repair(response: &mut CachedResponse, target: &str, allow_create: bool) {
    if !(200..300).contains(&response.status) || response.body.is_empty() {
        return;
    }
    if !is_clash_family_target(target) {
        return;
    }
    let Some(repaired) = crate::region_groups::repair_clash_yaml(&response.body, allow_create)
    else {
        return;
    };
    response.body = Bytes::from(repaired);
    response.headers.retain(|(key, _)| {
        !matches!(
            key.to_ascii_lowercase().as_str(),
            "content-encoding" | "content-md5" | "digest" | "etag" | "last-modified"
        )
    });
}

async fn apply_region_policy_with_profile(
    state: &AppState,
    response: &mut CachedResponse,
    target: &str,
    rule_id: &str,
    profile: &crate::region_policy::RulePostprocessProfile,
) {
    if !(200..300).contains(&response.status) || response.body.is_empty() {
        return;
    }
    if !is_clash_family_target(target) {
        return;
    }
    let settings = state.get_settings();
    let config = crate::region_policy::RegionPolicyConfig {
        conflict: crate::region_policy::ConflictPolicy::parse(&settings.region_policy_conflict),
        priority: settings.region_priority.clone(),
        geo_fallback: settings.region_policy_geo_fallback,
        naming_format: profile.region_naming_format.clone(),
        fallback_name: profile.region_fallback_name.clone(),
        fallback_enabled: profile.region_fallback_enabled,
        prune_unused: profile.region_prune_unused,
        group_template: Some(profile.region_group_template.clone()),
        selectors: Some(profile.region_selectors.clone()),
        aliases: profile.region_aliases.clone(),
        extra_rules: profile.extra_rules.clone(),
        removed_groups: profile.removed_groups.clone(),
        drop_direct_only_groups: profile.drop_direct_only_groups,
    };
    let prepared = crate::region_policy::parse_clash_document(&response.body);
    let mut enrichment = crate::node_geo::GeoEnrichment::default();
    if let Ok(doc) = &prepared
        && settings.region_policy_geo_fallback
        && !settings.geo_mode.trim().eq_ignore_ascii_case("off")
    {
        let candidates = crate::region_policy::collect_geo_candidates_from_document(doc, &config);
        if !candidates.is_empty() {
            let budget = std::time::Duration::from_millis(crate::node_geo::ENRICH_TIMEOUT_MS);
            match tokio::time::timeout(
                budget,
                state.node_geo.enrich(&candidates, &state.geo, &settings),
            )
            .await
            {
                Ok(result) => enrichment = result,
                Err(_) => {
                    enrichment.degraded = true;
                    state
                        .metrics
                        .region_geo_timeouts_total
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    let mut outcome = match prepared {
        Ok(doc) => crate::region_policy::process_clash_document(
            doc,
            &enrichment.decisions,
            &config,
        ),
        Err(reason) => crate::region_policy::skipped_clash_outcome(reason),
    };
    outcome.report.rule_id = Some(rule_id.to_string());
    outcome.report.geo_lookups = enrichment.lookups;
    outcome.report.geo_cache_hits = enrichment.cache_hits;
    outcome.report.geo_degraded = enrichment.degraded;
    state
        .metrics
        .region_geo_lookups_total
        .fetch_add(enrichment.lookups as u64, Ordering::Relaxed);
    state
        .metrics
        .region_geo_cache_hits_total
        .fetch_add(enrichment.cache_hits as u64, Ordering::Relaxed);
    if let Some(reason) = outcome.report.fallback_reason.as_deref()
        && matches!(reason, "parse_failed" | "serialize_failed" | "body_too_large" | "not_utf8")
    {
        state
            .metrics
            .region_policy_errors_total
            .fetch_add(1, Ordering::Relaxed);
    }
    state.record_region_diagnostic(outcome.report.clone());
    if let Some(rewritten) = outcome.body {
        response.body = Bytes::from(rewritten);
        response.headers.retain(|(key, _)| {
            !matches!(
                key.to_ascii_lowercase().as_str(),
                "content-encoding" | "content-md5" | "digest" | "etag" | "last-modified"
            )
        });
        state
            .metrics
            .region_policy_applied_total
            .fetch_add(1, Ordering::Relaxed);
        state.metrics.region_policy_groups_created_total.fetch_add(
            outcome.report.groups_created.len() as u64,
            Ordering::Relaxed,
        );
        state.metrics.region_policy_conflicts_total.fetch_add(
            outcome.report.conflicts as u64,
            Ordering::Relaxed,
        );
        state.metrics.region_policy_unmatched_total.fetch_add(
            outcome.report.unmatched as u64,
            Ordering::Relaxed,
        );
    }
}

async fn apply_builtin_region_policy(
    state: &AppState,
    response: &mut CachedResponse,
    target: &str,
    rule: &'static crate::builtin_rules::BuiltinRule,
) {
    if !rule.has_region_policy() {
        return;
    }
    let settings = state.get_settings();
    apply_region_policy_with_profile(
        state,
        response,
        target,
        rule.id,
        &settings.rule_postprocess,
    )
    .await;
}

async fn apply_dynamic_region_policy(
    state: &AppState,
    response: &mut CachedResponse,
    target: &str,
    rule: &crate::rule_center::DynamicRule,
) {
    apply_region_policy_with_profile(state, response, target, &rule.id, &rule.profile).await;
}

async fn apply_response_region_policy(
    state: &AppState,
    response: &mut CachedResponse,
    target: &str,
    builtin_rule: Option<&'static crate::builtin_rules::BuiltinRule>,
    dynamic_rule: Option<&crate::rule_center::DynamicRule>,
    allow_create: bool,
) {
    if let Some(rule) = dynamic_rule {
        apply_dynamic_region_policy(state, response, target, rule).await;
        return;
    }
    if let Some(rule) = builtin_rule
        && rule.has_region_policy()
    {
        apply_builtin_region_policy(state, response, target, rule).await;
        return;
    }
    apply_region_group_repair(response, target, allow_create);
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_with_optional_mask(
    state: &AppState,
    method: &Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: &[u8],
    client_ip: &str,
    parsed: &ParsedSubRequest,
    pinned_backend: Option<i64>,
    sel_ctx: &SelectionContext,
    mask_enabled: bool,
    short_code: Option<&str>,
    explicit_builtin_rule: Option<&'static crate::builtin_rules::BuiltinRule>,
    explicit_dynamic_rule: Option<crate::rule_center::DynamicRule>,
) -> DispatchResult {
    let allow_create = allow_create_region_groups(state, parsed);
    let response_target = effective_output_target(query_raw, headers);
    let (builtin_rule, dynamic_rule) = if explicit_builtin_rule.is_some() || explicit_dynamic_rule.is_some() {
        (explicit_builtin_rule, explicit_dynamic_rule)
    } else {
        let settings = state.get_settings();
        let builtin = if settings.builtin_rules_enabled {
            crate::builtin_rules::rule_from_config_url(&parsed.config_url)
        } else {
            None
        };
        let dynamic = crate::rule_center::dynamic_rule_id_from_config_url(&parsed.config_url)
            .and_then(|id| {
                settings
                    .dynamic_rules
                    .iter()
                    .find(|rule| rule.id == id && rule.status == "published")
                    .cloned()
            });
        (builtin, dynamic)
    };
    if mask_enabled && path == crate::node_mask::MASK_SUPPORTED_PATH {
        let mut masked = match crate::node_mask::prepare_masked_request(
            state,
            query_raw,
            headers,
            short_code,
        )
        .await
        {
            Ok(masked) => masked,
            Err(err) => {
                return DispatchResult {
                    response: text_response(err.status, err.message.clone()),
                    attempts: Vec::new(),
                    backend_id: None,
                    backend_name: None,
                    from_upstream: false,
                    upstream_status: None,
                    error_detail: Some(err.message),
                };
            }
        };
        masked.mark_dispatching();
        let mut result = dispatch_upstream(
            state,
            method,
            path,
            masked.forward_query_raw(),
            headers,
            body_bytes,
            client_ip,
            parsed,
            pinned_backend,
            sel_ctx,
        )
        .await;
        if let Some(name) = result.backend_name.as_deref() {
            masked.mark_backend(name);
        }
        if result.from_upstream && (200..300).contains(&result.response.status) {
            if let Err(message) = masked.restore_response(&mut result.response) {
                let detail = format!("节点脱敏响应还原失败：{message}");
                result.response = text_response(502, "节点脱敏响应还原失败".into());
                result.from_upstream = false;
                result.error_detail = Some(detail.clone());
                masked.finish_failure(&detail);
                return result;
            }
            masked.finish_success();
            apply_response_region_policy(
                state,
                &mut result.response,
                &response_target,
                builtin_rule,
                dynamic_rule.as_ref(),
                allow_create,
            )
            .await;
        } else {
            let reason = result
                .error_detail
                .clone()
                .unwrap_or_else(|| format!("后端返回 HTTP {}", result.response.status));
            masked.finish_failure(&reason);
        }
        return result;
    }
    let mut result = dispatch_upstream(
        state,
        method,
        path,
        query_raw,
        headers,
        body_bytes,
        client_ip,
        parsed,
        pinned_backend,
        sel_ctx,
    )
    .await;
    if result.from_upstream && (200..300).contains(&result.response.status) {
        apply_response_region_policy(
            state,
            &mut result.response,
            &response_target,
            builtin_rule,
            dynamic_rule.as_ref(),
            allow_create,
        )
        .await;
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_guarded_proxy(
    state: &AppState,
    method: Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Response {
    handle_guarded_request(
        state,
        method,
        path,
        query_raw,
        path,
        query_raw,
        None,
        headers,
        body_bytes,
        client_ip,
        peer_trusted_proxy,
    )
    .await
}

/// Serve /d/<code> through the exact same guard/cache/upstream/log pipeline as
/// /sub while keeping the public path and resolved long URL in the log.
#[allow(clippy::too_many_arguments)]
pub async fn handle_guarded_short_link(
    state: &AppState,
    method: Method,
    original_path: &str,
    original_query: &str,
    target_path: &str,
    target_query: &str,
    code: &str,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Response {
    handle_guarded_request(
        state,
        method,
        target_path,
        target_query,
        original_path,
        original_query,
        Some(code),
        headers,
        body_bytes,
        client_ip,
        peer_trusted_proxy,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn handle_guarded_request(
    state: &AppState,
    method: Method,
    path: &str,
    query_raw: &str,
    origin_path: &str,
    origin_query: &str,
    short_code: Option<&str>,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Response {
    let start = Instant::now();
    let ts = now_ms();
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let settings = state.get_settings();
    let request_url = build_request_url(headers, origin_path, origin_query, peer_trusted_proxy);
    let resolved_url = short_code
        .map(|_| build_request_url(headers, path, query_raw, peer_trusted_proxy));
    let trusted_request_origin = extract_url_origin(&request_url)
        .filter(|origin| is_trusted_callback_origin(origin, state, &settings, peer_trusted_proxy));
    let safe_request_url = trusted_request_origin
        .as_deref()
        .map(|origin| format!("{origin}{origin_path}"));
    let parsed = parse_subscription_request(path, query_raw);
    let auto_target_query = if parsed.target == "auto" {
        let effective_ua = upstream_user_agent(headers)
            .and_then(|value| value.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        rewrite_auto_target_query(query_raw, &effective_ua)
    } else {
        None
    };
    let mut upstream_query_owned = auto_target_query;
    let builtin_config_rule = crate::builtin_rules::rule_from_config_url(&parsed.config_url);
    let dynamic_config_rule = crate::rule_center::dynamic_rule_id_from_config_url(&parsed.config_url)
        .and_then(|id| {
            settings
                .dynamic_rules
                .iter()
                .find(|rule| rule.id == id && rule.status == "published")
                .cloned()
        });
    if let Some(rule) = &dynamic_config_rule {
        let fetch_url = crate::rule_center::dynamic_rule_fetch_url(
            &rule.id,
            &settings,
            safe_request_url.as_deref(),
        );
        let base_query = upstream_query_owned.as_deref().unwrap_or(query_raw);
        if let Some(rewritten) = rewrite_config_query(base_query, &fetch_url) {
            upstream_query_owned = Some(rewritten);
        }
    } else if let Some(rule) = builtin_config_rule {
        let fetch_url = crate::builtin_rules::upstream_fetch_url_for_request(
            rule,
            &settings,
            safe_request_url.as_deref(),
        );
        let base_query = upstream_query_owned.as_deref().unwrap_or(query_raw);
        if let Some(rewritten) = rewrite_config_query(base_query, &fetch_url) {
            upstream_query_owned = Some(rewritten);
        }
    }
    let upstream_query = upstream_query_owned.as_deref().unwrap_or(query_raw);

    let meta = RequestMeta {
        ts,
        start,
        method: &method,
        query_raw,
        origin_path,
        origin_query,
        request_url: &request_url,
        resolved_url: resolved_url.as_deref(),
        short_code,
        client_ip: &client_ip,
        user_agent,
        parsed: &parsed,
    };

    if has_multiple_config_params(query_raw) {
        return mask_block_response(
            state,
            &meta,
            StatusCode::BAD_REQUEST,
            "不支持同时传入多个不同的 config 参数",
        );
    }

    let decision = state
        .guard
        .evaluate(&client_ip, user_agent, &parsed, &settings);

    if !decision.allowed {
        match decision.action {
            RequestAction::Ratelimit => {
                state.metrics.ratelimited_total.fetch_add(1, Ordering::Relaxed);
            }
            _ => {
                state.metrics.blocked_total.fetch_add(1, Ordering::Relaxed);
            }
        }
        let matched = decision.matched_rule;
        write_log(
            state,
            &meta,
            LogDetails {
                status_code: decision.status_code,
                upstream_status: None,
                response_bytes: 0,
                action: decision.action,
                error_message: Some(decision.message.to_string()),
                userinfo: None,
                response_kind: None,
                node_count: None,
                matched_rule_id: matched.as_ref().map(|r| r.id),
                matched_rule_type: matched.as_ref().map(|r| r.rule_type),
                matched_rule_value: matched.map(|r| r.pattern),
                backend_id: None,
                backend_name: None,
                attempts: Vec::new(),
                cache_status: None,
            },
        );
        return Response::builder()
            .status(StatusCode::from_u16(decision.status_code).unwrap_or(StatusCode::FORBIDDEN))
            .header("content-type", "text/plain; charset=utf-8")
            .header("x-subgate-action", decision.action.as_str())
            .body(Body::from(decision.message))
            .unwrap();
    }

    let config_for_validation = if builtin_config_rule.is_some() || dynamic_config_rule.is_some() {
        ""
    } else {
        parsed.config_url.as_str()
    };
    if let Err(err) = crate::net_guard::validate_forward_targets(
        &parsed.sub_urls,
        config_for_validation,
        state.outbound.policy(),
    ) {
        return mask_block_response(state, &meta, StatusCode::BAD_REQUEST, err.message());
    }

    let forward_depth = crate::short_links::request_forward_depth(headers);
    if forward_depth > crate::short_links::MAX_SUBGATE_FORWARD_DEPTH {
        return mask_block_response(
            state,
            &meta,
            StatusCode::BAD_REQUEST,
            "转换请求嵌套层级过深，请检查后端配置是否形成循环",
        );
    }
    if let Some(message) = crate::short_links::find_source_cycle_request(
        path,
        query_raw,
        headers,
        &settings,
        peer_trusted_proxy,
        Some(&state.config.host),
        Some(state.config.port),
        &state.db,
    ) {
        return mask_block_response(state, &meta, StatusCode::BAD_REQUEST, message);
    }

    let mask_enabled = settings.node_mask_enabled;
    if mask_enabled {
        if crate::node_mask::is_unsupported_path_in_mask_mode(path) {
            return mask_block_response(
                state,
                &meta,
                StatusCode::FORBIDDEN,
                "节点脱敏模式开启时暂不支持该接口",
            );
        }
        if path == crate::node_mask::MASK_SUPPORTED_PATH
            && let Err(message) = crate::node_mask::validate_mask_request_query(query_raw)
        {
            return mask_block_response(state, &meta, StatusCode::BAD_REQUEST, &message);
        }
    }

    let routing = state.pool.routing();
    let sel_ctx = SelectionContext {
        client_ip: client_ip.clone(),
        sub_id: parsed.sub_ids.first().cloned(),
        sticky_url: if !parsed.sub_urls.is_empty() {
            parsed.sub_urls.join("|")
        } else {
            parsed.config_url.clone()
        },
    };

    let policy_fingerprint = {
        let base = policy_fingerprint_for(&parsed, &settings, dynamic_config_rule.as_ref())
            .unwrap_or_default();
        let mut extra = format!(
            "mask={mask_enabled}|name={}|brand={}",
            settings.default_subscription_name, settings.brand_name
        );
        if upstream_query != query_raw {
            use sha2::Digest;
            let hash = hex::encode(sha2::Sha256::digest(upstream_query.as_bytes()));
            extra.push_str("|uq=");
            extra.push_str(&hash[..16]);
        }
        Some(if base.is_empty() {
            extra
        } else {
            format!("{base}|{extra}")
        })
    };
    let cache_eligible =
        routing.cache_enabled && method == Method::GET && body_bytes.is_empty();
    if cache_eligible {
        let cache_key = cache_key_for(path, query_raw, headers, policy_fingerprint.as_deref());
        if let Some(hit) = state.cache.get_fresh(&cache_key) {
            state.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
            log_cache_hit(state, &meta, &hit, "hit");
            if hit.response.status < 400 {
                state.metrics.allowed_total.fetch_add(1, Ordering::Relaxed);
            } else {
                state.metrics.errors_total.fetch_add(1, Ordering::Relaxed);
            }
            let action = if hit.response.status >= 400 {
                "error"
            } else {
                "allow"
            };
            let mut response = response_from_cached(&hit.response, action, 0, Some("hit"));
            apply_default_subscription_filename(state, &mut response, path, query_raw, headers);
            return response;
        }

        loop {
            match state.cache.begin_flight(&cache_key) {
                FlightRole::Leader(leader) => {
                    state.cache.note_miss();
                    state.metrics.cache_misses.fetch_add(1, Ordering::Relaxed);
                    let result = dispatch_with_optional_mask(
                        state,
                        &method,
                        path,
                        upstream_query,
                        headers,
                        &body_bytes,
                        &client_ip,
                        &parsed,
                        None,
                        &sel_ctx,
                        mask_enabled,
                        short_code,
                        if settings.builtin_rules_enabled {
                            builtin_config_rule
                        } else {
                            None
                        },
                        dynamic_config_rule.clone(),
                    )
                    .await;
                    let cacheable = result.from_upstream
                        && (200..300).contains(&result.response.status)
                        && result.response.body.len() as u64 <= routing.cache_max_body_bytes;
                    let stale = if routing.cache_stale_if_error
                        && (result.response.status >= 500 || !result.from_upstream)
                    {
                        let max_age_ms =
                            (routing.cache_ttl_sec as i64 * 1000 * 10).max(3_600_000);
                        state.cache.get_stale(&cache_key, max_age_ms)
                    } else {
                        None
                    };
                    let DispatchResult {
                        response,
                        attempts,
                        backend_id,
                        backend_name,
                        upstream_status,
                        error_detail,
                        ..
                    } = result;
                    let mut used_stale = false;
                    let (response, response_meta, final_status, final_error) =
                        if let Some(hit) = stale {
                            state.cache.note_stale_hit();
                            state.metrics.cache_stale.fetch_add(1, Ordering::Relaxed);
                            used_stale = true;
                            (hit.response, hit.meta, None, None)
                        } else {
                            let response = Arc::new(response);
                            let meta = Arc::new(build_response_meta(&response));
                            (response, meta, upstream_status, error_detail)
                        };
                    if cacheable && !used_stale {
                        let to_cache = if response
                            .headers
                            .iter()
                            .any(|(key, _)| key.eq_ignore_ascii_case("set-cookie"))
                        {
                            Arc::new(CachedResponse {
                                status: response.status,
                                headers: response
                                    .headers
                                    .iter()
                                    .filter(|(key, _)| {
                                        !key.eq_ignore_ascii_case("set-cookie")
                                    })
                                    .cloned()
                                    .collect(),
                                body: response.body.clone(),
                            })
                        } else {
                            Arc::clone(&response)
                        };
                        state.cache.insert(
                            cache_key.clone(),
                            to_cache,
                            Arc::clone(&response_meta),
                            routing.cache_ttl_sec,
                            routing.cache_max_entries,
                        );
                    }
                    let flight = Arc::new(FlightResult {
                        response: Arc::clone(&response),
                        meta: Arc::clone(&response_meta),
                        used_stale,
                        backend_id,
                        backend_name,
                        attempts,
                        upstream_status: final_status,
                        error_message: final_error,
                    });
                    leader.complete(Arc::clone(&flight));
                    let log_status = if used_stale { "stale" } else { "miss" };
                    let mut response = log_flight(
                        state,
                        &meta,
                        flight.as_ref(),
                        Some(log_status),
                        Some(log_status),
                    );
                    apply_default_subscription_filename(
                        state,
                        &mut response,
                        path,
                        query_raw,
                        headers,
                    );
                    return response;
                }
                FlightRole::Waiter(mut rx) => {
                    let flight = loop {
                        let current = rx.borrow().clone();
                        if let Some(value) = current {
                            break Some(value);
                        }
                        if rx.changed().await.is_err() {
                            break None;
                        }
                    };
                    let Some(flight) = flight else {
                        // Leader was cancelled; re-check cache / become leader.
                        if let Some(hit) = state.cache.get_fresh(&cache_key) {
                            state.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
                            log_cache_hit(state, &meta, &hit, "hit");
                            if hit.response.status < 400 {
                                state.metrics.allowed_total.fetch_add(1, Ordering::Relaxed);
                            } else {
                                state.metrics.errors_total.fetch_add(1, Ordering::Relaxed);
                            }
                            let action = if hit.response.status >= 400 {
                                "error"
                            } else {
                                "allow"
                            };
                            let mut response =
                                response_from_cached(&hit.response, action, 0, Some("hit"));
                            apply_default_subscription_filename(
                                state,
                                &mut response,
                                path,
                                query_raw,
                                headers,
                            );
                            return response;
                        }
                        continue;
                    };
                    state.cache.note_coalesced();
                    state.metrics.cache_coalesced.fetch_add(1, Ordering::Relaxed);
                    let cache_tag = if flight.used_stale {
                        "stale"
                    } else {
                        "coalesced"
                    };
                    let mut response = log_flight(
                        state,
                        &meta,
                        flight.as_ref(),
                        Some(cache_tag),
                        Some(cache_tag),
                    );
                    apply_default_subscription_filename(
                        state,
                        &mut response,
                        path,
                        query_raw,
                        headers,
                    );
                    return response;
                }
            }
        }
    }

    let result = dispatch_with_optional_mask(
        state,
        &method,
        path,
        upstream_query,
        headers,
        &body_bytes,
        &client_ip,
        &parsed,
        None,
        &sel_ctx,
        mask_enabled,
        short_code,
        if settings.builtin_rules_enabled {
            builtin_config_rule
        } else {
            None
        },
        dynamic_config_rule,
    )
    .await;
    let mut response = finish_dispatch_response(state, &meta, result);
    apply_default_subscription_filename(state, &mut response, path, query_raw, headers);
    response
}

struct EphemeralCallbackGuard<'a> {
    state: &'a AppState,
    token: String,
}

impl Drop for EphemeralCallbackGuard<'_> {
    fn drop(&mut self) {
        self.state.node_mask.remove_ephemeral_callback(&self.token);
    }
}

fn map_agg_target_to_sub(explicit_target: Option<&str>) -> &'static str {
    match explicit_target
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "clash" | "mihomo" => "clash",
        "singbox" | "sing-box" => "singbox",
        "base64" | "mixed" | "shadowrocket" => "mixed",
        "uri" | "v2ray" | "plain" => "v2ray",
        _ => "auto",
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_agg_rule_conversion(
    state: &AppState,
    method: Method,
    origin_path: &str,
    origin_query: &str,
    headers: &HeaderMap,
    client_ip: String,
    peer_trusted_proxy: bool,
    prepared: crate::aggregation::PreparedAggProfile,
    explicit_target: Option<&str>,
    effective_rule_url: &str,
    via: &str,
    short_code: Option<&str>,
) -> Response {
    let start = Instant::now();
    let ts = now_ms();
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let settings = state.get_settings();
    let request_url = build_request_url(headers, origin_path, origin_query, peer_trusted_proxy);
    let trusted_request_origin = extract_url_origin(&request_url)
        .filter(|origin| is_trusted_callback_origin(origin, state, &settings, peer_trusted_proxy));
    let safe_request_url = trusted_request_origin
        .as_deref()
        .map(|origin| format!("{origin}{origin_path}"));
    let builtin_config_rule = crate::builtin_rules::rule_from_config_url(effective_rule_url);
    let dynamic_config_rule =
        crate::rule_center::dynamic_rule_id_from_config_url(effective_rule_url).and_then(|id| {
            settings
                .dynamic_rules
                .iter()
                .find(|rule| rule.id == id && rule.status == "published")
                .cloned()
        });
    if builtin_config_rule.is_none() && dynamic_config_rule.is_none() {
        if effective_rule_url.starts_with('/') {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header("content-type", "text/plain; charset=utf-8")
                .header("cache-control", "no-store")
                .body(Body::from(crate::i18n::localize("规则链接格式无效")))
                .unwrap();
        }
        if let Err(err) = crate::net_guard::validate_forward_targets(
            &[],
            effective_rule_url,
            state.outbound.policy(),
        ) {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header("content-type", "text/plain; charset=utf-8")
                .header("cache-control", "no-store")
                .body(Body::from(crate::i18n::localize(err.message())))
                .unwrap();
        }
    }

    let ephemeral_token = match state
        .node_mask
        .put_ephemeral_callback(prepared.output.body.into_bytes(), "text/plain; charset=utf-8")
    {
        Ok(token) => token,
        Err(err) => {
            return Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .header("content-type", "text/plain; charset=utf-8")
                .header("cache-control", "no-store")
                .body(Body::from(crate::i18n::localize(&err)))
                .unwrap();
        }
    };
    let _callback_guard = EphemeralCallbackGuard {
        state,
        token: ephemeral_token.clone(),
    };

    let service_origin =
        resolve_service_callback_origin_for_peer(state, &settings, headers, peer_trusted_proxy);
    let callback_url = format!(
        "{service_origin}{}{ephemeral_token}",
        crate::node_mask::MASK_CALLBACK_PREFIX
    );
    let upstream_config_url = if let Some(rule) = &dynamic_config_rule {
        crate::rule_center::dynamic_rule_fetch_url(&rule.id, &settings, safe_request_url.as_deref())
    } else if let Some(rule) = builtin_config_rule {
        crate::builtin_rules::upstream_fetch_url_for_request(
            rule,
            &settings,
            safe_request_url.as_deref(),
        )
    } else {
        effective_rule_url.to_string()
    };

    let requested_target = map_agg_target_to_sub(explicit_target);
    let base_query = {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("target", requested_target);
        ser.append_pair("url", &callback_url);
        ser.append_pair("config", &upstream_config_url);
        ser.append_pair("emoji", "true");
        ser.append_pair("new_name", "true");
        ser.finish()
    };

    let upstream_query = if requested_target == "auto" {
        let effective_ua = upstream_user_agent(headers)
            .and_then(|value| value.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        rewrite_auto_target_query(&base_query, &effective_ua).unwrap_or(base_query)
    } else {
        base_query
    };

    let parsed = parse_subscription_request("/sub", &upstream_query);
    let sanitized_rule_url = sanitize_public_rule_url(effective_rule_url);
    // Keep internal ephemeral callback URLs (/__sg/f/<token>) out of audit logs,
    // analytics, and domain/sub-id guard matching.
    let log_parsed = ParsedSubRequest {
        target: parsed.target.clone(),
        config_url: sanitized_rule_url.clone(),
        sub_urls: Vec::new(),
        sub_domains: Vec::new(),
        sub_ids: Vec::new(),
    };
    let meta = RequestMeta {
        ts,
        start,
        method: &method,
        query_raw: &upstream_query,
        origin_path,
        origin_query,
        request_url: &request_url,
        resolved_url: None,
        short_code,
        client_ip: &client_ip,
        user_agent,
        parsed: &log_parsed,
    };

    let sel_ctx = SelectionContext {
        client_ip: client_ip.clone(),
        sub_id: None,
        sticky_url: format!("agg:{}", prepared.profile_id),
    };

    // mask_enabled is false because the ephemeral /__sg/f/<token> callback is
    // already scoped to this request and cleaned up immediately on drop.
    let result = dispatch_with_optional_mask(
        state,
        &method,
        "/sub",
        &upstream_query,
        headers,
        &[],
        &client_ip,
        &parsed,
        None,
        &sel_ctx,
        false,
        short_code,
        if settings.builtin_rules_enabled {
            builtin_config_rule
        } else {
            None
        },
        dynamic_config_rule,
    )
    .await;

    let response_status = result.response.status;
    let is_head = method == Method::HEAD;
    let mut response = finish_dispatch_response(state, &meta, result);
    response
        .headers_mut()
        .insert(axum::http::header::VARY, HeaderValue::from_static("User-Agent"));
    if !response
        .headers()
        .contains_key(axum::http::header::CONTENT_DISPOSITION)
        && let Ok(value) = HeaderValue::from_str(&format!(
            "attachment; filename=\"{}\"",
            prepared.output.filename
        ))
    {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_DISPOSITION, value);
    }
    if !response.headers().contains_key("subscription-userinfo")
        && let Some(userinfo) = prepared.output.userinfo.as_deref()
        && let Ok(value) = HeaderValue::from_str(userinfo)
    {
        response
            .headers_mut()
            .insert("subscription-userinfo", value);
    }
    if !response.headers().contains_key("profile-update-interval")
        && let Ok(value) = HeaderValue::from_str(&prepared.output.update_interval_hours.to_string())
    {
        response
            .headers_mut()
            .insert("profile-update-interval", value);
    }
    if is_head {
        *response.body_mut() = Body::empty();
    }

    if response_status < 500 {
        let _ = crate::aggregation::record_profile_access_by_id(
            &state.db,
            prepared.profile_id,
            crate::aggregation::AggAccessLogInput {
                client_ip: &client_ip,
                user_agent,
                format: &parsed.target,
                via,
                short_code: short_code.unwrap_or(""),
                rule_url: &sanitized_rule_url,
                node_count: prepared.output.node_count,
                status: response_status,
                ts,
            },
        );
    }

    response
}

#[cfg(test)]
mod tests {
    use super::upstream_user_agent;
    use axum::http::{HeaderMap, HeaderValue};
    use crate::parser::parse_subscription_request;

    #[test]
    fn subscription_identity_requires_confirmed_subscription_response() {
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fairport.example.com%2Fsub%3Ftoken%3Dtok_alpha123",
        );
        let info = crate::parser::parse_subscription_userinfo(Some(
            "upload=1; download=2; total=3; expire=4",
        ));
        let confirmed = super::confirmed_subscription_fields(
            Some("subscription"),
            &parsed,
            info.clone(),
            Some(12),
        );
        assert_eq!(
            confirmed.sub_urls,
            vec!["https://airport.example.com/sub?token=tok_alpha123"]
        );
        assert_eq!(confirmed.sub_domains, vec!["airport.example.com"]);
        assert_eq!(confirmed.sub_ids, vec!["tok_alpha123"]);
        assert_eq!(confirmed.node_count, Some(12));
        assert!(confirmed.userinfo.is_some());

        for response_kind in [Some("other"), None] {
            let fields =
                super::confirmed_subscription_fields(response_kind, &parsed, info.clone(), Some(12));
            assert!(fields.sub_urls.is_empty());
            assert!(fields.sub_domains.is_empty());
            assert!(fields.sub_ids.is_empty());
            assert!(fields.userinfo.is_none());
            assert!(fields.node_count.is_none());
        }
    }

    #[test]
    fn log_urls_hide_internal_rule_paths() {
        let query = "target=clash&config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fsubgate-default.ini&insert=false";
        let cleaned = super::public_log_query(query);
        assert!(!cleaned.contains("__sg"));
        assert!(!cleaned.contains("rules.subgate.invalid"));
        assert!(cleaned.contains("target=clash"));
        assert!(cleaned.contains("insert=false"));

        let plain = super::public_log_query("target=clash&config=https%3A%2F%2Fexample.com%2Fr.ini");
        assert_eq!(plain, "target=clash&config=https%3A%2F%2Fexample.com%2Fr.ini");

        let url = super::public_log_url(
            "https://sub.example.com/agg/2a6xunjd3wyx9e74qq64u4ry?target=clash&config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fsubgate-default.ini",
        );
        assert_eq!(
            url,
            "https://sub.example.com/agg/2a6xunjd3wyx9e74qq64u4ry?target=clash"
        );
        assert!(super::is_internal_config_pair(
            "config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fsubgate-default.ini"
        ));
        assert!(!super::is_internal_config_pair("config=https://example.com/r.ini"));
    }

    #[test]
    fn default_filename_helpers_follow_explicit_input_and_target() {
        assert!(super::has_explicit_filename("filename=my-sub&target=clash"));
        assert!(!super::has_explicit_filename("filename=%20&target=clash"));
        assert!(!super::has_explicit_filename("target=clash"));
        assert_eq!(super::default_filename_extension("/sub", "clash"), "yaml");
        assert_eq!(super::default_filename_extension("/sub", "mihomo"), "yaml");
        assert_eq!(super::default_filename_extension("/sub", "singbox"), "json");
        assert_eq!(super::default_filename_extension("/sub", "surge"), "txt");
        assert_eq!(super::default_filename_extension("/getruleset", "clash"), "list");
    }

    #[test]
    fn auto_target_resolves_to_concrete_output_for_post_processing() {
        let mut headers = HeaderMap::new();
        headers.insert("user-agent", HeaderValue::from_static("clash-verge/v2.6.0"));
        assert_eq!(
            super::effective_output_target("target=auto&url=x", &headers),
            "clash"
        );

        headers.insert("user-agent", HeaderValue::from_static("Surge iOS/3300"));
        assert_eq!(
            super::effective_output_target("target=auto&url=x", &headers),
            "surge"
        );

        headers.insert("user-agent", HeaderValue::from_static("Mozilla/5.0"));
        assert_eq!(
            super::effective_output_target("target=clash&url=x", &headers),
            "clash"
        );
        assert_eq!(
            super::effective_output_target("target=mihomo&url=x", &headers),
            "mihomo"
        );
        assert!(super::is_clash_family_target("clash"));
        assert!(super::is_clash_family_target("clashr"));
        assert!(super::is_clash_family_target("mihomo"));
        assert!(!super::is_clash_family_target("surge"));
        assert!(!super::is_clash_family_target("auto"));
    }

    #[test]
    fn browser_user_agent_is_normalized_for_upstream_requests() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "user-agent",
            HeaderValue::from_static(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/159 Safari/537.36 Edg/159",
            ),
        );
        assert_eq!(
            upstream_user_agent(&headers).unwrap().to_str().unwrap(),
            "clash-verge/v2.6.0"
        );

        headers.insert("user-agent", HeaderValue::from_static("FlClash/0.8.80"));
        assert_eq!(
            upstream_user_agent(&headers).unwrap().to_str().unwrap(),
            "FlClash/0.8.80"
        );

        headers.remove("user-agent");
        assert!(upstream_user_agent(&headers).is_none());
    }

    #[test]
    fn cache_key_includes_effective_user_agent() {
        let mut browser = HeaderMap::new();
        browser.insert("user-agent", HeaderValue::from_static("Mozilla/5.0 Firefox/120"));
        let mut clash = HeaderMap::new();
        clash.insert("user-agent", HeaderValue::from_static("clash-verge/v2.6.0"));
        let mut flclash = HeaderMap::new();
        flclash.insert("user-agent", HeaderValue::from_static("FlClash/0.8.80"));

        let browser_key = super::cache_key_for("/sub", "target=auto&url=x", &browser, None);
        assert_eq!(browser_key, super::cache_key_for("/sub", "target=auto&url=x", &clash, None));
        assert_ne!(browser_key, super::cache_key_for("/sub", "target=auto&url=x", &flclash, None));
        assert_eq!(browser_key, super::cache_key_for("/sub", "target=auto&url=x", &browser, None));
    }

    #[test]
    fn request_url_uses_host_and_optional_forwarded_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_static("sub.example.com:27100"));
        assert_eq!(
            super::build_request_url(&headers, "/sub", "target=clash&url=x", false),
            "http://sub.example.com:27100/sub?target=clash&url=x"
        );
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https, http"));
        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static("edge.example.com, internal"),
        );
        assert_eq!(
            super::build_request_url(&headers, "/sub", "", false),
            "http://sub.example.com:27100/sub"
        );
        assert_eq!(
            super::build_request_url(&headers, "/sub", "target=clash", true),
            "https://edge.example.com/sub?target=clash"
        );
        let mut bad = HeaderMap::new();
        bad.insert("host", HeaderValue::from_static("bad host/path"));
        assert_eq!(
            super::build_request_url(&bad, "/sub", "a=1", false),
            "/sub?a=1"
        );
    }

    #[test]
    fn create_missing_region_groups_only_for_default_remote_config() {
        use crate::models::RemoteConfigItem;
        let item = |url: &str, is_default: bool| RemoteConfigItem {
            group: "g".into(),
            label: url.into(),
            url: url.into(),
            tags: Vec::new(),
            is_default,
            builtin_id: None,
            dynamic_rule_id: None,
        };
        let fallback = vec![item("https://cfg.example/a.ini", false), item("https://cfg.example/b.ini", false)];
        assert!(super::is_default_remote_config(" https://cfg.example/a.ini ", &fallback));
        assert!(!super::is_default_remote_config("https://cfg.example/b.ini", &fallback));
        assert!(!super::is_default_remote_config("", &fallback));
        assert!(!super::is_default_remote_config("https://cfg.example/a.ini", &[]));
        let explicit = vec![item("https://cfg.example/a.ini", false), item("https://cfg.example/b.ini", true)];
        assert!(super::is_default_remote_config("https://cfg.example/b.ini", &explicit));
        assert!(!super::is_default_remote_config("https://cfg.example/a.ini", &explicit));
    }
    #[test]
    fn region_group_repair_is_target_gated_and_refreshes_headers() {
        let yaml = r#"proxies:
  - name: "🇭🇰 net-hk-01"
    type: vless
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: ["DIRECT"]
    url: http://www.gstatic.com/generate_204
    interval: 300
"#;
        let make_response = || crate::cache::CachedResponse {
            status: 200,
            headers: vec![
                ("content-type".into(), "text/yaml; charset=utf-8".into()),
                ("etag".into(), "\"upstream\"".into()),
            ],
            body: bytes::Bytes::from(yaml),
        };

        let mut non_clash = make_response();
        super::apply_region_group_repair(&mut non_clash, "singbox", false);
        assert_eq!(non_clash.body.as_ref(), yaml.as_bytes());
        assert!(non_clash.headers.iter().any(|(key, _)| key == "etag"));

        let mut auto_target = make_response();
        super::apply_region_group_repair(&mut auto_target, "auto", false);
        assert_eq!(auto_target.body.as_ref(), yaml.as_bytes());

        let mut mihomo = make_response();
        super::apply_region_group_repair(&mut mihomo, "mihomo", false);
        assert_ne!(mihomo.body.as_ref(), yaml.as_bytes());

        let mut clash = make_response();
        super::apply_region_group_repair(&mut clash, "clash", false);
        let repaired = String::from_utf8(clash.body.to_vec()).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&repaired).unwrap();
        let hk_members = doc
            .get("proxy-groups")
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| {
                group.get("name").and_then(serde_yaml::Value::as_str)
                    == Some("🇭🇰 香港节点")
            })
            .and_then(|group| group.get("proxies"))
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(serde_yaml::Value::as_str)
            .collect::<Vec<_>>();
        assert_eq!(hk_members, vec!["🇭🇰 net-hk-01"]);
        assert!(clash.headers.iter().all(|(key, _)| key != "etag"));

        let mut malformed = crate::cache::CachedResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: bytes::Bytes::from_static(b"not: [valid"),
        };
        super::apply_region_group_repair(&mut malformed, "clash", false);
        assert_eq!(malformed.body.as_ref(), b"not: [valid");
    }

    #[test]
    fn internal_rule_and_duplicate_config_helpers_work() {
        assert!(super::is_internal_rule_url("/__sg/rules/subgate-default.ini"));
        assert!(super::is_internal_rule_url(
            "https://sub.example.com/__sg/rules/subgate-default.ini"
        ));
        assert!(super::is_internal_rule_url(
            "https%253A%252F%252Frules.subgate.invalid%252F__sg%252Frules%252Ffoo.ini"
        ));
        assert!(super::is_internal_callback_url(
            "http://127.0.0.1:27100/__sg/f/abc123"
        ));
        assert_eq!(
            super::sanitize_public_rule_url("https://sub.example.com/__sg/rules/a.ini"),
            ""
        );
        assert_eq!(
            super::sanitize_public_rule_url("https://example.com/r.ini"),
            "https://example.com/r.ini"
        );
        assert!(super::has_multiple_config_params(
            "target=clash&config=https://a.com/1.ini&config=https://b.com/2.ini"
        ));
        assert!(!super::has_multiple_config_params(
            "target=clash&config=https://a.com/1.ini"
        ));
    }
}

