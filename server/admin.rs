use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::alert::{ALERT_SETTINGS_KEY, AlertEvent, AlertSettings};
use crate::app::AppState;
use crate::backend_adapter::BackendAdapterKind;
use crate::auth::{
    REMEMBER_TTL_MS, REMEMBER_TTL_SECS, SESSION_COOKIE, base32_encode, generate_totp_secret_hex,
    sha256_hex, totp_otpauth_uri,
};
use crate::db::{ConfigImportBackend, ConfigImportPlan, LogQueryFilter, now_ms};
use crate::geo::normalize_geo_settings;
use crate::guard::validate_blacklist_pattern;
use crate::ip::{parse_trusted_proxies, resolve_client_ip_with_set};
use crate::models::{
    AuthState, BackendUpsert, BlacklistInput, BlacklistPatch, MAX_AGG_REFRESH_MINUTES,
    MIN_AGG_REFRESH_MINUTES, RoutingSettings, RuntimeSettings,
    ShortLinkCreateInput, ShortLinkPatch, StorageCleanupResult, StorageOverview,
    normalize_remote_config_tag_palette,
};
use crate::short_links::{
    CreateShortLinkError, SHORT_LINK_MAX_TTL_DAYS, create_short_link_record,
    find_source_cycle_for_target, normalize_admin_short_link_target, normalize_public_base_url,
    normalize_ttl_days, own_gateway_authorities, sanitize_short_link_note, short_link_expiry,
};
use crate::upstream::{Backend, probe_backend};

