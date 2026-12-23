use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tokio_stream::wrappers::{BroadcastStream, ReceiverStream};
use tokio_stream::StreamExt;

use crate::alert::{ALERT_SETTINGS_KEY, AlertEvent, AlertSettings};
use crate::app::AppState;
use crate::auth::{
    REMEMBER_TTL_MS, REMEMBER_TTL_SECS, SESSION_COOKIE, base32_encode, generate_totp_secret_hex,
    sha256_hex, totp_otpauth_uri, verify_totp_code,
};
use crate::db::{ConfigImportBackend, ConfigImportPlan, LogQueryFilter, SnapshotBodyRecord, now_ms};
use crate::geo::normalize_geo_settings;
use crate::guard::validate_blacklist_pattern;
use crate::ip::{parse_trusted_proxies, resolve_client_ip};
use crate::models::{
    AuthState, BackendAction, BackendUpsert, BlacklistInput, BlacklistPatch,
    RequestLogRecord, RoutingSettings, RuntimeSettings, ShortLinkCreateInput, ShortLinkPatch,
    SnapshotDiffSummary, StorageCleanupResult, StorageOverview, SubscriptionSnapshotDiff,
    normalize_remote_config_tag_palette, normalize_remote_configs,
};
use crate::proxy::execute_backend_action;
use crate::short_links::{
    CreateShortLinkError, SHORT_LINK_MAX_TTL_DAYS, create_short_link_record,
    normalize_public_base_url, normalize_ttl_days, sanitize_short_link_note, short_link_expiry,
};
use crate::upstream::{Backend, encrypt_token, execute_backend_action_for, probe_backend};

fn err_response(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

fn normalize_trusted_proxies(raw: &str, trust_proxy: bool) -> Result<String, String> {
    let list = parse_trusted_proxies(raw)?;
    if trust_proxy && list.is_empty() {
        return Err("启用信任反向代理时，至少填写一个可信代理 IP 或网段".into());
    }
    Ok(list.join(","))
}

fn sanitize_version_provider(raw: &str) -> String {
    let single_line: String = raw
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();
    single_line.trim().chars().take(64).collect::<String>().trim().to_string()
}

pub(crate) const DEFAULT_BRAND_NAME: &str = "Subgate";
const MAX_BRAND_NAME_CHARS: usize = 32;
const MAX_BRAND_ICON_LEN: usize = 300_000;

pub(crate) fn sanitize_brand_name(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return DEFAULT_BRAND_NAME.into();
    }
    trimmed.chars().take(MAX_BRAND_NAME_CHARS).collect::<String>().trim().to_string()
}

pub(crate) fn sanitize_brand_icon(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > MAX_BRAND_ICON_LEN {
        return Err("图标文件过大（最多约 220 KB），请压缩后再上传".into());
    }
    const PREFIXES: [&str; 9] = [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/jpg;base64,",
        "data:image/webp;base64,",
        "data:image/svg+xml;base64,",
        "data:image/x-icon;base64,",
        "data:image/vnd.microsoft.icon;base64,",
        "data:image/gif;base64,",
        "data:image/avif;base64,",
    ];
    if !PREFIXES.iter().any(|prefix| trimmed.starts_with(prefix)) {
        return Err("图标格式不支持，仅支持 PNG、JPG、WebP、SVG、ICO、GIF、AVIF".into());
    }
    let Some((_, payload)) = trimmed.split_once(',') else {
        return Err("图标文件内容无效".into());
    };
    if payload.is_empty()
        || !payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        return Err("图标文件内容无效".into());
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::{csv_cell, metrics_label, sanitize_brand_icon, sanitize_brand_name};

    #[test]
    fn csv_cells_guard_formulas_and_quotes() {
        assert_eq!(csv_cell("=1+1"), "'=1+1");
        assert_eq!(csv_cell("+SUM(1,2)"), "\"'+SUM(1,2)\"");
        assert_eq!(csv_cell("\n=1"), "\"'\n=1\"");
        assert_eq!(csv_cell("plain"), "plain");
    }

    #[test]
    fn prometheus_labels_escape_special_characters() {
        assert_eq!(
            metrics_label("a\\b\n\"c\r"),
            "a\\\\b\\n\\\"c\\r"
        );
    }

    #[test]
    fn brand_name_and_icon_are_sanitized() {
        assert_eq!(sanitize_brand_name(""), "Subgate");
        assert_eq!(sanitize_brand_name("  My\nPanel  "), "MyPanel");
        assert_eq!(sanitize_brand_name(&"a".repeat(40)).chars().count(), 32);
        assert_eq!(sanitize_brand_icon("").unwrap(), "");
        assert_eq!(
            sanitize_brand_icon("data:image/png;base64,AAAA").unwrap(),
            "data:image/png;base64,AAAA"
        );
        assert_eq!(
            sanitize_brand_icon("data:image/x-icon;base64,AAAA").unwrap(),
            "data:image/x-icon;base64,AAAA"
        );
        assert_eq!(
            sanitize_brand_icon("data:image/vnd.microsoft.icon;base64,AAAA").unwrap(),
            "data:image/vnd.microsoft.icon;base64,AAAA"
        );
        assert_eq!(
            sanitize_brand_icon("data:image/gif;base64,AAAA").unwrap(),
            "data:image/gif;base64,AAAA"
        );
        assert_eq!(
            sanitize_brand_icon("data:image/avif;base64,AAAA").unwrap(),
            "data:image/avif;base64,AAAA"
        );
        assert!(sanitize_brand_icon("http://example.com/a.png").is_err());
        assert!(sanitize_brand_icon("data:image/png;base64,<script>").is_err());
        assert!(
            sanitize_brand_icon(&format!("data:image/png;base64,{}", "A".repeat(300_001))).is_err()
        );
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let Some((key, val)) = part.trim().split_once('=') else {
                continue;
            };
            if key.trim() == name {
                let val = val.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, SESSION_COOKIE)
}

/// Mark the session cookie Secure when the admin console is reached through a
/// trusted HTTPS reverse proxy (X-Forwarded-Proto: https).
fn secure_cookie_suffix(headers: &HeaderMap, state: &AppState) -> &'static str {
    let https = state.get_settings().trust_proxy
        && headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(',').next().unwrap_or(v).trim().eq_ignore_ascii_case("https"))
            .unwrap_or(false);
    if https { "; Secure" } else { "" }
}

#[derive(Debug, Clone)]
struct CookieSession {
    token: String,
    expires_at: i64,
    remember: bool,
}

fn session_cookie(token: &str, max_age: u64, headers: &HeaderMap, state: &AppState) -> String {
    let secure = secure_cookie_suffix(headers, state);
    format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")
}

fn attach_session_cookie(
    res: &mut Response,
    token: &str,
    max_age: u64,
    headers: &HeaderMap,
    state: &AppState,
) {
    if let Ok(value) = HeaderValue::from_str(&session_cookie(token, max_age, headers, state)) {
        res.headers_mut().insert(header::SET_COOKIE, value);
    }
}

/// Resolve a cookie session from memory, falling back to the SQLite remember-token
/// store after a restart. Remember sessions are restored into memory for SSE checks.
fn cookie_session(headers: &HeaderMap, state: &AppState) -> Option<CookieSession> {
    let token = cookie_token(headers)?;
    if let Some((expires_at, remember)) = state.sessions.session_info(&token) {
        return Some(CookieSession {
            token,
            expires_at,
            remember,
        });
    }
    let hash = sha256_hex(&token);
    let expires_at = state.db.validate_remember_token(&hash)?;
    state.sessions.restore_remember_session(&token, expires_at);
    Some(CookieSession {
        token,
        expires_at,
        remember: true,
    })
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?
        .trim();
    if token.is_empty() { None } else { Some(token) }
}

/// Returns `Some(Some(expires_at))` for a cookie session,
/// `Some(None)` for Bearer password auth, or `None` when unauthenticated.
fn authenticated_expiry(headers: &HeaderMap, state: &AppState) -> Option<Option<i64>> {
    if let Some(session) = cookie_session(headers, state) {
        return Some(Some(session.expires_at));
    }
    if let Some(token) = bearer_token(headers)
        && state.verify_admin_password(token)
    {
        return Some(None);
    }
    None
}

pub(crate) fn require_auth(headers: &HeaderMap, state: &AppState) -> Option<Response> {
    if authenticated_expiry(headers, state).is_some() {
        None
    } else {
        Some(err_response(StatusCode::UNAUTHORIZED, "未登录或会话已过期"))
    }
}

/// Route-level middleware for protected admin routes. Running auth before
/// handler extractors guarantees unauthenticated calls always receive 401
/// instead of body-validation errors such as 422.
fn admin_request_ip(headers: &HeaderMap, peer: Option<SocketAddr>, state: &AppState) -> String {
    let settings = state.get_settings();
    let trusted_proxies = parse_trusted_proxies(&settings.trusted_proxies).unwrap_or_default();
    resolve_client_ip(
        headers,
        peer.map(|addr| addr.ip()),
        settings.trust_proxy,
        &trusted_proxies,
    )
}

fn retry_after_response(retry_after: u64, message: &str) -> Response {
    let mut res = err_response(StatusCode::TOO_MANY_REQUESTS, message);
    if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
        res.headers_mut().insert(header::RETRY_AFTER, value);
    }
    res
}

fn verify_bearer_with_limit(
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    state: &AppState,
) -> Result<bool, Response> {
    let Some(token) = bearer_token(headers).map(str::to_owned) else {
        return Ok(false);
    };
    let ip = admin_request_ip(headers, peer, state);
    if let Some(retry_after) = state.sessions.login_retry_after_secs(&ip) {
        return Err(retry_after_response(
            retry_after,
            &format!("认证失败次数过多，请 {retry_after} 秒后再试"),
        ));
    }
    if state.verify_admin_password(&token) {
        state.sessions.clear_login_failures(&ip);
        return Ok(true);
    }
    state.sessions.record_login_failure(&ip);
    Ok(false)
}

pub async fn require_admin_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if cookie_session(req.headers(), &state).is_some() {
        return next.run(req).await;
    }
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0);
    match verify_bearer_with_limit(req.headers(), peer, &state) {
        Ok(true) => next.run(req).await,
        Ok(false) => err_response(StatusCode::UNAUTHORIZED, "未登录或会话已过期"),
        Err(res) => res,
    }
}

