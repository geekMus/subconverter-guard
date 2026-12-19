use std::convert::Infallible;
use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::app::AppState;
use crate::db::{now_ms, LogQueryFilter};
use crate::guard::validate_blacklist_pattern;
use crate::ip::resolve_client_ip;
use crate::models::{
    AuthState, BackendAction, BlacklistInput, BlacklistPatch, RequestLogRecord, RuntimeSettings,
};
use crate::parser::compile_sub_id_regex;
use crate::proxy::{execute_backend_action, fetch_backend_status};

const SESSION_COOKIE: &str = "sg_session";

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn ct_eq(a: &str, b: &str) -> bool {
    let ha = Sha256::digest(a.as_bytes());
    let hb = Sha256::digest(b.as_bytes());
    ha.ct_eq(&hb).into()
}

fn get_cookie(headers: &HeaderMap, key: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn auth_state(headers: &HeaderMap, state: &AppState) -> AuthState {
    if !state.config.admin_auth_required {
        return AuthState {
            authenticated: true,
            auth_required: false,
            expires_at: None,
        };
    }

    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(token) = auth.strip_prefix("Bearer ")
        && ct_eq(token.trim(), &state.config.admin_token)
    {
        return AuthState {
            authenticated: true,
            auth_required: true,
            expires_at: None,
        };
    }

    if let Some(cookie) = get_cookie(headers, SESSION_COOKIE) {
        let hash = sha256_hex(&cookie);
        if let Ok(Some(expires_at)) = state.db.get_session(&hash) {
            return AuthState {
                authenticated: true,
                auth_required: true,
                expires_at: Some(expires_at),
            };
        }
    }

    AuthState {
        authenticated: false,
        auth_required: true,
        expires_at: None,
    }
}

fn err_response(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

fn require_auth(headers: &HeaderMap, state: &AppState) -> Option<Response> {
    if auth_state(headers, state).authenticated {
        None
    } else {
        Some(err_response(StatusCode::UNAUTHORIZED, "Unauthorized"))
    }
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    Json(auth_state(&headers, &state)).into_response()
}

#[derive(Deserialize)]
pub struct LoginBody {
    pub token: Option<String>,
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Response {
    if !state.config.admin_auth_required {
        return Json(AuthState {
            authenticated: true,
            auth_required: false,
            expires_at: None,
        })
        .into_response();
    }

    let token = body.token.unwrap_or_default();
    if token.trim().is_empty() || !ct_eq(token.trim(), &state.config.admin_token) {
        return err_response(StatusCode::UNAUTHORIZED, "管理密码错误");
    }

    let mut raw_bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut raw_bytes);
    let raw_session = hex::encode(raw_bytes);
    let expires_at = now_ms() + state.config.session_ttl_hours * 3_600_000;
    let client_ip = resolve_client_ip(
        &headers,
        Some(addr.ip()),
        state.config.trust_proxy,
        &state.config.trusted_proxies,
    );
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let _ = state
        .db
        .create_session(&sha256_hex(&raw_session), expires_at, &client_ip, ua);

    let max_age = state.config.session_ttl_hours * 3600;
    let is_https = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false);
    let cookie = format!(
        "{SESSION_COOKIE}={raw_session}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{}",
        if is_https { "; Secure" } else { "" }
    );

    let mut resp = Json(AuthState {
        authenticated: true,
        auth_required: true,
        expires_at: Some(expires_at),
    })
    .into_response();
    if let Ok(hv) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, hv);
    }
    resp
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(cookie) = get_cookie(&headers, SESSION_COOKIE) {
        state.db.delete_session(&sha256_hex(&cookie));
    }
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("sg_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"),
    );
    resp
}

#[derive(Deserialize)]
pub struct StatsQuery {
    pub hours: Option<i64>,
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
    // Send an initial comment so proxies (e.g. Vite dev proxy) flush SSE headers
    // immediately and the browser fires `open` without waiting for the first log.
    let stream = tokio_stream::once(Ok::<Event, Infallible>(
        Event::default().comment("connected"),
    ))
    .chain(BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(log) => {
            let data = serde_json::to_string(&log).ok()?;
            Some(Ok::<Event, Infallible>(Event::default().event("log").data(data)))
        }
        Err(_) => None,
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
    let res = match q.older_than_days {
        Some(days) if days >= 0 => state.db.prune_logs_older_than_days(days),
        Some(_) => return err_response(StatusCode::BAD_REQUEST, "olderThanDays 参数无效"),
        None => state.db.clear_all_logs(),
    };
    match res {
        Ok(deleted) => Json(json!({ "deleted": deleted })).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn csv_cell(val: &str) -> String {
    if val.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", val.replace('"', "\"\""))
    } else {
        val.to_string()
    }
}

fn logs_to_csv(items: &[RequestLogRecord]) -> String {
    let mut out = String::from(
        "id,time,client_ip,action,status_code,target,sub_ids,sub_domains,sub_urls,latency_ms,response_bytes,matched_rule_type,matched_rule_value,user_agent,error_message\n",
    );
    for item in items {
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
            item.error_message.clone().unwrap_or_default(),
        ];
        let line: Vec<String> = fields.iter().map(|s| csv_cell(s)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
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
    let base_filter = q.into_filter(200);
    let mut all_items = Vec::new();
    for p in 1..=25 {
        let res = match state.db.query_logs(&clone_filter(&base_filter, p, 200)) {
            Ok(r) => r,
            Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        };
        let fetched = res.items.len();
        all_items.extend(res.items);
        if fetched < 200 || all_items.len() as i64 >= res.total {
            break;
        }
    }

    if format == "csv" {
        return (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"subconverter-guard-logs.csv\"",
                ),
            ],
            logs_to_csv(&all_items),
        )
            .into_response();
    }

    let body = serde_json::to_string_pretty(&all_items).unwrap_or_else(|_| "[]".into());
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"subconverter-guard-logs.json\"",
            ),
        ],
        body,
    )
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
    body.sub_id_regex = body.sub_id_regex.trim().to_string();
    if !body.sub_id_regex.is_empty() && compile_sub_id_regex(&body.sub_id_regex).is_none() {
        return err_response(StatusCode::BAD_REQUEST, "订阅 ID 正则表达式语法无效");
    }
    body.rate_limit_max = body.rate_limit_max.clamp(1, 100_000);
    body.rate_limit_window_sec = body.rate_limit_window_sec.clamp(1, 3600);
    body.auto_ban_threshold = body.auto_ban_threshold.clamp(5, 100_000);
    body.auto_ban_duration_min = body.auto_ban_duration_min.clamp(1, 60 * 24 * 365);
    body.log_retention_days = body.log_retention_days.clamp(1, 3650);
    body.sub_id_params = body
        .sub_id_params
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if let Err(e) = state.db.save_settings(&body) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string());
    }
    state.set_settings(body.clone());
    Json(body).into_response()
}

pub async fn backend_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = require_auth(&headers, &state) {
        return r;
    }
    Json(fetch_backend_status(&state.http, &state.config).await).into_response()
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
    let (ok, status, resp_body) = execute_backend_action(&state.http, &state.config, body.action).await;
    let code = if ok {
        StatusCode::OK
    } else {
        StatusCode::BAD_GATEWAY
    };
    (code, Json(json!({ "ok": ok, "status": status, "body": resp_body }))).into_response()
}