fn err_response(status: StatusCode, msg: &str) -> Response {
    let msg = crate::i18n::localize(msg);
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

pub(crate) fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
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
pub(crate) fn secure_cookie_suffix(
    headers: &HeaderMap,
    state: &AppState,
    peer_ip: Option<std::net::IpAddr>,
) -> &'static str {
    let peer_trusted = state.get_settings().trust_proxy
        && peer_ip.is_some_and(|ip| state.get_trusted_proxies().contains(ip));
    let https = peer_trusted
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

fn session_cookie(
    token: &str,
    max_age: u64,
    headers: &HeaderMap,
    state: &AppState,
    peer_ip: Option<std::net::IpAddr>,
) -> String {
    let secure = secure_cookie_suffix(headers, state, peer_ip);
    format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")
}

fn attach_session_cookie(
    res: &mut Response,
    token: &str,
    max_age: u64,
    headers: &HeaderMap,
    state: &AppState,
    peer_ip: Option<std::net::IpAddr>,
) {
    if let Ok(value) =
        HeaderValue::from_str(&session_cookie(token, max_age, headers, state, peer_ip))
    {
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
    // Reject password-as-Bearer whenever TOTP 2FA is enabled so 2FA cannot be bypassed.
    if state.totp_enabled() {
        return None;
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
    let trusted_proxies = state.get_trusted_proxies();
    resolve_client_ip_with_set(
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
    if state.totp_enabled() {
        return Ok(false);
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
    _headers: Option<&HeaderMap>,
    ip: &str,
    action: &str,
    target: &str,
    detail: &str,
) {
    let ip_value = if !ip.is_empty() {
        ip.to_string()
    } else {
        "admin".into()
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
                Some(addr.ip()),
            ));
        } else {
            state.sessions.remove_session(&session.token);
            auth = None;
            refreshed_cookie = Some(session_cookie("", 0, &headers, &state, Some(addr.ip())));
        }
    }

    let settings = state.get_settings();
    let effective_masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    let mut res = Json(AuthState {
        authenticated: auth.is_some(),
        auth_required: true,
        using_default_password: auth.is_some() && state.using_default_admin_password(),
        expires_at: auth.flatten(),
        version: env!("SUBGATE_VERSION").to_string(),
        brand_name: settings.brand_name.clone(),
        brand_icon: settings.brand_icon.clone(),
        mask_subscription_urls: settings.mask_subscription_urls,
        subscription_urls_masked: effective_masked,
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
    let trusted_proxies = state.get_trusted_proxies();
    let ip = resolve_client_ip_with_set(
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
    } else if trimmed_candidate != candidate && state.verify_admin_password(trimmed_candidate) {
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
    let effective_masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    let mut res = Json(AuthState {
        authenticated: true,
        auth_required: true,
        using_default_password: state.using_default_admin_password(),
        expires_at: Some(expires_at),
        version: env!("SUBGATE_VERSION").to_string(),
        brand_name: settings.brand_name.clone(),
        brand_icon: settings.brand_icon.clone(),
        mask_subscription_urls: settings.mask_subscription_urls,
        subscription_urls_masked: effective_masked,
    })
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_session_cookie(&mut res, &token, max_age, &headers, &state, Some(addr.ip()));
    audit(&state, Some(&headers), &ip, "login.success", "", "");
    res
}

pub async fn logout(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = cookie_token(&headers) {
        state.sessions.remove_session(&token);
        let _ = state.db.delete_remember_token(&sha256_hex(&token));
    }
    let mut res = Json(json!({ "ok": true })).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_session_cookie(&mut res, "", 0, &headers, &state, Some(addr.ip()));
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
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let ip = admin_request_ip(&headers, Some(addr), &state);
    if let Some(retry_after) = state.sessions.login_retry_after_secs(&ip) {
        return retry_after_response(
            retry_after,
            &format!("认证失败次数过多，请 {retry_after} 秒后再试"),
        );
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
        state.sessions.record_login_failure(&ip);
        audit(
            &state,
            Some(&headers),
            &ip,
            "password.change.failure",
            "admin",
            "current password mismatch",
        );
        return err_response(StatusCode::UNAUTHORIZED, "当前密码不正确");
    }
    state.sessions.clear_login_failures(&ip);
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
    attach_session_cookie(&mut res, &token, max_age, &headers, &state, Some(addr.ip()));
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
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<TotpCodeBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let ip = admin_request_ip(&headers, Some(addr), &state);
    if let Some(retry_after) = state.sessions.login_retry_after_secs(&ip) {
        return retry_after_response(
            retry_after,
            &format!("认证失败次数过多，请 {retry_after} 秒后再试"),
        );
    }
    if state.totp_enabled() {
        return err_response(StatusCode::BAD_REQUEST, "两步验证已启用");
    }
    let Some(secret) = state.pending_totp_secret() else {
        return err_response(StatusCode::BAD_REQUEST, "请先获取两步验证密钥");
    };
    let now_secs = (now_ms() / 1000) as u64;
    let Some(step) = crate::auth::verify_totp_code_step(&secret, &body.code, now_secs) else {
        state.sessions.record_login_failure(&ip);
        return err_response(StatusCode::BAD_REQUEST, "验证码不正确或已过期");
    };
    if !state.sessions.accept_totp_step(step) {
        return err_response(StatusCode::BAD_REQUEST, "验证码不正确或已过期");
    }
    state.sessions.clear_login_failures(&ip);
    if let Err(e) = state.save_totp_secret(&secret) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.set_pending_totp_secret(None);
    audit(&state, Some(&headers), &ip, "security.totp.enable", "admin", "");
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
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<TotpDisableBody>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let ip = admin_request_ip(&headers, Some(addr), &state);
    if let Some(retry_after) = state.sessions.login_retry_after_secs(&ip) {
        return retry_after_response(
            retry_after,
            &format!("认证失败次数过多，请 {retry_after} 秒后再试"),
        );
    }
    if !state.verify_admin_password(&body.current_password) {
        state.sessions.record_login_failure(&ip);
        return err_response(StatusCode::BAD_REQUEST, "当前密码不正确");
    }
    if !state.totp_enabled() {
        return err_response(StatusCode::BAD_REQUEST, "两步验证未启用");
    }
    if !state.verify_totp_now(&body.code) {
        state.sessions.record_login_failure(&ip);
        return err_response(StatusCode::BAD_REQUEST, "两步验证码不正确");
    }
    state.sessions.clear_login_failures(&ip);
    if let Err(e) = state.clear_totp_secret() {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    audit(&state, Some(&headers), &ip, "security.totp.disable", "admin", "");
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
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    let db = state.db.clone();
    let hours = q.hours.unwrap_or(24);
    match tokio::task::spawn_blocking(move || db.get_stats(hours)).await {
        Ok(Ok(mut data)) => {
            if masked {
                for item in &mut data.top_sub_ids {
                    item.value = crate::secure_store::mask_sub_id(&item.value);
                }
            }
            Json(data).into_response()
        }
        Ok(Err(e)) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        Err(_) => err_response(StatusCode::INTERNAL_SERVER_ERROR, "统计查询失败"),
    }
}

pub async fn node_mask_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let settings = state.get_settings();
    Json(state.node_mask.status_json(&settings)).into_response()
}

pub async fn node_mask_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<u64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    match state.node_mask.task_json(id) {
        Some(task) => Json(task).into_response(),
        None => err_response(StatusCode::NOT_FOUND, "脱敏任务不存在或已被清理"),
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
    let sse_headers = headers.clone();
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
            Ok(mut log) => {
                if crate::star_gate::subscription_urls_masked(&auth_state, &sse_headers) {
                    mask_log_subscription_urls(&mut log);
                }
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

fn mask_log_subscription_urls(log: &mut crate::models::RequestLogRecord) {
    log.request_url = crate::secure_store::mask_url(&log.request_url);
    log.query_raw = crate::secure_store::mask_query_raw(&log.query_raw);
    log.config_url = crate::secure_store::mask_url(&log.config_url);
    log.sub_urls = log
        .sub_urls
        .iter()
        .map(|url| crate::secure_store::mask_url(url))
        .collect();
    log.sub_ids = log
        .sub_ids
        .iter()
        .map(|id| crate::secure_store::mask_sub_id(id))
        .collect();
    if let Some(value) = log.matched_rule_value.as_deref() {
        log.matched_rule_value = match log.matched_rule_type {
            Some(crate::models::BlacklistType::Url) => Some(crate::secure_store::mask_url(value)),
            Some(crate::models::BlacklistType::SubId) => {
                Some(crate::secure_store::mask_sub_id(value))
            }
            _ => log.matched_rule_value.clone(),
        };
    }
    log.resolved_url = log
        .resolved_url
        .as_deref()
        .map(crate::secure_store::mask_url);
}

fn mask_short_link_target(link: &mut crate::models::ShortLinkRecord) {
    link.target_path = crate::secure_store::mask_url(&link.target_path);
}

fn mask_blacklist_entry(entry: &mut crate::models::BlacklistEntry) {
    match entry.rule_type {
        crate::models::BlacklistType::Url => {
            entry.pattern = crate::secure_store::mask_url(&entry.pattern);
        }
        crate::models::BlacklistType::SubId => {
            entry.pattern = crate::secure_store::mask_sub_id(&entry.pattern);
        }
        _ => {}
    }
    entry.reason = crate::secure_store::mask_blacklist_reason(&entry.reason);
}

fn mask_subscription_insight(item: &mut crate::models::SubscriptionInsight) {
    item.key = crate::secure_store::mask_subscription_key(&item.key);
    item.sub_id = crate::secure_store::mask_sub_id(&item.sub_id);
    item.sub_urls = item
        .sub_urls
        .iter()
        .map(|url| crate::secure_store::mask_url(url))
        .collect();
}

/// 切换订阅地址脱敏开关：默认开启（true）；关闭（false）必须先完成 GitHub Star 验证。
#[derive(Deserialize)]
pub struct SubscriptionUrlMaskUpdate {
    pub masked: bool,
}

pub async fn set_subscription_url_mask_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SubscriptionUrlMaskUpdate>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    if !body.masked && !crate::star_gate::is_verified(&state, &headers) {
        return err_response(
            StatusCode::FORBIDDEN,
            "关闭订阅地址脱敏需要先完成 GitHub Star 验证",
        );
    }
    let mut next = state.get_settings().as_ref().clone();
    next.mask_subscription_urls = body.masked;
    if let Err(e) = state.db.save_settings(&next) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.set_settings(next);
    let effective_masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    audit(
        &state,
        Some(&headers),
        "",
        "subscription_url_mask.update",
        "subscription url mask",
        &format!("masked={} effectiveMasked={effective_masked}", body.masked),
    );
    Json(json!({ "masked": body.masked, "effectiveMasked": effective_masked })).into_response()
}

pub async fn list_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LogsQueryParams>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    let db = state.db.clone();
    let filter = q.into_filter(50);
    match tokio::task::spawn_blocking(move || db.query_logs(&filter)).await {
        Ok(Ok(mut res)) => {
            if masked {
                for item in &mut res.items {
                    mask_log_subscription_urls(item);
                }
            }
            Json(res).into_response()
        }
        Ok(Err(e)) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        Err(_) => err_response(StatusCode::INTERNAL_SERVER_ERROR, "日志查询失败"),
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

pub async fn rule_postprocess_defaults_handler() -> Response {
    Json(json!({
        "defaults": crate::region_policy::default_rule_postprocess_profile()
    }))
    .into_response()
}

pub async fn region_diagnostics_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(json!({ "entries": state.region_diagnostics() })).into_response()
}

pub async fn get_log_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    match state.db.get_log_by_id(id) {
        Ok(Some(mut log)) => {
            if masked {
                mask_log_subscription_urls(&mut log);
            }
            Json(log).into_response()
        }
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

pub async fn log_storage(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let settings = state.get_settings();
    let db = state.db.clone();
    let retention_days = settings.log_retention_days;
    let max_rows = settings.log_max_rows;
    let cleanup_interval_sec = state.config.cleanup_interval_sec;
    match tokio::task::spawn_blocking(move || {
        db.get_log_storage(retention_days, max_rows, cleanup_interval_sec)
    })
    .await
    {
        Ok(Ok(stats)) => Json(stats).into_response(),
        Ok(Err(e)) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        Err(_) => err_response(StatusCode::INTERNAL_SERVER_ERROR, "存储统计查询失败"),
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
    let blocking_state = state.clone();
    match tokio::task::spawn_blocking(move || build_storage_overview(&blocking_state)).await {
        Ok(Ok(storage)) => Json(storage).into_response(),
        Ok(Err(e)) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        Err(_) => err_response(StatusCode::INTERNAL_SERVER_ERROR, "存储概览查询失败"),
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
    let (mut want_logs, mut want_audit, mut want_geo, mut want_cache) =
        (false, false, false, false);
    for target in &body.targets {
        match target.as_str() {
            "requestLogs" => want_logs = true,
            "auditLogs" => want_audit = true,
            "ipGeoCache" => want_geo = true,
            "responseCache" => want_cache = true,
            _ => return err_response(StatusCode::BAD_REQUEST, "不支持清理的数据类型"),
        }
    }

    let before = state.db.get_database_usage();
    let mut cleared_request_logs = 0i64;
    let mut cleared_audit_logs = 0i64;
    let mut cleared_ip_geo = 0i64;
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
            "targets={} clearedLogs={} clearedAudit={} clearedIpGeo={} purgedCache={}",
            body.targets.join(","),
            cleared_request_logs,
            cleared_audit_logs,
            cleared_ip_geo,
            purged_cache_entries
        ),
    );

    let db_touched = want_logs || want_audit || want_geo;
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
        purged_cache_entries,
        reclaimed_bytes: before.disk_bytes.saturating_sub(after.disk_bytes),
        vacuumed,
        storage,
    })
    .into_response()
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
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    match state.db.list_blacklist(q.rule_type.as_deref(), true) {
        Ok(mut items) => {
            if masked {
                for item in &mut items {
                    mask_blacklist_entry(item);
                }
            }
            Json(items).into_response()
        }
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
    if matches!(
        input.rule_type,
        crate::models::BlacklistType::Url | crate::models::BlacklistType::SubId
    ) {
        let trimmed = input.pattern.trim();
        if crate::secure_store::is_masked_url(trimmed)
            || trimmed == crate::secure_store::HIDDEN_URL
        {
            return err_response(
                StatusCode::BAD_REQUEST,
                "订阅地址或订阅 ID 已脱敏，请先解锁后再加入黑名单",
            );
        }
    }
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    match state.db.upsert_blacklist(&input, "manual") {
        Ok(mut entry) => {
            state.guard.reload();
            if masked {
                mask_blacklist_entry(&mut entry);
            }
            (StatusCode::CREATED, Json(entry)).into_response()
        }
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn update_blacklist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(mut patch): Json<BlacklistPatch>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let current = match state.db.get_blacklist_by_id(id) {
        Ok(Some(c)) => c,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "规则不存在"),
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    if matches!(
        current.rule_type,
        crate::models::BlacklistType::Url | crate::models::BlacklistType::SubId
    ) && let Some(pat) = patch.pattern.as_deref()
    {
        let trimmed = pat.trim();
        // 脱敏态提交空串或打码占位值时，保留原 URL / 订阅 ID 黑名单规则不覆写。
        if trimmed.is_empty()
            || crate::secure_store::is_masked_url(trimmed)
            || trimmed == crate::secure_store::HIDDEN_URL
        {
            patch.pattern = None;
        }
    }
    if let Some(pat) = patch.pattern.as_deref()
        && let Some(msg) = validate_blacklist_pattern(current.rule_type, pat)
    {
        return err_response(StatusCode::BAD_REQUEST, msg);
    }
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    match state.db.update_blacklist(id, &patch) {
        Ok(Some(mut updated)) => {
            state.guard.reload();
            if masked {
                mask_blacklist_entry(&mut updated);
            }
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
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    match state.db.list_short_links(
        q.query.as_deref().unwrap_or(""),
        q.status.as_deref().unwrap_or(""),
        page,
        page_size,
        now_ms(),
    ) {
        Ok(mut res) => {
            if masked {
                for item in &mut res.items {
                    mask_short_link_target(item);
                }
            }
            Json(res).into_response()
        }
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn create_short_link_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<ShortLinkCreateInput>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let settings = state.get_settings();
    if let Ok(normalized) = normalize_admin_short_link_target(&input.target_path)
        && !normalized.starts_with("/agg/")
    {
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        let own = own_gateway_authorities(
            &headers,
            &settings,
            peer_trusted_proxy,
            Some(&state.config.host),
            Some(state.config.port),
        );
        if let Some(message) = find_source_cycle_for_target(&normalized, &own, &state.db) {
            return err_response(StatusCode::BAD_REQUEST, message);
        }
    }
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
        Ok(mut link) => {
            audit(
                &state,
                Some(&headers),
                "",
                "short_links.create",
                &link.code,
                &format!("ttlDays={} noteChars={}", link.ttl_days, link.note.chars().count()),
            );
            if crate::star_gate::subscription_urls_masked(&state, &headers) {
                mask_short_link_target(&mut link);
            }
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
        Ok(Some(mut updated)) => {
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
            if crate::star_gate::subscription_urls_masked(&state, &headers) {
                mask_short_link_target(&mut updated);
            }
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

const PROXY_CHECK_TIMEOUT_SECS: u64 = 6;
/// 出口 IP 探测来源：只查公网 IP，不访问业务站点；trace 响应还会携带 Cloudflare 视角的 IP。
const PROXY_ECHO_SOURCES: [(&str, &str); 2] = [
    ("cloudflare", "https://www.cloudflare.com/cdn-cgi/trace"),
    ("ipify", "https://api.ipify.org/"),
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyCheckRequest {
    #[serde(default)]
    proxy_mode: String,
    #[serde(default)]
    proxy_url: String,
    #[serde(default)]
    proxy_bypass: String,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyExitResult {
    ok: bool,
    ip: String,
    source: String,
    elapsed_ms: u64,
    error: String,
    geo: Option<crate::models::IpGeoInfo>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyCheckResponse {
    mode: String,
    system: crate::net_proxy::SystemProxyEnv,
    system_detected: bool,
    exit: ProxyExitResult,
}

/// 用尚未保存的出口设置查询一次公网出口 IP，并用内置归属地能力给出国家 / 地区 / 城市 / 运营商。
pub async fn proxy_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ProxyCheckRequest>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let mode = match crate::net_proxy::normalize_proxy_mode(&body.proxy_mode) {
        Ok(mode) => mode,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    let plan = match crate::net_proxy::ResolvedProxy::from_mode(
        &mode,
        &body.proxy_url,
        &body.proxy_bypass,
    ) {
        Ok(plan) => plan,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    let builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(3))
        .timeout(Duration::from_secs(PROXY_CHECK_TIMEOUT_SECS))
        .pool_max_idle_per_host(2);
    let client = match crate::net_proxy::apply_proxy(builder, plan.as_ref()).build() {
        Ok(client) => client,
        Err(err) => {
            return err_response(
                StatusCode::BAD_REQUEST,
                &format!("测试客户端创建失败：{}", err.without_url()),
            );
        }
    };

    let mut exit = ProxyExitResult {
        ok: false,
        ip: String::new(),
        source: String::new(),
        elapsed_ms: 0,
        error: String::new(),
        geo: None,
    };
    for (source, url) in PROXY_ECHO_SOURCES {
        let started = std::time::Instant::now();
        match client.get(url).send().await {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    exit.elapsed_ms = started.elapsed().as_millis() as u64;
                    exit.error = if status.as_u16() == 407 {
                        "代理认证失败（HTTP 407）".to_string()
                    } else {
                        format!("请求失败：HTTP {}", status.as_u16())
                    };
                    continue;
                }
                let body = resp.text().await.unwrap_or_default();
                let Some(ip) = parse_echo_ip(source, &body) else {
                    exit.elapsed_ms = started.elapsed().as_millis() as u64;
                    exit.error = "未获取到出口 IP".to_string();
                    continue;
                };
                let settings = state.get_settings();
                let geo = state
                    .geo
                    .resolve_many(std::slice::from_ref(&ip), &settings.geo_mode, &settings.geo_local_db_path)
                    .await
                    .into_iter()
                    .next();
                exit = ProxyExitResult {
                    ok: true,
                    ip,
                    source: source.to_string(),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    error: String::new(),
                    geo,
                };
                break;
            }
            Err(err) => {
                exit.elapsed_ms = started.elapsed().as_millis() as u64;
                exit.error = describe_proxy_check_error(err);
            }
        }
    }

    audit(
        &state,
        Some(&headers),
        "",
        "settings.proxy_check",
        "network proxy",
        &format!("mode={} ok={} source={}", mode, exit.ok, exit.source),
    );
    let system = crate::net_proxy::system_proxy_env();
    Json(ProxyCheckResponse {
        mode,
        system_detected: system.detected(),
        system,
        exit,
    })
    .into_response()
}

fn parse_echo_ip(source: &str, body: &str) -> Option<String> {
    let candidate = if source == "cloudflare" {
        body.lines()
            .find_map(|line| line.trim().strip_prefix("ip="))
            .map(str::trim)
            .unwrap_or("")
    } else {
        body.trim()
    };
    candidate
        .parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

fn describe_proxy_check_error(err: reqwest::Error) -> String {
    if err.is_timeout() {
        return format!("连接超时（{} 秒）", PROXY_CHECK_TIMEOUT_SECS);
    }
    if err.is_connect() {
        return "无法连接代理或目标".into();
    }
    format!("请求失败：{}", err.without_url())
}

pub async fn get_settings(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let settings = state.get_settings();
    Json(settings.as_ref()).into_response()
}


const REMOTE_CONFIG_IMPORT_MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
pub struct RemoteConfigImportFetchRequest {
    pub url: String,
}

/// Fetch a remote Subgate rule-config transfer file for the bulk import dialog.
/// The response body is parsed by the front-end so the import preview stays the
/// single source of truth for the accepted format.
pub async fn fetch_remote_config_import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RemoteConfigImportFetchRequest>,
) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let raw = body.url.trim();
    if raw.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "请填写规则配置导入地址");
    }
    let url = match state.outbound.validate_target(raw) {
        Ok(url) => url,
        Err(err) => return err_response(StatusCode::BAD_REQUEST, err.message()),
    };
    if let Err(err) = state.outbound.check_resolved(&url).await {
        return err_response(StatusCode::BAD_REQUEST, err.message());
    }
    let request = match state.outbound.get(&url) {
        Ok(request) => request,
        Err(err) => return err_response(StatusCode::BAD_REQUEST, err.message()),
    };
    let response = match request
        .timeout(Duration::from_secs(10))
        .header(header::ACCEPT, "application/json")
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => {
            let message = if err.is_timeout() {
                "规则配置导入地址请求超时"
            } else if err.is_connect() {
                "无法连接规则配置导入地址"
            } else {
                "读取规则配置导入地址失败"
            };
            return err_response(StatusCode::BAD_REQUEST, message);
        }
    };
    if !response.status().is_success() {
        return err_response(
            StatusCode::BAD_REQUEST,
            &format!(
                "规则配置导入地址返回 HTTP {}",
                response.status().as_u16()
            ),
        );
    }
    if response
        .content_length()
        .is_some_and(|length| length as usize > REMOTE_CONFIG_IMPORT_MAX_BYTES)
    {
        return err_response(StatusCode::BAD_REQUEST, "规则配置导入内容超过 4 MB");
    }
    let bytes = match response.bytes().await {
        Ok(bytes) => bytes,
        Err(_) => return err_response(StatusCode::BAD_REQUEST, "读取规则配置导入内容失败"),
    };
    if bytes.len() > REMOTE_CONFIG_IMPORT_MAX_BYTES {
        return err_response(StatusCode::BAD_REQUEST, "规则配置导入内容超过 4 MB");
    }
    Json(json!({ "text": String::from_utf8_lossy(&bytes) })).into_response()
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
    body.sub_id_rate_limit_max = body.sub_id_rate_limit_max.clamp(1, 100_000);
    body.sub_id_rate_limit_window_sec = body.sub_id_rate_limit_window_sec.clamp(1, 3600);
    body.short_link_default_ttl_days = body
        .short_link_default_ttl_days
        .clamp(1, SHORT_LINK_MAX_TTL_DAYS);
    body.short_link_create_per_minute = body.short_link_create_per_minute.clamp(1, 1_000);
    body.agg_default_refresh_minutes = body
        .agg_default_refresh_minutes
        .clamp(MIN_AGG_REFRESH_MINUTES, MAX_AGG_REFRESH_MINUTES);
    match normalize_public_base_url(&body.short_link_public_base_url) {
        Ok(url) => body.short_link_public_base_url = url,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    match normalize_public_base_url(&body.node_mask_public_base_url) {
        Ok(url) => body.node_mask_public_base_url = url,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    if body.node_mask_enabled && body.node_mask_public_base_url.trim().is_empty() {
        return err_response(
            StatusCode::BAD_REQUEST,
            "启用节点脱敏前请填写后端可访问的公开基础地址",
        );
    }
    body.version_provider = sanitize_version_provider(&body.version_provider);
    body.brand_name = sanitize_brand_name(&body.brand_name);
    body.default_subscription_name =
        match crate::naming::validate_template(&body.default_subscription_name) {
            Ok(template) => template,
            Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
        };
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
    body.proxy_mode = match crate::net_proxy::normalize_proxy_mode(&body.proxy_mode) {
        Ok(mode) => mode,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    match crate::net_proxy::normalize_proxy_settings(
        &body.proxy_mode,
        &body.proxy_url,
        &body.proxy_bypass,
    ) {
        Ok((url, bypass)) => {
            body.proxy_url = url;
            body.proxy_bypass = bypass;
        }
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    match normalize_public_base_url(&body.public_base_url) {
        Ok(url) => body.public_base_url = url,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    }
    body.builtin_fetch_mode = match crate::builtin_rules::normalize_fetch_mode(&body.builtin_fetch_mode) {
        Ok(mode) => mode,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.region_policy_conflict = match body.region_policy_conflict.trim().to_ascii_lowercase().as_str() {
        "geo_first" => "geo_first".into(),
        "name_first" | "" => "name_first".into(),
        _ => return err_response(StatusCode::BAD_REQUEST, "地区识别冲突策略无效（支持 name_first / geo_first）"),
    };
    body.region_priority = match crate::regions::normalize_priority_codes(std::mem::take(&mut body.region_priority)) {
        Ok(codes) => codes,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.rule_postprocess = match crate::region_policy::normalize_rule_postprocess(std::mem::take(&mut body.rule_postprocess)) {
        Ok(profile) => profile,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.dynamic_rules = match crate::rule_center::normalize_dynamic_rules(std::mem::take(&mut body.dynamic_rules)) {
        Ok(rules) => rules,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.remote_configs = match crate::models::normalize_remote_configs_with_rules(
        std::mem::take(&mut body.remote_configs),
        &body.dynamic_rules,
    ) {
        Ok(items) => items,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.remote_config_tag_palette = match normalize_remote_config_tag_palette(std::mem::take(
        &mut body.remote_config_tag_palette,
    )) {
        Ok(colors) => colors,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    body.announcements = match crate::models::normalize_announcements(std::mem::take(
        &mut body.announcements,
    )) {
        Ok(items) => items,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };
    if !body.mask_subscription_urls && !crate::star_gate::is_verified(&state, &headers) {
        return err_response(
            StatusCode::FORBIDDEN,
            "关闭订阅地址脱敏需要先完成 GitHub Star 验证",
        );
    }
    body.star_gate = match crate::star_gate::normalize_star_gate(std::mem::take(&mut body.star_gate))
    {
        Ok(gate) => gate,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
    };

    if let Err(e) = state.db.save_settings(&body) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.set_settings(body.clone());
    state.cache.purge();
    audit(
        &state,
        Some(&headers),
        "",
        "settings.update",
        "guard settings",
        &format!(
            "rateLimit={} autoBan={} subIdRateLimit={} trustProxy={} shortLinks={} shortLinkTtlDays={} publicPage={} publicConvert={} publicAgg={} remoteConfigs={} announcements={} nodeMask={} nodeMaskBase={} proxyMode={}",
            body.rate_limit_enabled,
            body.auto_ban_enabled,
            body.sub_id_rate_limit_enabled,
            body.trust_proxy,
            body.short_link_enabled,
            body.short_link_default_ttl_days,
            body.public_page_enabled,
            body.public_convert_enabled,
            body.public_aggregation_enabled,
            body.remote_configs.len(),
            body.announcements.len(),
            body.node_mask_enabled,
            !body.node_mask_public_base_url.is_empty(),
            body.proxy_mode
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

// ---------------------------------------------------------------------------
// Multi-backend pool admin API
// ---------------------------------------------------------------------------

fn parse_backend_adapter(raw: Option<&str>) -> Result<BackendAdapterKind, String> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(BackendAdapterKind::DEFAULT),
        Some(value) => BackendAdapterKind::parse(value)
            .ok_or_else(|| "不支持的后端适配器类型".to_string()),
    }
}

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
    let store = state.db.secure_store();
    let backends = records
        .into_iter()
        .map(|r| Backend::from_record_with_store(r, state.config.secret_key.as_deref(), Some(&store)))
        .collect();
    let routing = state.pool.routing();
    state.pool.reload(backends, routing.as_ref().clone());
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
    let adapter = match parse_backend_adapter(body.adapter.as_deref()) {
        Ok(adapter) => adapter,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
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
    let encrypted = state.encrypt_secret(&token_plain);
    let weight = body.weight.unwrap_or(1).clamp(1, 100);
    let enabled = body.enabled.unwrap_or(true);
    let drain = body.drain.unwrap_or(false);
    let timeout_ms = body
        .timeout_ms
        .and_then(|v| if v == 0 { None } else { Some(v.clamp(100, 120_000)) });
    let tags = body.tags.unwrap_or_default().trim().chars().take(200).collect::<String>();

    let record = match state.db.insert_backend_with_adapter(
        &name,
        &url,
        &encrypted,
        weight,
        enabled,
        drain,
        timeout_ms,
        &tags,
        "manual",
        adapter.as_str(),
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
    if let Some(raw_adapter) = body.adapter.as_deref() {
        match parse_backend_adapter(Some(raw_adapter)) {
            Ok(adapter) => record.adapter = adapter.as_str().to_string(),
            Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(token) = body.token {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            record.token.clear();
        } else {
            record.token = state.encrypt_secret(trimmed);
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
                let mut next = routing.as_ref().clone();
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
    let http = state.http.current();
    let outcome = probe_backend(&http, &backend).await;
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

pub async fn get_routing_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    let routing = state.pool.routing();
    Json(routing.as_ref()).into_response()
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
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    let db = state.db.clone();
    match tokio::task::spawn_blocking(move || db.list_subscriptions(hours, limit)).await {
        Ok(Ok(mut items)) => {
            if masked {
                for item in &mut items {
                    mask_subscription_insight(item);
                }
            }
            Json(items).into_response()
        }
        Ok(Err(e)) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        Err(_) => err_response(StatusCode::INTERNAL_SERVER_ERROR, "订阅统计查询失败"),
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
                "adapter": b.adapter_kind.as_str(),
            });
            if include_secrets && !b.token.is_empty() {
                obj["token"] = json!(b.token);
            }
            obj
        })
        .collect();
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    let mut blacklist = state.db.list_blacklist(None, true).unwrap_or_default();
    if masked {
        for item in &mut blacklist {
            mask_blacklist_entry(item);
        }
    }
    let mut settings_value =
        serde_json::to_value(state.get_settings().as_ref()).unwrap_or_else(|_| json!({}));
    if !include_secrets
        && let Some(obj) = settings_value.as_object_mut()
        && let Some(raw) = obj.get("proxyUrl").and_then(serde_json::Value::as_str)
    {
        let redacted = crate::net_proxy::redact_proxy_credentials(raw);
        obj.insert("proxyUrl".into(), json!(redacted));
    }
    let mut payload = json!({
        "version": 1,
        "exportedAt": now_ms(),
        "includeSecrets": include_secrets,
        "backends": backends,
        "routing": state.pool.routing().as_ref(),
        "settings": settings_value,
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
                .map(|t| state.encrypt_secret(t));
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
            let adapter = o
                .get("adapter")
                .and_then(|v| v.as_str())
                .and_then(BackendAdapterKind::parse)
                .unwrap_or(BackendAdapterKind::Subconverter)
                .as_str()
                .to_string();
            list.push(ConfigImportBackend {
                name,
                url,
                token,
                weight,
                enabled,
                drain,
                timeout_ms,
                tags,
                adapter,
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
                settings.sub_id_rate_limit_max = settings.sub_id_rate_limit_max.clamp(1, 100_000);
                settings.sub_id_rate_limit_window_sec =
                    settings.sub_id_rate_limit_window_sec.clamp(1, 3600);
                settings.short_link_default_ttl_days = settings
                    .short_link_default_ttl_days
                    .clamp(1, SHORT_LINK_MAX_TTL_DAYS);
                settings.short_link_create_per_minute =
                    settings.short_link_create_per_minute.clamp(1, 1_000);
                settings.agg_default_refresh_minutes = settings
                    .agg_default_refresh_minutes
                    .clamp(MIN_AGG_REFRESH_MINUTES, MAX_AGG_REFRESH_MINUTES);
                match normalize_public_base_url(&settings.short_link_public_base_url) {
                    Ok(url) => settings.short_link_public_base_url = url,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                }
                match normalize_public_base_url(&settings.node_mask_public_base_url) {
                    Ok(url) => settings.node_mask_public_base_url = url,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                }
                match normalize_public_base_url(&settings.public_base_url) {
                    Ok(url) => settings.public_base_url = url,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                }
                settings.builtin_fetch_mode =
                    match crate::builtin_rules::normalize_fetch_mode(&settings.builtin_fetch_mode) {
                        Ok(mode) => mode,
                        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                    };
                settings.region_policy_conflict =
                    match settings.region_policy_conflict.trim().to_ascii_lowercase().as_str() {
                        "geo_first" => "geo_first".into(),
                        "name_first" | "" => "name_first".into(),
                        _ => {
                            return err_response(
                                StatusCode::BAD_REQUEST,
                                "地区识别冲突策略无效（支持 name_first / geo_first）",
                            );
                        }
                    };
                settings.region_priority = match crate::regions::normalize_priority_codes(
                    std::mem::take(&mut settings.region_priority),
                ) {
                    Ok(codes) => codes,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                settings.rule_postprocess =
                    match crate::region_policy::normalize_rule_postprocess(std::mem::take(
                        &mut settings.rule_postprocess,
                    )) {
                        Ok(profile) => profile,
                        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                    };
                settings.version_provider = sanitize_version_provider(&settings.version_provider);
                settings.brand_name = sanitize_brand_name(&settings.brand_name);
                settings.default_subscription_name =
                    match crate::naming::validate_template(&settings.default_subscription_name) {
                        Ok(template) => template,
                        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                    };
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
                settings.proxy_mode =
                    match crate::net_proxy::normalize_proxy_mode(&settings.proxy_mode) {
                        Ok(mode) => mode,
                        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                    };
                match crate::net_proxy::normalize_proxy_settings(
                    &settings.proxy_mode,
                    &settings.proxy_url,
                    &settings.proxy_bypass,
                ) {
                    Ok((url, bypass)) => {
                        settings.proxy_url = url;
                        settings.proxy_bypass = bypass;
                    }
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                }
                settings.dynamic_rules =
                    match crate::rule_center::normalize_dynamic_rules(std::mem::take(
                        &mut settings.dynamic_rules,
                    )) {
                        Ok(rules) => rules,
                        Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                    };
                settings.remote_configs = match crate::models::normalize_remote_configs_with_rules(
                    std::mem::take(&mut settings.remote_configs),
                    &settings.dynamic_rules,
                ) {
                    Ok(items) => items,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                settings.remote_config_tag_palette = match normalize_remote_config_tag_palette(
                    std::mem::take(&mut settings.remote_config_tag_palette),
                ) {
                    Ok(colors) => colors,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                settings.announcements = match crate::models::normalize_announcements(
                    std::mem::take(&mut settings.announcements),
                ) {
                    Ok(items) => items,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                if !settings.mask_subscription_urls
                    && !crate::star_gate::is_verified(&state, &headers)
                {
                    // 未完成 Star 验证时导入普通配置不得绕过强制脱敏。
                    settings.mask_subscription_urls = true;
                }
                settings.star_gate = match crate::star_gate::normalize_star_gate(
                    std::mem::take(&mut settings.star_gate),
                ) {
                    Ok(gate) => gate,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                settings.node_mask_public_base_url = match normalize_public_base_url(
                    &settings.node_mask_public_base_url,
                ) {
                    Ok(url) => url,
                    Err(msg) => return err_response(StatusCode::BAD_REQUEST, &msg),
                };
                if settings.node_mask_enabled && settings.node_mask_public_base_url.trim().is_empty() {
                    return err_response(
                        StatusCode::BAD_REQUEST,
                        "启用节点脱敏前请填写后端可访问的公开基础地址",
                    );
                }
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
            if matches!(
                input.rule_type,
                crate::models::BlacklistType::Url | crate::models::BlacklistType::SubId
            ) {
                let trimmed = input.pattern.trim();
                // 跳过未解锁状态下导出的脱敏黑名单条目，防止写回损坏规则。
                if crate::secure_store::is_masked_url(trimmed)
                    || trimmed == crate::secure_store::HIDDEN_URL
                {
                    continue;
                }
            }
            entries.push(input);
        }
        Some(entries)
    } else {
        None
    };

    let alerts = if let Some(value) = obj.get("alerts").filter(|v| !v.is_null()) {
        match serde_json::from_value::<AlertSettings>(value.clone()) {
            Ok(settings) => {
                let settings = settings.normalized();
                match settings.validate_with_policy(state.outbound.policy()) {
                    Ok(()) => Some(settings),
                    Err(msg) => {
                        return err_response(
                            StatusCode::BAD_REQUEST,
                            &format!("alerts 配置无效：{msg}"),
                        );
                    }
                }
            }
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
    let cooldown_sec = body.cooldown_sec.unwrap_or(current.cooldown_sec);
    let settings = AlertSettings {
        webhook_url,
        cooldown_sec,
    }
    .normalized();
    if let Err(message) = settings.validate_with_policy(state.outbound.policy()) {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    let enabled = settings.is_enabled();
    let cooldown_sec = settings.cooldown_sec;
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
        &format!("enabled={enabled} cooldownSec={cooldown_sec}"),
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
    let _ = writeln!(
        out,
        "subgate_region_policy_applied_total {}",
        m.region_policy_applied_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_policy_errors_total {}",
        m.region_policy_errors_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_policy_groups_created_total {}",
        m.region_policy_groups_created_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_policy_conflicts_total {}",
        m.region_policy_conflicts_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_policy_unmatched_total {}",
        m.region_policy_unmatched_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_geo_lookups_total {}",
        m.region_geo_lookups_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_geo_cache_hits_total {}",
        m.region_geo_cache_hits_total.load(Ordering::Relaxed)
    );
    let _ = writeln!(
        out,
        "subgate_region_geo_timeouts_total {}",
        m.region_geo_timeouts_total.load(Ordering::Relaxed)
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

#[cfg(test)]
mod tests {
    use super::{metrics_label, parse_echo_ip, sanitize_brand_icon, sanitize_brand_name};

    #[test]
    fn proxy_echo_ip_parses_trace_and_plain_text() {
        assert_eq!(
            parse_echo_ip("cloudflare", "fl=1\nip=203.0.113.7\nts=1\n").as_deref(),
            Some("203.0.113.7")
        );
        assert_eq!(
            parse_echo_ip("ipify", " 198.51.100.9 \n").as_deref(),
            Some("198.51.100.9")
        );
        assert!(parse_echo_ip("ipify", "not-an-ip").is_none());
        assert!(parse_echo_ip("cloudflare", "fl=1\n").is_none());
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