pub(crate) fn audit(
    state: &AppState,
    headers: Option<&HeaderMap>,
    ip: &str,
    action: &str,
    target: &str,
    detail: &str,
) {
    let ip_value = if !ip.is_empty() {
        ip.to_string()
    } else {
        headers
            .and_then(|h| h.get("x-forwarded-for"))
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(',').next().unwrap_or(s).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "admin".into())
    };
    let _ = state
        .db
        .insert_audit("admin", &ip_value, action, target, detail);
}

pub async fn me(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let session = cookie_session(&headers, &state);
    let mut auth = match &session {
        Some(session) => Some(Some(session.expires_at)),
        None => match verify_bearer_with_limit(&headers, Some(addr), &state) {
            Ok(true) => Some(None),
            Ok(false) => None,
            Err(res) => return res,
        },
    };
    let mut refreshed_cookie: Option<String> = None;

    // Sliding renewal: every visit within the 30-day window extends both the
    // persisted expiry and the browser cookie by another 30 days.
    if let Some(session) = session
        && session.remember
    {
        let new_expires_at = now_ms() + REMEMBER_TTL_MS;
        let renewed = state
            .db
            .renew_remember_token(&sha256_hex(&session.token), new_expires_at)
            .unwrap_or(false);
        if renewed {
            state.sessions.renew_session(&session.token, new_expires_at);
            auth = Some(Some(new_expires_at));
            refreshed_cookie = Some(session_cookie(
                &session.token,
                REMEMBER_TTL_SECS,
                &headers,
                &state,
            ));
        } else {
            state.sessions.remove_session(&session.token);
            auth = None;
            refreshed_cookie = Some(session_cookie("", 0, &headers, &state));
        }
    }

    let settings = state.get_settings();
    let mut res = Json(AuthState {
        authenticated: auth.is_some(),
        auth_required: true,
        using_default_password: auth.is_some() && state.using_default_admin_password(),
        expires_at: auth.flatten(),
        version: env!("SUBGATE_VERSION").to_string(),
        brand_name: settings.brand_name,
        brand_icon: settings.brand_icon,
    })
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(cookie) = refreshed_cookie
        && let Ok(value) = HeaderValue::from_str(&cookie)
    {
        res.headers_mut().insert(header::SET_COOKIE, value);
    }
    res
}

#[derive(Deserialize)]
pub struct LoginBody {
    password: String,
    #[serde(default)]
    remember: bool,
    #[serde(default)]
    totp: Option<String>,
}

fn totp_required_response(msg: &str) -> Response {
    let mut res = (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": msg, "totpRequired": true })),
    )
        .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Response {
    let settings = state.get_settings();
    let trusted_proxies = parse_trusted_proxies(&settings.trusted_proxies).unwrap_or_default();
    let ip = resolve_client_ip(
        &headers,
        Some(addr.ip()),
        settings.trust_proxy,
        &trusted_proxies,
    );
    if let Some(retry_after) = state.sessions.login_retry_after_secs(&ip) {
        audit(&state, Some(&headers), &ip, "login.blocked", "", "too many failures");
        let mut res = err_response(
            StatusCode::TOO_MANY_REQUESTS,
            &format!("登录失败次数过多，请 {retry_after} 秒后再试"),
        );
        if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
            res.headers_mut().insert(header::RETRY_AFTER, value);
        }
        return res;
    }
    let candidate = body.password.as_str();
    let trimmed_candidate = candidate.trim();
    let matched_password = if state.verify_admin_password(candidate) {
        candidate
    } else if state.verify_admin_password(trimmed_candidate) {
        trimmed_candidate
    } else {
        state.sessions.record_login_failure(&ip);
        audit(&state, Some(&headers), &ip, "login.failure", "", "");
        return err_response(StatusCode::UNAUTHORIZED, "密码错误");
    };
    if state.totp_enabled() {
        let code = body.totp.as_deref().map(str::trim).unwrap_or("");
        if code.is_empty() {
            return totp_required_response("请输入两步验证码");
        }
        if !state.verify_totp_now(code) {
            state.sessions.record_login_failure(&ip);
            audit(&state, Some(&headers), &ip, "login.failure", "totp", "");
            return totp_required_response("两步验证码不正确");
        }
    }
    if state.admin_password_needs_rehash() {
        let _ = state.update_admin_password(matched_password);
    }
    state.sessions.clear_login_failures(&ip);
    let remember = body.remember;
    let (token, expires_at, max_age) = if remember {
        let (token, expires_at) = state.sessions.create_remember_session();
        if let Err(error) = state
            .db
            .save_remember_token(&sha256_hex(&token), expires_at)
        {
            state.sessions.remove_session(&token);
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("保存登录状态失败：{error}"),
            );
        }
        (token, expires_at, REMEMBER_TTL_SECS)
    } else {
        let (token, expires_at) = state
            .sessions
            .create_session(state.config.session_ttl_hours);
        (
            token,
            expires_at,
            state.config.session_ttl_hours.saturating_mul(3600),
        )
    };
    let mut res = Json(AuthState {
        authenticated: true,
        auth_required: true,
        using_default_password: state.using_default_admin_password(),
        expires_at: Some(expires_at),
        version: env!("SUBGATE_VERSION").to_string(),
        brand_name: settings.brand_name.clone(),
        brand_icon: settings.brand_icon.clone(),
    })
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_session_cookie(&mut res, &token, max_age, &headers, &state);
    audit(&state, Some(&headers), &ip, "login.success", "", "");
    res
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie_token(&headers) {
        state.sessions.remove_session(&token);
        let _ = state.db.delete_remember_token(&sha256_hex(&token));
    }
    let mut res = Json(json!({ "ok": true })).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_session_cookie(&mut res, "", 0, &headers, &state);
    res
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePasswordBody {
    current_password: String,
    new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let was_remember = cookie_session(&headers, &state)
        .map(|session| session.remember)
        .unwrap_or(false);
    let current_raw = body.current_password.as_str();
    let current_password = current_raw.trim().to_string();
    let new_password = body.new_password.trim().to_string();
    let length = new_password.chars().count();
    if length < 8 {
        return err_response(StatusCode::BAD_REQUEST, "新密码至少需要 8 个字符");
    }
    if length > 128 {
        return err_response(StatusCode::BAD_REQUEST, "新密码不能超过 128 个字符");
    }
    if current_password == new_password {
        return err_response(StatusCode::BAD_REQUEST, "新密码不能与当前密码相同");
    }
    if !state.verify_admin_password(current_raw)
        && (current_raw == current_password
            || !state.verify_admin_password(&current_password))
    {
        audit(
            &state,
            Some(&headers),
            "",
            "password.change.failure",
            "admin",
            "current password mismatch",
        );
        return err_response(StatusCode::UNAUTHORIZED, "当前密码不正确");
    }
    if let Err(error) = state.update_admin_password(&new_password) {
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("保存新密码失败：{error}"),
        );
    }
    state.sessions.invalidate_all();
    state.sessions.clear_all_login_failures();
    let _ = state.db.delete_all_remember_tokens();
    let (token, expires_at, max_age) = if was_remember {
        let (token, expires_at) = state.sessions.create_remember_session();
        match state.db.save_remember_token(&sha256_hex(&token), expires_at) {
            Ok(()) => (token, expires_at, REMEMBER_TTL_SECS),
            Err(_) => {
                state.sessions.remove_session(&token);
                let (token, expires_at) = state
                    .sessions
                    .create_session(state.config.session_ttl_hours);
                (
                    token,
                    expires_at,
                    state.config.session_ttl_hours.saturating_mul(3600),
                )
            }
        }
    } else {
        let (token, expires_at) = state
            .sessions
            .create_session(state.config.session_ttl_hours);
        (
            token,
            expires_at,
            state.config.session_ttl_hours.saturating_mul(3600),
        )
    };
    let mut res = Json(json!({ "ok": true, "expiresAt": expires_at })).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_session_cookie(&mut res, &token, max_age, &headers, &state);
    audit(
        &state,
        Some(&headers),
        "",
        "password.change",
        "admin",
        "admin password updated",
    );
    res
}

#[derive(Deserialize)]
pub struct StatsQuery {
    pub hours: Option<i64>,
}

pub async fn totp_status_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(json!({ "enabled": state.totp_enabled() })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotpCodeBody {
    #[serde(default)]
    pub code: String,
}

pub async fn totp_setup_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if state.totp_enabled() {
        return err_response(StatusCode::BAD_REQUEST, "两步验证已启用");
    }
    let secret_hex = generate_totp_secret_hex();
    let secret_bytes = hex::decode(&secret_hex).unwrap_or_default();
    let secret_base32 = base32_encode(&secret_bytes);
    state.set_pending_totp_secret(Some(secret_hex));
    Json(json!({
        "secret": secret_base32,
        "otpauthUri": totp_otpauth_uri(&secret_base32),
    }))
    .into_response()
}

pub async fn totp_enable_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TotpCodeBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if state.totp_enabled() {
        return err_response(StatusCode::BAD_REQUEST, "两步验证已启用");
    }
    let Some(secret) = state.pending_totp_secret() else {
        return err_response(StatusCode::BAD_REQUEST, "请先获取两步验证密钥");
    };
    let now_secs = (now_ms() / 1000) as u64;
    if !verify_totp_code(&secret, &body.code, now_secs) {
        return err_response(StatusCode::BAD_REQUEST, "验证码不正确或已过期");
    }
    if let Err(e) = state.save_totp_secret(&secret) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.set_pending_totp_secret(None);
    audit(&state, Some(&headers), "", "security.totp.enable", "admin", "");
    Json(json!({ "ok": true, "enabled": true })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotpDisableBody {
    current_password: String,
    #[serde(default)]
    code: String,
}

pub async fn totp_disable_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TotpDisableBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if !state.verify_admin_password(&body.current_password) {
        return err_response(StatusCode::BAD_REQUEST, "当前密码不正确");
    }
    if !state.totp_enabled() {
        return err_response(StatusCode::BAD_REQUEST, "两步验证未启用");
    }
    if !state.verify_totp_now(&body.code) {
        return err_response(StatusCode::BAD_REQUEST, "两步验证码不正确");
    }
    if let Err(e) = state.clear_totp_secret() {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    audit(&state, Some(&headers), "", "security.totp.disable", "admin", "");
    Json(json!({ "ok": true, "enabled": false })).into_response()
}

pub async fn stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<StatsQuery>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.get_stats(q.hours.unwrap_or(24)) {
        Ok(data) => Json(data).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn events(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let rx = state.log_tx.subscribe();
    let auth_cookie = cookie_token(&headers);
    let auth_bearer = bearer_token(&headers).map(str::to_owned);
    let auth_state = state.clone();
    // Send an initial comment so proxies (e.g. Vite dev proxy) flush SSE headers
    // immediately and the browser fires `open` without waiting for the first log.
    let stream = tokio_stream::once(Ok::<Event, Infallible>(
        Event::default().comment("connected"),
    ))
    .chain(BroadcastStream::new(rx).filter_map(move |msg| {
        // Stop forwarding log data once the session is logged out / invalidated.
        let still_authed = match (&auth_cookie, &auth_bearer) {
            (Some(token), _) => auth_state.sessions.validate_session(token).is_some(),
            (None, Some(token)) => auth_state.verify_admin_password(token),
            _ => false,
        };
        if !still_authed {
            return None;
        }
        match msg {
            Ok(log) => {
                let data = serde_json::to_string(&log).ok()?;
                Some(Ok::<Event, Infallible>(Event::default().event("log").data(data)))
            }
            Err(_) => None,
        }
    }));
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
        .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogsQueryParams {
    pub ip: Option<String>,
    pub sub_id: Option<String>,
    pub url: Option<String>,
    pub domain: Option<String>,
    pub target: Option<String>,
    pub action: Option<String>,
    pub backend_id: Option<i64>,
    pub status: Option<i64>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub q: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
    pub format: Option<String>,
    pub older_than_days: Option<i64>,
}

impl LogsQueryParams {
    fn into_filter(self, default_page_size: i64) -> LogQueryFilter {
        LogQueryFilter {
            ip: self.ip,
            sub_id: self.sub_id,
            url: self.url,
            domain: self.domain,
            target: self.target,
            action: self.action,
            backend_id: self.backend_id,
            status: self.status,
            from: self.from,
            to: self.to,
            q: self.q,
            page: self.page.unwrap_or(1),
            page_size: self.page_size.unwrap_or(default_page_size),
        }
    }
}

fn clone_filter(f: &LogQueryFilter, page: i64, page_size: i64) -> LogQueryFilter {
    LogQueryFilter {
        ip: f.ip.clone(),
        sub_id: f.sub_id.clone(),
        url: f.url.clone(),
        domain: f.domain.clone(),
        target: f.target.clone(),
        action: f.action.clone(),
        backend_id: f.backend_id,
        status: f.status,
        from: f.from,
        to: f.to,
        q: f.q.clone(),
        page,
        page_size,
    }
}

pub async fn list_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LogsQueryParams>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.query_logs(&q.into_filter(50)) {
        Ok(res) => Json(res).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn ip_geo_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let ips: Vec<String> = q
        .get("ips")
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if ips.is_empty() {
        return Json(json!({ "items": [] })).into_response();
    }
    if ips.len() > 100 {
        return err_response(StatusCode::BAD_REQUEST, "单次最多查询 100 个 IP 归属地");
    }
    let settings = state.get_settings();
    let items = state
        .geo
        .resolve_many(&ips, &settings.geo_mode, &settings.geo_local_db_path)
        .await;
    Json(json!({ "items": items })).into_response()
}

pub async fn get_log_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.get_log_by_id(id) {
        Ok(Some(log)) => Json(log).into_response(),
        Ok(None) => err_response(StatusCode::NOT_FOUND, "日志不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn delete_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LogsQueryParams>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let audit_action = if q.older_than_days.is_some() { "logs.prune" } else { "logs.clear" };
    let res = match q.older_than_days {
        Some(days) if days >= 0 => state.db.prune_logs_older_than_days(days),
        Some(_) => return err_response(StatusCode::BAD_REQUEST, "olderThanDays 参数无效"),
        None => state.db.clear_all_logs(),
    };
    match res {
        Ok(deleted) => {
            if deleted > 0 {
                let db = state.db.clone();
                let _ = tokio::task::spawn_blocking(move || db.vacuum()).await;
                audit(
                    &state,
                    Some(&headers),
                    "",
                    audit_action,
                    "request logs",
                    &format!("deleted={deleted}"),
                );
            }
            Json(json!({ "deleted": deleted })).into_response()
        }
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn csv_cell(val: &str) -> String {
    // Prevent spreadsheet formula injection from logged client-controlled fields.
    let guarded = if val.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) {
        format!("'{val}")
    } else {
        val.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

const LOG_CSV_HEADER: &str = "id,time,client_ip,action,status_code,target,sub_ids,sub_domains,sub_urls,latency_ms,response_bytes,matched_rule_type,matched_rule_value,user_agent,response_kind,node_count,error_message,request_url,short_code,resolved_url\n";

fn append_log_csv(out: &mut String, item: &RequestLogRecord) {
    let iso = chrono::DateTime::from_timestamp_millis(item.ts)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default();
    let fields = [
        item.id.to_string(),
        iso,
        item.client_ip.clone(),
        item.action.as_str().to_string(),
        item.status_code.to_string(),
        item.target.clone(),
        item.sub_ids.join(" | "),
        item.sub_domains.join(" | "),
        item.sub_urls.join(" | "),
        item.latency_ms.to_string(),
        item.response_bytes.to_string(),
        item.matched_rule_type
            .map(|t| t.as_str().to_string())
            .unwrap_or_default(),
        item.matched_rule_value.clone().unwrap_or_default(),
        item.user_agent.clone(),
        item.response_kind.clone().unwrap_or_default(),
        item.node_count.map(|v| v.to_string()).unwrap_or_default(),
        item.error_message.clone().unwrap_or_default(),
        item.request_url.clone(),
        item.short_code.clone().unwrap_or_default(),
        item.resolved_url.clone().unwrap_or_default(),
    ];
    let line: Vec<String> = fields.iter().map(|s| csv_cell(s)).collect();
    out.push_str(&line.join(","));
    out.push('\n');
}

pub async fn log_storage(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let settings = state.get_settings();
    match state.db.get_log_storage(
        settings.log_retention_days,
        settings.log_max_rows,
        state.config.cleanup_interval_sec,
    ) {
        Ok(stats) => Json(stats).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn build_storage_overview(state: &AppState) -> rusqlite::Result<StorageOverview> {
    let settings = state.get_settings();
    let log_storage = state.db.get_log_storage(
        settings.log_retention_days,
        settings.log_max_rows,
        state.config.cleanup_interval_sec,
    )?;
    let usage = state.db.get_database_usage();
    let routing = state.pool.routing();
    let cache = state
        .cache
        .stats(routing.cache_enabled, routing.cache_max_entries);
    Ok(StorageOverview {
        tables: state.db.get_table_stats(),
        logical_bytes: usage.logical_bytes,
        db_file_bytes: usage.db_file_bytes,
        wal_bytes: usage.wal_bytes,
        shm_bytes: usage.shm_bytes,
        disk_bytes: usage.disk_bytes,
        free_bytes: usage.free_bytes,
        in_memory: usage.in_memory,
        log_storage,
        cache_enabled: cache.enabled,
        cache_entries: cache.entries as i64,
        cache_max_entries: cache.max_entries as i64,
    })
}

pub async fn storage_overview(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match build_storage_overview(&state) {
        Ok(storage) => Json(storage).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct StorageCleanupRequest {
    #[serde(default)]
    pub targets: Vec<String>,
}

pub async fn cleanup_storage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<StorageCleanupRequest>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if body.targets.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "请至少选择一项要清理的数据");
    }
    let (mut want_logs, mut want_audit, mut want_geo, mut want_snapshots, mut want_cache) =
        (false, false, false, false, false);
    for target in &body.targets {
        match target.as_str() {
            "requestLogs" => want_logs = true,
            "auditLogs" => want_audit = true,
            "ipGeoCache" => want_geo = true,
            "subscriptionSnapshots" => want_snapshots = true,
            "responseCache" => want_cache = true,
            _ => return err_response(StatusCode::BAD_REQUEST, "不支持清理的数据类型"),
        }
    }

    let before = state.db.get_database_usage();
    let mut cleared_request_logs = 0i64;
    let mut cleared_audit_logs = 0i64;
    let mut cleared_ip_geo = 0i64;
    let mut cleared_snapshots = 0i64;
    let mut purged_cache_entries = 0i64;

    if want_logs {
        match state.db.clear_all_logs() {
            Ok(n) => cleared_request_logs = n as i64,
            Err(e) => {
                return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
            }
        }
    }
    if want_geo {
        match state.geo.clear_cache() {
            Ok(n) => cleared_ip_geo = n as i64,
            Err(e) => {
                return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
            }
        }
    }
    if want_audit {
        match state.db.clear_audit_logs() {
            Ok(n) => cleared_audit_logs = n as i64,
            Err(e) => {
                return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
            }
        }
    }
    if want_snapshots {
        match state.db.clear_all_snapshots() {
            Ok(n) => cleared_snapshots = n as i64,
            Err(e) => {
                return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
            }
        }
    }
    if want_cache {
        purged_cache_entries = state.cache.purge() as i64;
    }

    audit(
        &state,
        Some(&headers),
        "",
        "storage.cleanup",
        "storage",
        &format!(
            "targets={} clearedLogs={} clearedAudit={} clearedIpGeo={} clearedSnapshots={} purgedCache={}",
            body.targets.join(","),
            cleared_request_logs,
            cleared_audit_logs,
            cleared_ip_geo,
            cleared_snapshots,
            purged_cache_entries
        ),
    );

    let db_touched = want_logs || want_audit || want_geo || want_snapshots;
    let vacuumed = if db_touched {
        let db = state.db.clone();
        tokio::task::spawn_blocking(move || db.vacuum().is_ok())
            .await
            .unwrap_or(false)
    } else {
        false
    };
    let after = state.db.get_database_usage();
    let storage = match build_storage_overview(&state) {
        Ok(storage) => storage,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    Json(StorageCleanupResult {
        cleared_request_logs,
        cleared_audit_logs,
        cleared_ip_geo,
        cleared_snapshots,
        purged_cache_entries,
        reclaimed_bytes: before.disk_bytes.saturating_sub(after.disk_bytes),
        vacuumed,
        storage,
    })
    .into_response()
}

pub async fn export_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LogsQueryParams>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let format = q
        .format
        .clone()
        .unwrap_or_else(|| "json".into())
        .to_lowercase();
    let is_csv = format == "csv";
    let mut base_filter = q.into_filter(200);
    if base_filter.to.is_none() {
        base_filter.to = Some(now_ms());
    }
    let db = state.db.clone();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::convert::Infallible>>(8);
    tokio::task::spawn_blocking(move || {
        let send = |data: String| tx.blocking_send(Ok(Bytes::from(data))).is_ok();
        if is_csv {
            if !send(String::from(LOG_CSV_HEADER)) {
                return;
            }
        } else if !send(String::from("[\n")) {
            return;
        }
        let mut page = 1_i64;
        let mut sent = 0_i64;
        let mut emitted = 0_i64;
        let mut total = 0_i64;
        loop {
            let res = match db.query_logs(&clone_filter(&base_filter, page, 200)) {
                Ok(res) => res,
                Err(_) => break,
            };
            if page == 1 {
                total = res.total;
            }
            let fetched = res.items.len();
            if fetched == 0 {
                break;
            }
            let mut chunk = String::new();
            for item in &res.items {
                if is_csv {
                    append_log_csv(&mut chunk, item);
                } else {
                    if emitted > 0 {
                        chunk.push(',');
                    }
                    if let Ok(encoded) = serde_json::to_string(item) {
                        chunk.push_str(&encoded);
                    }
                    chunk.push('\n');
                    emitted += 1;
                }
            }
            if !chunk.is_empty() && !send(chunk) {
                return;
            }
            sent += fetched as i64;
            if fetched < 200 || sent >= total {
                break;
            }
            page += 1;
        }
        if !is_csv {
            let _ = send(String::from("\n]\n"));
        }
    });
    let stream = ReceiverStream::new(rx);
    let (content_type, disposition) = if is_csv {
        ("text/csv; charset=utf-8", "attachment; filename=\"subgate-logs.csv\"")
    } else {
        (
            "application/json; charset=utf-8",
            "attachment; filename=\"subgate-logs.json\"",
        )
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .unwrap()
}

#[derive(Deserialize)]
pub struct BlacklistQuery {
    #[serde(rename = "type")]
    pub rule_type: Option<String>,
}

pub async fn list_blacklist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BlacklistQuery>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.list_blacklist(q.rule_type.as_deref(), true) {
        Ok(items) => Json(items).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn add_blacklist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<BlacklistInput>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if let Some(msg) = validate_blacklist_pattern(input.rule_type, &input.pattern) {
        return err_response(StatusCode::BAD_REQUEST, msg);
    }
    match state.db.upsert_blacklist(&input, "manual") {
        Ok(entry) => {
            state.guard.reload();
            (StatusCode::CREATED, Json(entry)).into_response()
        }
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn update_blacklist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(patch): Json<BlacklistPatch>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let current = match state.db.get_blacklist_by_id(id) {
        Ok(Some(c)) => c,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "规则不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if let Some(pat) = patch.pattern.as_deref()
        && let Some(msg) = validate_blacklist_pattern(current.rule_type, pat)
    {
        return err_response(StatusCode::BAD_REQUEST, msg);
    }
    match state.db.update_blacklist(id, &patch) {
        Ok(Some(updated)) => {
            state.guard.reload();
            Json(updated).into_response()
        }
        Ok(None) => err_response(StatusCode::NOT_FOUND, "规则不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn delete_blacklist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.delete_blacklist(id) {
        Ok(true) => {
            state.guard.reload();
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_response(StatusCode::NOT_FOUND, "规则不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortLinksQueryParams {
    pub query: Option<String>,
    pub status: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub async fn list_short_links_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ShortLinksQueryParams>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    match state.db.list_short_links(
        q.query.as_deref().unwrap_or(""),
        q.status.as_deref().unwrap_or(""),
        page,
        page_size,
        now_ms(),
    ) {
        Ok(res) => Json(res).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn create_short_link_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ShortLinkCreateInput>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let settings = state.get_settings();
    let now = now_ms();
    match create_short_link_record(
        &state.db,
        &input.target_path,
        input.code.as_deref(),
        input.note.as_deref(),
        input.ttl_days,
        settings.short_link_default_ttl_days,
        now,
    ) {
        Ok(link) => {
            audit(
                &state,
                Some(&headers),
                "",
                "short_links.create",
                &link.code,
                &format!("ttlDays={} noteChars={}", link.ttl_days, link.note.chars().count()),
            );
            (StatusCode::CREATED, Json(link)).into_response()
        }
        Err(CreateShortLinkError::Invalid(msg)) => err_response(StatusCode::BAD_REQUEST, &msg),
        Err(CreateShortLinkError::Conflict(msg)) => err_response(StatusCode::CONFLICT, &msg),
        Err(CreateShortLinkError::Database(msg)) => {
            err_response(StatusCode::INTERNAL_SERVER_ERROR, &msg)
        }
    }
}

pub async fn update_short_link_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(patch): Json<ShortLinkPatch>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if patch.note.is_none() && patch.enabled.is_none() && patch.ttl_days.is_none() {
        return err_response(StatusCode::BAD_REQUEST, "没有需要更新的字段");
    }
    let current = match state.db.get_short_link_by_id(id) {
        Ok(Some(link)) => link,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "短链不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let note = patch
        .note
        .as_deref()
        .map(|value| sanitize_short_link_note(Some(value)))
        .unwrap_or(current.note);
    let enabled = patch.enabled.unwrap_or(current.enabled);
    let now = now_ms();
    let (ttl_days, expires_at) = match patch.ttl_days {
        Some(days) => match normalize_ttl_days(Some(days), current.ttl_days) {
            Ok(days) => (days, short_link_expiry(now, days)),
            Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
        },
        None => (current.ttl_days, current.expires_at),
    };
    match state
        .db
        .update_short_link(id, &note, enabled, ttl_days, expires_at, now)
    {
        Ok(Some(updated)) => {
            audit(
                &state,
                Some(&headers),
                "",
                "short_links.update",
                &updated.code,
                &format!(
                    "enabled={} ttlDays={} noteChars={}",
                    updated.enabled,
                    updated.ttl_days,
                    updated.note.chars().count()
                ),
            );
            Json(updated).into_response()
        }
        Ok(None) => err_response(StatusCode::NOT_FOUND, "短链不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn delete_short_link_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.delete_short_link(id) {
        Ok(true) => {
            audit(
                &state,
                Some(&headers),
                "",
                "short_links.delete",
                &format!("id={id}"),
                "deleted",
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_response(StatusCode::NOT_FOUND, "短链不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn get_settings(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(state.get_settings()).into_response()
}

pub async fn save_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut body): Json<RuntimeSettings>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    body.rate_limit_max = body.rate_limit_max.clamp(1, 100_000);
    body.rate_limit_window_sec = body.rate_limit_window_sec.clamp(1, 3600);
    body.auto_ban_threshold = body.auto_ban_threshold.clamp(5, 100_000);
    body.auto_ban_duration_min = body.auto_ban_duration_min.clamp(1, 60 * 24 * 365);
    body.log_retention_days = body.log_retention_days.clamp(1, 3650);
    body.log_max_rows = body.log_max_rows.clamp(1_000, 10_000_000);
    body.snapshot_retention_days = body.snapshot_retention_days.clamp(1, 3650);
    body.snapshot_max_count = body.snapshot_max_count.clamp(1, 100_000);
    body.snapshot_max_total_mb = body.snapshot_max_total_mb.clamp(1, 10_240);
    body.sub_id_rate_limit_max = body.sub_id_rate_limit_max.clamp(1, 100_000);
    body.sub_id_rate_limit_window_sec = body.sub_id_rate_limit_window_sec.clamp(1, 3600);
    body.short_link_default_ttl_days = body
        .short_link_default_ttl_days
        .clamp(1, SHORT_LINK_MAX_TTL_DAYS);
    body.short_link_create_per_minute = body.short_link_create_per_minute.clamp(1, 1_000);
    match normalize_public_base_url(&body.short_link_public_base_url) {
        Ok(url) => body.short_link_public_base_url = url,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    body.version_provider = sanitize_version_provider(&body.version_provider);
    body.brand_name = sanitize_brand_name(&body.brand_name);
    body.brand_icon = match sanitize_brand_icon(&body.brand_icon) {
        Ok(icon) => icon,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    match normalize_trusted_proxies(&body.trusted_proxies, body.trust_proxy) {
        Ok(normalized) => body.trusted_proxies = normalized,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    match normalize_geo_settings(&body.geo_mode, &body.geo_local_db_path) {
        Ok((mode, path)) => {
            body.geo_mode = mode;
            body.geo_local_db_path = path;
        }
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    body.remote_configs = match normalize_remote_configs(std::mem::take(&mut body.remote_configs)) {
        Ok(items) => items,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.remote_config_tag_palette = match normalize_remote_config_tag_palette(std::mem::take(
        &mut body.remote_config_tag_palette,
    )) {
        Ok(colors) => colors,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };

    if let Err(e) = state.db.save_settings(&body) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.set_settings(body.clone());
    audit(
        &state,
        Some(&headers),
        "",
        "settings.update",
        "guard settings",
        &format!(
            "rateLimit={} autoBan={} subIdRateLimit={} trustProxy={} shortLinks={} shortLinkTtlDays={} remoteConfigs={}",
            body.rate_limit_enabled,
            body.auto_ban_enabled,
            body.sub_id_rate_limit_enabled,
            body.trust_proxy,
            body.short_link_enabled,
            body.short_link_default_ttl_days,
            body.remote_configs.len()
        ),
    );
    Json(body).into_response()
}

pub async fn backend_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(state.pool.legacy_status()).into_response()
}

#[derive(Deserialize)]
pub struct BackendActionBody {
    pub action: BackendAction,
}

pub async fn backend_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BackendActionBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let backends: Vec<Backend> = state
        .pool
        .backends()
        .into_iter()
        .filter(|b| b.enabled)
        .collect();
    if backends.is_empty() {
        return err_response(StatusCode::BAD_GATEWAY, "没有可用的后端");
    }
    let mut ok_all = true;
    let mut last_status = 200u16;
    let mut bodies = Vec::new();
    for backend in &backends {
        let (ok, status, resp_body) =
            execute_backend_action(&state.http, backend, body.action).await;
        ok_all &= ok;
        last_status = status;
        bodies.push(resp_body);
    }
    if matches!(body.action, BackendAction::Flushcache) {
        state.cache.purge();
    }
    audit(
        &state,
        Some(&headers),
        "",
        "backend.action",
        "all",
        &format!("action={:?} ok={ok_all}", body.action),
    );
    let code = if ok_all {
        StatusCode::OK
    } else {
        StatusCode::BAD_GATEWAY
    };
    (
        code,
        Json(json!({ "ok": ok_all, "status": last_status, "body": bodies.join("\n") })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Multi-backend pool admin API
// ---------------------------------------------------------------------------

fn validate_backend_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("后端地址不能为空".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "后端地址格式无效".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("后端地址仅支持 http / https".into());
    }
    if parsed.host_str().is_none() {
        return Err("后端地址缺少主机名".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("后端地址不能包含账号密码".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("后端地址不能包含查询参数或片段".into());
    }
    Ok(trimmed.to_string())
}

pub(crate) fn reload_pool_from_db(state: &AppState) -> Result<(), String> {
    let records = state.db.list_backends().map_err(|e| e.to_string())?;
    let backends = records
        .into_iter()
        .map(|r| Backend::from_record(r, state.config.secret_key.as_deref()))
        .collect();
    let routing = state.pool.routing();
    state.pool.reload(backends, routing);
    state.cache.purge();
    Ok(())
}

fn backend_view_by_id(state: &AppState, id: i64) -> Option<crate::models::BackendView> {
    state
        .pool
        .snapshot()
        .items
        .into_iter()
        .find(|b| b.id == id)
}

pub async fn list_backends_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(state.pool.snapshot()).into_response()
}

pub async fn create_backend_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BackendUpsert>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let name = body.name.unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "后端名称不能为空");
    }
    let Some(raw_url) = body.url else {
        return err_response(StatusCode::BAD_REQUEST, "后端地址不能为空");
    };
    let url = match validate_backend_url(&raw_url) {
        Ok(u) => u,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, &e),
    };
    let token_plain = body.token.unwrap_or_default().trim().to_string();
    let encrypted = encrypt_token(&token_plain, state.config.secret_key.as_deref());
    let weight = body.weight.unwrap_or(1).clamp(1, 100);
    let enabled = body.enabled.unwrap_or(true);
    let drain = body.drain.unwrap_or(false);
    let timeout_ms = body
        .timeout_ms
        .and_then(|v| if v == 0 { None } else { Some(v.clamp(100, 120_000)) });
    let tags = body.tags.unwrap_or_default().trim().chars().take(200).collect::<String>();

    let record = match state.db.insert_backend(
        &name,
        &url,
        &encrypted,
        weight,
        enabled,
        drain,
        timeout_ms,
        &tags,
        "manual",
    ) {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("UNIQUE") {
                return err_response(StatusCode::CONFLICT, "该后端地址已存在");
            }
            return err_response(StatusCode::INTERNAL_SERVER_ERROR, &msg);
        }
    };
    if let Err(e) = reload_pool_from_db(&state) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    audit(
        &state,
        Some(&headers),
        "",
        "backend.create",
        &format!("#{} {}", record.id, record.url),
        &format!(
            "name={} weight={} enabled={}",
            record.name, record.weight, record.enabled
        ),
    );
    let view = backend_view_by_id(&state, record.id);
    (StatusCode::CREATED, Json(json!({ "ok": true, "backend": view }))).into_response()
}

pub async fn update_backend_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<BackendUpsert>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let mut record = match state.db.get_backend(id) {
        Ok(Some(r)) => r,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "后端不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if record.source == "managed" && (body.url.is_some() || body.token.is_some()) {
        return err_response(
            StatusCode::BAD_REQUEST,
            "该后端由转换器实例托管，地址和 Token 请在转换器页管理",
        );
    }
    if let Some(name) = body.name {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            return err_response(StatusCode::BAD_REQUEST, "后端名称不能为空");
        }
        record.name = trimmed;
    }
    if let Some(raw_url) = body.url {
        match validate_backend_url(&raw_url) {
            Ok(u) => record.url = u,
            Err(e) => return err_response(StatusCode::BAD_REQUEST, &e),
        }
    }
    if let Some(token) = body.token {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            record.token.clear();
        } else {
            record.token = encrypt_token(trimmed, state.config.secret_key.as_deref());
        }
    }
    if let Some(weight) = body.weight {
        record.weight = weight.clamp(1, 100);
    }
    if let Some(enabled) = body.enabled {
        record.enabled = enabled;
    }
    if let Some(drain) = body.drain {
        record.drain = drain;
    }
    if let Some(timeout_ms) = body.timeout_ms {
        record.timeout_ms = if timeout_ms == 0 {
            None
        } else {
            Some(timeout_ms.clamp(100, 120_000))
        };
    }
    if let Some(tags) = body.tags {
        record.tags = tags.trim().chars().take(200).collect();
    }
    if let Err(e) = state.db.update_backend(&record) {
        let msg = e.to_string();
        if msg.contains("UNIQUE") {
            return err_response(StatusCode::CONFLICT, "该后端地址已存在");
        }
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &msg);
    }
    if let Err(e) = reload_pool_from_db(&state) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    audit(
        &state,
        Some(&headers),
        "",
        "backend.update",
        &format!("#{} {}", id, record.url),
        &format!(
            "name={} weight={} enabled={} drain={}",
            record.name, record.weight, record.enabled, record.drain
        ),
    );
    Json(json!({ "ok": true, "backend": backend_view_by_id(&state, id) })).into_response()
}

pub async fn delete_backend_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let target_record = match state.db.get_backend(id) {
        Ok(Some(record)) => record,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "后端不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if target_record.source == "managed" {
        return err_response(
            StatusCode::BAD_REQUEST,
            "该后端由转换器实例托管，请先到转换器页卸载实例",
        );
    }
    if state.db.backend_count().unwrap_or(0) <= 1 {
        return err_response(StatusCode::BAD_REQUEST, "至少保留一个后端");
    }
    match state.db.delete_backend(id) {
        Ok(true) => {
            if let Err(e) = reload_pool_from_db(&state) {
                return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e);
            }
            let routing = state.pool.routing();
            if routing.canary_backend_id == Some(id) {
                let mut next = routing;
                next.canary_backend_id = None;
                if let Err(e) = state.db.save_routing(&next) {
                    return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
                }
                state.pool.set_routing(next);
            }
            audit(
                &state,
                Some(&headers),
                "",
                "backend.delete",
                &format!("#{id}"),
                "backend removed from pool",
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_response(StatusCode::NOT_FOUND, "后端不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn probe_backend_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let Some(backend) = state.pool.backend_by_id(id) else {
        return err_response(StatusCode::NOT_FOUND, "后端不存在");
    };
    let outcome = probe_backend(&state.http, &backend).await;
    state.pool.record_probe(id, outcome.clone());
    let view = backend_view_by_id(&state, id);
    match outcome {
        Ok((version, latency_ms)) => Json(json!({
            "ok": true,
            "version": version,
            "latencyMs": latency_ms,
            "backend": view,
        }))
        .into_response(),
        Err(error) => Json(json!({
            "ok": false,
            "error": error,
            "backend": view,
        }))
        .into_response(),
    }
}

pub async fn backend_action_one_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<BackendActionBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let Some(backend) = state.pool.backend_by_id(id) else {
        return err_response(StatusCode::NOT_FOUND, "后端不存在");
    };
    let (ok, status, resp_body) =
        execute_backend_action_for(&state.http, &backend, body.action).await;
    if matches!(body.action, BackendAction::Flushcache) {
        state.cache.purge();
    }
    audit(
        &state,
        Some(&headers),
        "",
        "backend.action",
        &format!("#{id} {}", backend.url),
        &format!("action={:?} ok={ok} status={status}", body.action),
    );
    Json(json!({
        "ok": ok,
        "status": status,
        "body": resp_body,
        "backendId": backend.id,
        "backendName": backend.name,
    }))
    .into_response()
}

pub async fn backend_action_all_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BackendActionBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let backends: Vec<Backend> = state
        .pool
        .backends()
        .into_iter()
        .filter(|b| b.enabled)
        .collect();
    if backends.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "没有启用的后端");
    }
    let mut results = Vec::new();
    let mut all_ok = true;
    for backend in &backends {
        let (ok, status, resp_body) =
            execute_backend_action_for(&state.http, backend, body.action).await;
        all_ok &= ok;
        results.push(json!({
            "backendId": backend.id,
            "backendName": backend.name,
            "url": backend.url,
            "ok": ok,
            "status": status,
            "body": resp_body,
        }));
    }
    if matches!(body.action, BackendAction::Flushcache) {
        state.cache.purge();
    }
    audit(
        &state,
        Some(&headers),
        "",
        "backend.action",
        "all",
        &format!("action={:?} ok={all_ok}", body.action),
    );
    Json(json!({ "ok": all_ok, "results": results })).into_response()
}

pub async fn get_routing_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(state.pool.routing()).into_response()
}

pub async fn save_routing_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RoutingSettings>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let mut routing = body.normalized();
    if let Some(cid) = routing.canary_backend_id
        && state.pool.backend_by_id(cid).is_none()
    {
        if routing.canary_percent > 0 {
            return err_response(StatusCode::BAD_REQUEST, "试用后端不存在");
        }
        routing.canary_backend_id = None;
    }
    if routing.canary_percent > 0 && routing.canary_backend_id.is_none() {
        return err_response(StatusCode::BAD_REQUEST, "试用比例大于 0 时请选择试用后端");
    }
    if let Err(e) = state.db.save_routing(&routing) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.pool.set_routing(routing.clone());
    state.cache.purge();
    audit(
        &state,
        Some(&headers),
        "",
        "routing.update",
        "routing",
        &format!(
            "strategy={} attempts={} cacheEnabled={} canary={:?}/{}",
            routing.strategy, routing.max_attempts, routing.cache_enabled, routing.canary_backend_id, routing.canary_percent
        ),
    );
    Json(routing).into_response()
}


pub async fn get_cache_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let routing = state.pool.routing();
    Json(state.cache.stats(routing.cache_enabled, routing.cache_max_entries)).into_response()
}

pub async fn purge_cache_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let purged = state.cache.purge();
    audit(
        &state,
        Some(&headers),
        "",
        "cache.purge",
        "response cache",
        &format!("purged={purged}"),
    );
    Json(json!({ "ok": true, "purged": purged })).into_response()
}

pub async fn export_audit_logs_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let format = q
        .get("format")
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_else(|| "json".into());
    let is_csv = format == "csv";
    let db = state.db.clone();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::convert::Infallible>>(8);
    tokio::task::spawn_blocking(move || {
        let send = |data: String| tx.blocking_send(Ok(Bytes::from(data))).is_ok();
        if is_csv {
            if !send(String::from("ts,actor,ip,action,target,detail\n")) {
                return;
            }
        } else if !send(String::from("[\n")) {
            return;
        }
        let mut page = 1_i64;
        let mut sent = 0_i64;
        let mut emitted = 0_i64;
        let mut total = 0_i64;
        loop {
            let res = match db.list_audit(page, 200) {
                Ok(res) => res,
                Err(_) => break,
            };
            if page == 1 {
                total = res.total;
            }
            let fetched = res.items.len();
            if fetched == 0 {
                break;
            }
            let mut chunk = String::new();
            for item in &res.items {
                if is_csv {
                    chunk.push_str(&item.ts.to_string());
                    chunk.push(',');
                    for (index, field) in [
                        item.actor.as_str(),
                        item.ip.as_str(),
                        item.action.as_str(),
                        item.target.as_str(),
                        item.detail.as_str(),
                    ]
                    .iter()
                    .enumerate()
                    {
                        if index > 0 {
                            chunk.push(',');
                        }
                        chunk.push_str(&csv_cell(field));
                    }
                    chunk.push('\n');
                } else {
                    if emitted > 0 {
                        chunk.push(',');
                    }
                    if let Ok(encoded) = serde_json::to_string(item) {
                        chunk.push_str(&encoded);
                    }
                    chunk.push('\n');
                    emitted += 1;
                }
            }
            if !chunk.is_empty() && !send(chunk) {
                return;
            }
            sent += fetched as i64;
            if fetched < 200 || sent >= total {
                break;
            }
            page += 1;
        }
        if !is_csv {
            let _ = send(String::from("\n]\n"));
        }
    });
    let stream = ReceiverStream::new(rx);
    let (content_type, disposition) = if is_csv {
        ("text/csv; charset=utf-8", "attachment; filename=\"subgate-audit.csv\"")
    } else {
        (
            "application/json; charset=utf-8",
            "attachment; filename=\"subgate-audit.json\"",
        )
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .unwrap()
}

pub async fn list_audit_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let page = q.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let page_size = q.get("pageSize").and_then(|v| v.parse().ok()).unwrap_or(20);
    match state.db.list_audit(page, page_size) {
        Ok(res) => Json(res).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn export_subscriptions_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let format = q
        .get("format")
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_else(|| "json".into());
    let hours = q
        .get("hours")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(24 * 30)
        .clamp(1, 24 * 365);
    let limit = q
        .get("limit")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(500)
        .clamp(1, 500);
    let items = match state.db.list_subscriptions(hours, limit) {
        Ok(items) => items,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if format == "csv" {
        let mut out = String::from(
            "sub_id,sub_urls,domains,requests,node_count,upload,download,total,expire,first_seen,last_seen,latest_log_id\n",
        );
        let number = |value: Option<u64>| value.map(|v| v.to_string()).unwrap_or_default();
        for item in &items {
            let fields = [
                item.sub_id.clone(),
                item.sub_urls.join(" | "),
                item.domains.join(" | "),
                item.requests.to_string(),
                item.node_count.map(|v| v.to_string()).unwrap_or_default(),
                number(item.upload),
                number(item.download),
                number(item.total),
                number(item.expire),
                item.first_seen.to_string(),
                item.last_seen.to_string(),
                item.latest_log_id.to_string(),
            ];
            for (index, field) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&csv_cell(field));
            }
            out.push('\n');
        }
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
            .header(
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"subgate-subscriptions.csv\"",
            )
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::from(out))
            .unwrap();
    }
    let body = serde_json::to_vec(&items).unwrap_or_else(|_| b"[]".to_vec());
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"subgate-subscriptions.json\"",
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap()
}

pub async fn list_subscriptions_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let hours = q.get("hours").and_then(|v| v.parse().ok()).unwrap_or(24 * 30);
    let limit = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(100);
    match state.db.list_subscriptions(hours, limit) {
        Ok(items) => Json(items).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn snapshot_extension(target: &str, content_type: &str) -> &'static str {
    let target = target.to_ascii_lowercase();
    let content_type = content_type.to_ascii_lowercase();
    if content_type.contains("json")
        || target.contains("singbox")
        || target.contains("sing-box")
        || target.contains("v2ray")
        || target.contains("json")
    {
        "json"
    } else if content_type.contains("yaml")
        || content_type.contains("yml")
        || target.contains("clash")
        || target.contains("mihomo")
    {
        "yaml"
    } else if target.contains("surge") || target.contains("quan") || target.contains("qx") {
        "conf"
    } else {
        "txt"
    }
}

fn snapshot_download_filename(record: &SnapshotBodyRecord) -> String {
    let stem_source = if !record.sub_id.is_empty() {
        record.sub_id.as_str()
    } else {
        record.sub_key.trim_start_matches("url:")
    };
    let short: String = stem_source
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(16)
        .collect();
    let short = if short.is_empty() {
        "snapshot".to_string()
    } else {
        short
    };
    let target: String = record
        .target
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(20)
        .collect();
    let target = if target.is_empty() {
        "sub".to_string()
    } else {
        target
    };
    format!(
        "subgate-{short}-{target}-{}.{}",
        record.id,
        snapshot_extension(&record.target, &record.content_type)
    )
}

pub async fn list_recent_snapshots_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let limit = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50);
    match state.db.list_recent_snapshots(limit) {
        Ok(items) => Json(items).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn list_subscription_snapshots_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sub_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let sub_id = sub_id.trim();
    if sub_id.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "订阅 ID 不能为空");
    }
    let limit = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50);
    match state.db.list_snapshots_for_sub_id(sub_id, limit) {
        Ok(items) => Json(items).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn get_snapshot_detail_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.get_snapshot_detail(id) {
        Ok(Some(detail)) => Json(detail).into_response(),
        Ok(None) => err_response(StatusCode::NOT_FOUND, "订阅快照不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn snapshot_diff_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let current_detail = match state.db.get_snapshot_detail(id) {
        Ok(Some(detail)) => detail,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "订阅快照不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let explicit_against = q
        .get("against")
        .and_then(|value| value.trim().parse::<i64>().ok());
    if explicit_against == Some(id) {
        return err_response(StatusCode::BAD_REQUEST, "不能与当前快照自身对比");
    }
    let base_detail = if let Some(base_id) = explicit_against {
        match state.db.get_snapshot_detail(base_id) {
            Ok(Some(detail)) => Some(detail),
            Ok(None) => return err_response(StatusCode::NOT_FOUND, "对比基准快照不存在"),
            Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        }
    } else {
        match state.db.previous_snapshot_summary(&current_detail.snapshot) {
            Ok(Some(previous)) => match state.db.get_snapshot_detail(previous.id) {
                Ok(detail) => detail,
                Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
            },
            Ok(None) => None,
            Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        }
    };
    let Some(base_detail) = base_detail else {
        return Json(SubscriptionSnapshotDiff {
            available: false,
            message: "暂无更早的同订阅快照可对比".to_string(),
            current: current_detail.snapshot,
            base: None,
            summary: SnapshotDiffSummary::default(),
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
        })
        .into_response();
    };
    let (added, removed, changed, unchanged) =
        crate::snapshots::diff_snapshot_nodes(&base_detail.nodes, &current_detail.nodes);
    let summary = SnapshotDiffSummary {
        added: added.len(),
        removed: removed.len(),
        changed: changed.len(),
        unchanged,
    };
    Json(SubscriptionSnapshotDiff {
        available: true,
        message: String::new(),
        current: current_detail.snapshot,
        base: Some(base_detail.snapshot),
        summary,
        added,
        removed,
        changed,
    })
    .into_response()
}

pub async fn download_snapshot_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let record = match state.db.get_snapshot_body(id) {
        Ok(Some(record)) => record,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "订阅快照不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let body = match crate::snapshots::decode_snapshot_body(
        &record.body,
        &record.encoding,
        state.config.secret_key.as_deref(),
    ) {
        Ok(body) => body,
        Err(message) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &message),
    };
    audit(
        &state,
        Some(&headers),
        "",
        "subscription.snapshot.download",
        &format!("snapshot#{}", record.id),
        &format!(
            "bytes={} originalBytes={} encoding={}",
            body.len(),
            record.original_bytes,
            record.encoding
        ),
    );
    let content_type = if record.content_type.trim().is_empty() {
        "application/octet-stream".to_string()
    } else {
        record.content_type.trim().to_string()
    };
    let content_type_value = HeaderValue::from_str(&content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    let filename = snapshot_download_filename(&record);
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type_value)
        .header(header::CONTENT_DISPOSITION, disposition)
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(body))
        .unwrap()
}

pub async fn delete_snapshot_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.db.delete_snapshot(id) {
        Ok(true) => {
            audit(
                &state,
                Some(&headers),
                "",
                "subscription.snapshot.delete",
                &format!("snapshot#{id}"),
                "",
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_response(StatusCode::NOT_FOUND, "订阅快照不存在"),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn export_config_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let include_secrets = matches!(
        q.get("includeSecrets").map(|s| s.as_str()),
        Some("1") | Some("true") | Some("yes")
    );
    let backends: Vec<serde_json::Value> = state
        .pool
        .backends()
        .into_iter()
        .map(|b| {
            let mut obj = json!({
                "name": b.name,
                "url": b.url,
                "weight": b.weight,
                "enabled": b.enabled,
                "drain": b.drain,
                "timeoutMs": b.timeout_ms,
                "tags": b.tags,
            });
            if include_secrets && !b.token.is_empty() {
                obj["token"] = json!(b.token);
            }
            obj
        })
        .collect();
    let blacklist = state.db.list_blacklist(None, true).unwrap_or_default();
    let mut payload = json!({
        "version": 1,
        "exportedAt": now_ms(),
        "includeSecrets": include_secrets,
        "backends": backends,
        "routing": state.pool.routing(),
        "settings": state.get_settings(),
        "blacklist": blacklist,
    });
    if include_secrets && let Some(obj) = payload.as_object_mut() {
        obj.insert(
            "alerts".into(),
            serde_json::to_value(state.alerts.current_settings())
                .unwrap_or(serde_json::Value::Null),
        );
    }
    Json(payload).into_response()
}

fn validate_alert_settings_input(settings: AlertSettings) -> Result<AlertSettings, String> {
    let settings = settings.normalized();
    if settings.webhook_url.len() > 2048 {
        return Err("Webhook 地址不能超过 2048 个字符".into());
    }
    if !settings.webhook_url.is_empty() {
        let valid = url::Url::parse(&settings.webhook_url)
            .ok()
            .is_some_and(|parsed| {
                matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
            });
        if !valid {
            return Err("Webhook 地址必须是有效的 http:// 或 https:// 地址".into());
        }
    }
    if !matches!(settings.webhook_type.as_str(), "generic" | "feishu" | "wecom" | "telegram") {
        return Err("告警类型仅支持 generic、feishu、wecom 或 telegram".into());
    }
    if settings.webhook_type == "telegram"
        && !settings.webhook_url.is_empty()
        && settings
            .telegram_chat_id
            .as_deref()
            .unwrap_or("")
            .is_empty()
    {
        return Err("Telegram 告警需要填写 Chat ID".into());
    }
    Ok(settings)
}

pub async fn import_config_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let Some(obj) = body.as_object() else {
        return err_response(StatusCode::BAD_REQUEST, "配置文件必须是 JSON 对象");
    };
    let has_backends = obj.get("backends").is_some_and(|v| !v.is_null());
    let has_routing = obj.get("routing").is_some_and(|v| !v.is_null());
    let has_settings = obj.get("settings").is_some_and(|v| !v.is_null());
    let has_blacklist = obj.get("blacklist").is_some_and(|v| !v.is_null());
    let has_alerts = obj.get("alerts").is_some_and(|v| !v.is_null());
    if !has_backends && !has_routing && !has_settings && !has_blacklist && !has_alerts {
        return err_response(StatusCode::BAD_REQUEST, "配置文件中没有可导入的配置项");
    }
    let secret = state.config.secret_key.as_deref();

    let backends = if let Some(value) = obj.get("backends").filter(|v| !v.is_null()) {
        let Some(arr) = value.as_array() else {
            return err_response(StatusCode::BAD_REQUEST, "backends 必须是数组");
        };
        if arr.is_empty() {
            return err_response(StatusCode::BAD_REQUEST, "至少保留一个后端");
        }
        let mut list = Vec::with_capacity(arr.len());
        let mut seen_urls: HashSet<String> = HashSet::new();
        for item in arr {
            let Some(o) = item.as_object() else {
                return err_response(StatusCode::BAD_REQUEST, "backends 元素格式无效");
            };
            let url_raw = o.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let url = match validate_backend_url(url_raw) {
                Ok(u) => u,
                Err(e) => return err_response(StatusCode::BAD_REQUEST, &e),
            };
            if !seen_urls.insert(url.clone()) {
                return err_response(StatusCode::BAD_REQUEST, "导入配置中存在重复的后端地址");
            }
            let name = o
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| url.clone());
            let token = o
                .get("token")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|t| encrypt_token(t, secret));
            let weight = o
                .get("weight")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .clamp(1, 100) as u32;
            let enabled = o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            let drain = o.get("drain").and_then(|v| v.as_bool()).unwrap_or(false);
            let timeout_ms = o
                .get("timeoutMs")
                .and_then(|v| v.as_u64())
                .and_then(|v| if v == 0 { None } else { Some(v.clamp(100, 120_000)) });
            let tags = o
                .get("tags")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(200)
                .collect();
            list.push(ConfigImportBackend {
                name,
                url,
                token,
                weight,
                enabled,
                drain,
                timeout_ms,
                tags,
            });
        }
        Some(list)
    } else {
        None
    };

    let routing = if let Some(value) = obj.get("routing").filter(|v| !v.is_null()) {
        match serde_json::from_value::<RoutingSettings>(value.clone()) {
            Ok(routing) => Some(routing.normalized()),
            Err(e) => return err_response(StatusCode::BAD_REQUEST, &format!("routing 配置无效: {e}")),
        }
    } else {
        None
    };

    let settings = if let Some(value) = obj.get("settings").filter(|v| !v.is_null()) {
        match serde_json::from_value::<RuntimeSettings>(value.clone()) {
            Ok(mut settings) => {
                settings.rate_limit_max = settings.rate_limit_max.clamp(1, 100_000);
                settings.rate_limit_window_sec = settings.rate_limit_window_sec.clamp(1, 3600);
                settings.auto_ban_threshold = settings.auto_ban_threshold.clamp(5, 100_000);
                settings.auto_ban_duration_min =
                    settings.auto_ban_duration_min.clamp(1, 60 * 24 * 365);
                settings.log_retention_days = settings.log_retention_days.clamp(1, 3650);
                settings.log_max_rows = settings.log_max_rows.clamp(1_000, 10_000_000);
                settings.snapshot_retention_days = settings.snapshot_retention_days.clamp(1, 3650);
                settings.snapshot_max_count = settings.snapshot_max_count.clamp(1, 100_000);
                settings.snapshot_max_total_mb = settings.snapshot_max_total_mb.clamp(1, 10_240);
                settings.sub_id_rate_limit_max = settings.sub_id_rate_limit_max.clamp(1, 100_000);
                settings.sub_id_rate_limit_window_sec =
                    settings.sub_id_rate_limit_window_sec.clamp(1, 3600);
                settings.version_provider = sanitize_version_provider(&settings.version_provider);
                settings.brand_name = sanitize_brand_name(&settings.brand_name);
                settings.brand_icon = match sanitize_brand_icon(&settings.brand_icon) {
                    Ok(icon) => icon,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                match normalize_trusted_proxies(&settings.trusted_proxies, settings.trust_proxy) {
                    Ok(normalized) => settings.trusted_proxies = normalized,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                }
                match normalize_geo_settings(&settings.geo_mode, &settings.geo_local_db_path) {
                    Ok((mode, path)) => {
                        settings.geo_mode = mode;
                        settings.geo_local_db_path = path;
                    }
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                }
                settings.remote_configs =
                    match normalize_remote_configs(std::mem::take(&mut settings.remote_configs)) {
                        Ok(items) => items,
                        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                    };
                settings.remote_config_tag_palette = match normalize_remote_config_tag_palette(
                    std::mem::take(&mut settings.remote_config_tag_palette),
                ) {
                    Ok(colors) => colors,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                Some(settings)
            }
            Err(e) => return err_response(StatusCode::BAD_REQUEST, &format!("settings 配置无效: {e}")),
        }
    } else {
        None
    };

    let blacklist = if let Some(value) = obj.get("blacklist").filter(|v| !v.is_null()) {
        let Some(arr) = value.as_array() else {
            return err_response(StatusCode::BAD_REQUEST, "blacklist 必须是数组");
        };
        let mut entries = Vec::with_capacity(arr.len());
        for item in arr {
            let Ok(input) = serde_json::from_value::<BlacklistInput>(item.clone()) else {
                return err_response(StatusCode::BAD_REQUEST, "blacklist 条目无效");
            };
            if let Some(msg) = validate_blacklist_pattern(input.rule_type, &input.pattern) {
                return err_response(
                    StatusCode::BAD_REQUEST,
                    &format!("blacklist 条目无效：{msg}"),
                );
            }
            entries.push(input);
        }
        Some(entries)
    } else {
        None
    };

    let alerts = if let Some(value) = obj.get("alerts").filter(|v| !v.is_null()) {
        match serde_json::from_value::<AlertSettings>(value.clone()) {
            Ok(settings) => match validate_alert_settings_input(settings) {
                Ok(settings) => Some(settings),
                Err(msg) => {
                    return err_response(
                        StatusCode::BAD_REQUEST,
                        &format!("alerts 配置无效：{msg}"),
                    );
                }
            },
            Err(e) => return err_response(StatusCode::BAD_REQUEST, &format!("alerts 配置无效: {e}")),
        }
    } else {
        None
    };
    let alerts_json = alerts
        .as_ref()
        .map(|settings| serde_json::to_string(settings).unwrap_or_else(|_| "{}".into()));

    let imported_backends = backends.as_ref().map(Vec::len).unwrap_or(0);
    let has_blacklist_entries = blacklist.is_some();
    let plan = ConfigImportPlan {
        backends,
        routing,
        settings,
        blacklist,
        alerts_json,
    };
    if let Err(e) = state.db.apply_config_import(&plan) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }

    if plan.backends.is_some()
        && let Err(e) = reload_pool_from_db(&state)
    {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    if let Some(routing) = &plan.routing {
        state.pool.set_routing(routing.clone());
        state.cache.purge();
    }
    if let Some(settings) = &plan.settings {
        state.set_settings(settings.clone());
    }
    if has_blacklist_entries {
        state.guard.reload();
    }
    if let Some(settings) = &alerts {
        state.alerts.update_settings(settings.clone());
    }

    audit(
        &state,
        Some(&headers),
        "",
        "config.import",
        "config",
        &format!("backends={imported_backends} alerts={}", alerts.is_some()),
    );
    Json(json!({
        "ok": true,
        "importedBackends": imported_backends,
        "alertsImported": alerts.is_some(),
    }))
    .into_response()
}

fn alert_settings_view(state: &AppState) -> serde_json::Value {
    let settings = state.alerts.current_settings();
    json!({
        "configured": settings.is_enabled(),
        "webhookUrl": settings.webhook_url,
        "webhookType": settings.webhook_type,
        "telegramChatId": settings.telegram_chat_id.unwrap_or_default(),
        "cooldownSec": settings.cooldown_sec,
    })
}

pub async fn get_alert_settings_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(alert_settings_view(&state)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AlertSettingsBody {
    pub webhook_url: Option<String>,
    pub webhook_type: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub cooldown_sec: Option<u64>,
}

pub async fn save_alert_settings_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AlertSettingsBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let current = state.alerts.current_settings();
    let webhook_url = body
        .webhook_url
        .unwrap_or(current.webhook_url)
        .trim()
        .to_string();
    if webhook_url.len() > 2048 {
        return err_response(StatusCode::BAD_REQUEST, "Webhook 地址不能超过 2048 个字符");
    }
    if !webhook_url.is_empty() {
        let valid = url::Url::parse(&webhook_url)
            .ok()
            .is_some_and(|parsed| {
                matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
            });
        if !valid {
            return err_response(
                StatusCode::BAD_REQUEST,
                "Webhook 地址必须是有效的 http:// 或 https:// 地址",
            );
        }
    }
    let webhook_type = body
        .webhook_type
        .unwrap_or(current.webhook_type)
        .trim()
        .to_ascii_lowercase();
    let webhook_type = if webhook_type.is_empty() {
        "generic".to_string()
    } else {
        webhook_type
    };
    if !matches!(webhook_type.as_str(), "generic" | "feishu" | "wecom" | "telegram") {
        return err_response(
            StatusCode::BAD_REQUEST,
            "告警类型仅支持 generic、feishu、wecom 或 telegram",
        );
    }
    let telegram_chat_id = body
        .telegram_chat_id
        .unwrap_or_else(|| current.telegram_chat_id.unwrap_or_default())
        .trim()
        .to_string();
    if webhook_type == "telegram" && !webhook_url.is_empty() && telegram_chat_id.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "Telegram 告警需要填写 Chat ID");
    }
    let cooldown_sec = body
        .cooldown_sec
        .unwrap_or(current.cooldown_sec)
        .clamp(10, 86_400);
    let settings = AlertSettings {
        webhook_url,
        webhook_type,
        telegram_chat_id: (!telegram_chat_id.is_empty()).then_some(telegram_chat_id),
        cooldown_sec,
    }
    .normalized();
    let raw = serde_json::to_string(&settings).unwrap_or_else(|_| "{}".into());
    if let Err(error) = state.db.set_app_setting(ALERT_SETTINGS_KEY, &raw) {
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("保存告警配置失败：{error}"),
        );
    }
    state.alerts.update_settings(settings);
    audit(
        &state,
        Some(&headers),
        "",
        "alert.settings.save",
        "webhook",
        &format!(
            "enabled={} type={} cooldownSec={}",
            state.alerts.is_configured(),
            state.alerts.current_settings().webhook_type,
            state.alerts.current_settings().cooldown_sec
        ),
    );
    Json(alert_settings_view(&state)).into_response()
}

pub async fn test_alert_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if !state.alerts.is_configured() {
        return err_response(
            StatusCode::BAD_REQUEST,
            "还没有配置告警 Webhook，请先到「通知」页填写并保存",
        );
    }
    let event = AlertEvent {
        key: "manual-test".into(),
        level: "info".into(),
        title: "subgate 测试告警".into(),
        message: "这是一条来自后台的测试告警，说明 Webhook 配置可用。".into(),
    };
    let result = state.alerts.send_now(&event).await;
    audit(
        &state,
        Some(&headers),
        "",
        "alert.test",
        "webhook",
        if result.is_ok() { "ok" } else { "failed" },
    );
    match result {
        Ok((status, body)) => Json(json!({ "ok": true, "status": status, "body": body })).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

fn metrics_label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('"', "\\\"")
}

pub async fn metrics(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    use std::fmt::Write as _;
    let snapshot = state.pool.snapshot();
    let routing = &snapshot.routing;
    let cache = state.cache.stats(routing.cache_enabled, routing.cache_max_entries);
    let m = &state.metrics;
    let mut out = String::new();
    let version = env!("SUBGATE_VERSION").replace('"', "\\\"");
    let commit = env!("SUBGATE_BUILD_COMMIT").replace('"', "\\\"");
    let branch = env!("SUBGATE_BUILD_BRANCH").replace('"', "\\\"");
    let _ = writeln!(out, "# HELP subgate_build_info Build metadata.");
    let _ = writeln!(out, "# TYPE subgate_build_info gauge");
    let _ = writeln!(
        out,
        "subgate_build_info{{version=\"{version}\",commit=\"{commit}\",branch=\"{branch}\"}} 1"
    );
    let _ = writeln!(out, "# HELP subgate_uptime_seconds Process uptime in seconds.");
    let _ = writeln!(out, "# TYPE subgate_uptime_seconds gauge");
    let _ = writeln!(out, "subgate_uptime_seconds {}", state.started_at.elapsed().as_secs());
    let _ = writeln!(out, "subgate_alert_configured {}", if state.alerts.is_configured() { 1 } else { 0 });
    let _ = writeln!(out, "# HELP subgate_requests_total Total guarded requests handled.");
    let _ = writeln!(out, "# TYPE subgate_requests_total counter");
    let _ = writeln!(out, "subgate_requests_total {}", m.requests_total.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_requests_allowed_total {}", m.allowed_total.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_requests_blocked_total {}", m.blocked_total.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_requests_ratelimited_total {}", m.ratelimited_total.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_requests_errors_total {}", m.errors_total.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_failover_requests_total {}", m.failover_requests.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_cache_hits_total {}", m.cache_hits.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_cache_misses_total {}", m.cache_misses.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_cache_coalesced_total {}", m.cache_coalesced.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_cache_stale_total {}", m.cache_stale.load(Ordering::Relaxed));
    let _ = writeln!(out, "subgate_cache_enabled {}", if cache.enabled { 1 } else { 0 });
    let _ = writeln!(out, "subgate_cache_entries {}", cache.entries);
    let _ = writeln!(
        out,
        "subgate_empty_nodes_retries_total {}",
        m.empty_nodes_retries_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(out, "# HELP subgate_requests_latency_ms Guarded request latency in milliseconds.");
    let _ = writeln!(out, "# TYPE subgate_requests_latency_ms histogram");
    const LATENCY_BOUNDS_MS: [u64; 8] = [50, 100, 250, 500, 1000, 2500, 5000, 10000];
    let mut cumulative = 0u64;
    for (index, bound) in LATENCY_BOUNDS_MS.iter().enumerate() {
        cumulative = cumulative
            .saturating_add(m.latency_buckets[index].load(Ordering::Relaxed));
        let _ = writeln!(
            out,
            "subgate_requests_latency_ms_bucket{{le=\"{bound}\"}} {cumulative}"
        );
    }
    cumulative = cumulative.saturating_add(m.latency_buckets[8].load(Ordering::Relaxed));
    let _ = writeln!(
        out,
        "subgate_requests_latency_ms_bucket{{le=\"+Inf\"}} {cumulative}"
    );
    let _ = writeln!(
        out,
        "subgate_requests_latency_ms_sum {}",
        m.latency_sum_ms.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_requests_latency_ms_count {}",
        m.latency_count.load(Ordering::Relaxed)
    );
    let usage = state.db.get_database_usage();
    let _ = writeln!(out, "subgate_database_logical_bytes {}", usage.logical_bytes);
    let _ = writeln!(out, "subgate_database_free_bytes {}", usage.free_bytes);
    let _ = writeln!(out, "subgate_database_disk_bytes {}", usage.disk_bytes);
    let _ = writeln!(out, "subgate_database_wal_bytes {}", usage.wal_bytes);
    let _ = writeln!(out, "subgate_backends_total {}", snapshot.summary.total);
    let _ = writeln!(out, "subgate_backends_enabled {}", snapshot.summary.enabled);
    let _ = writeln!(out, "subgate_backends_healthy {}", snapshot.summary.healthy);
    let _ = writeln!(out, "subgate_backends_open_circuit {}", snapshot.summary.open_circuit);
    let settings = state.get_settings();
    if let Ok(logs) = state.db.get_log_storage(
        settings.log_retention_days,
        settings.log_max_rows,
        state.config.cleanup_interval_sec,
    ) {
        let _ = writeln!(out, "# HELP subgate_logs_total Total request logs currently stored.");
        let _ = writeln!(out, "# TYPE subgate_logs_total gauge");
        let _ = writeln!(out, "subgate_logs_total {}", logs.total_logs);
        let _ = writeln!(out, "subgate_logs_expired_pending {}", logs.expired_logs);
        let _ = writeln!(out, "subgate_logs_over_limit_pending {}", logs.over_limit_logs);
        let _ = writeln!(out, "subgate_logs_retention_days {}", logs.retention_days);
        let _ = writeln!(out, "subgate_logs_max_rows {}", logs.max_rows);
        let _ = writeln!(
            out,
            "subgate_logs_oldest_timestamp_seconds {}",
            logs.oldest_ts.unwrap_or(0) / 1000
        );
        let _ = writeln!(out, "subgate_logs_database_bytes {}", logs.database_bytes);
    }
    let _ = writeln!(out, "# TYPE subgate_backend_up gauge");
    for b in &snapshot.items {
        let name = metrics_label(&b.name);
        let labels = format!("backend=\"{name}\",id=\"{}\"", b.id);
        let up = if b.enabled && !b.drain && b.online && b.circuit == "closed" { 1 } else { 0 };
        let open = if b.circuit == "open" { 1 } else { 0 };
        let _ = writeln!(out, "subgate_backend_up{{{labels}}} {up}");
        let _ = writeln!(out, "subgate_backend_circuit_open{{{labels}}} {open}");
        let _ = writeln!(out, "subgate_backend_requests_total{{{labels}}} {}", b.requests);
        let _ = writeln!(out, "subgate_backend_success_total{{{labels}}} {}", b.successes);
        let _ = writeln!(out, "subgate_backend_failures_total{{{labels}}} {}", b.failures);
        let _ = writeln!(out, "subgate_backend_failovers_in_total{{{labels}}} {}", b.failovers_in);
        let _ = writeln!(out, "subgate_backend_latency_ms{{{labels}}} {}", b.ewma_latency_ms.unwrap_or(0));
    }
    let converters = state.db.list_converters().unwrap_or_default();
    let running_count = converters
        .iter()
        .filter(|converter| converter.status == "running")
        .count();
    let _ = writeln!(out, "# HELP subgate_converters_total Total managed converter instances.");
    let _ = writeln!(out, "# TYPE subgate_converters_total gauge");
    let _ = writeln!(out, "subgate_converters_total {}", converters.len());
    let _ = writeln!(out, "subgate_converters_running {running_count}");
    let _ = writeln!(out, "# TYPE subgate_converter_up gauge");
    for converter in &converters {
        let name = metrics_label(&converter.name);
        let engine = metrics_label(&converter.engine);
        let driver = metrics_label(&converter.driver);
        let labels = format!(
            "converter=\"{name}\",id=\"{}\",engine=\"{engine}\",driver=\"{driver}\"",
            converter.id
        );
        let up = if converter.status == "running" { 1 } else { 0 };
        let _ = writeln!(out, "subgate_converter_up{{{labels}}} {up}");
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        out,
    )
        .into_response()
}
