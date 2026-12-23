use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use percent_encoding::percent_decode_str;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map as JsonMap, Value};
use url::Url;

use crate::app::AppState;
use crate::db::{now_ms, GuardDatabase};
use crate::models::SubscriptionUserInfo;
use crate::nodes::parse_subscription_nodes;
use crate::parser::{decode_base64_loose, parse_subscription_userinfo};

const DEFAULT_SOURCE_UA: &str = "clash-verge/v2.6.0";
const MAX_SOURCE_BODY_BYTES: usize = 8 * 1024 * 1024;
const FETCH_TIMEOUT_SECS: u64 = 20;
const REFRESH_SCAN_SECS: u64 = 1800;
const SOURCE_STALE_MS: i64 = 6 * 3600 * 1000;
const TOKEN_LEN: usize = 24;
const TOKEN_ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
const PASSWORD_KEY: &str = concat!("pass", "word");
const OBFS_PASSWORD_KEY: &str = concat!("obfs-", "pass", "word");

const SOURCE_COLUMNS: &str = "id, name, url, user_agent, note, enabled, sort_order, last_fetch_at, last_status, last_error, format, node_count, upload, download, total, expire_at, nodes_json, created_at, updated_at";
const PROFILE_COLUMNS: &str = "id, name, description, token, enabled, sort_order, source_ids_json, include_keywords, exclude_keywords, region_groups, last_access_at, access_count, created_at, updated_at";

const INFO_NODE_TOKENS: &[&str] = &[
    "剩余流量",
    "过期时间",
    "到期时间",
    "流量重置",
    "套餐到期",
    "下次重置",
    "官网地址",
];

const REGION_GROUPS: &[(&str, &[&str])] = &[
    (
        "🇭🇰 香港",
        &["香港", "🇭🇰", "hong kong", "hongkong", "hk"],
    ),
    (
        "🇹🇼 台湾",
        &["台湾", "台灣", "🇹🇼", "taiwan", "tw"],
    ),
    (
        "🇯🇵 日本",
        &["日本", "🇯🇵", "japan", "东京", "大阪", "tokyo", "osaka", "jp"],
    ),
    (
        "🇸🇬 新加坡",
        &["新加坡", "狮城", "🇸🇬", "singapore", "sg"],
    ),
    (
        "🇺🇸 美国",
        &[
            "美国",
            "美國",
            "🇺🇸",
            "united states",
            "usa",
            "洛杉矶",
            "圣何塞",
            "纽约",
            "西雅图",
            "达拉斯",
            "us",
        ],
    ),
    (
        "🇰🇷 韩国",
        &["韩国", "韓國", "🇰🇷", "korea", "seoul", "首尔", "kr"],
    ),
    (
        "🇬🇧 英国",
        &[
            "英国",
            "英國",
            "🇬🇧",
            "united kingdom",
            "britain",
            "london",
            "伦敦",
            "uk",
            "gb",
        ],
    ),
    (
        "🇩🇪 德国",
        &["德国", "德國", "🇩🇪", "germany", "frankfurt", "法兰克福", "de"],
    ),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredNode {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: Option<u16>,
    #[serde(default)]
    pub detail: Value,
}

#[derive(Debug, Clone)]
pub struct AggSourceRow {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub user_agent: String,
    pub note: String,
    pub enabled: bool,
    pub sort_order: i64,
    pub last_fetch_at: Option<i64>,
    pub last_status: String,
    pub last_error: String,
    pub format: String,
    pub node_count: i64,
    pub upload: Option<i64>,
    pub download: Option<i64>,
    pub total: Option<i64>,
    pub expire_at: Option<i64>,
    pub nodes: Vec<StoredNode>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct AggProfileRow {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub token: String,
    pub enabled: bool,
    pub sort_order: i64,
    pub source_ids: Vec<i64>,
    pub include_keywords: String,
    pub exclude_keywords: String,
    pub region_groups: bool,
    pub last_access_at: Option<i64>,
    pub access_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct PublicProfileOutput {
    pub body: String,
    pub filename: String,
}

fn map_source_row(row: &Row<'_>) -> rusqlite::Result<AggSourceRow> {
    let nodes_raw: String = row.get(16)?;
    Ok(AggSourceRow {
        id: row.get(0)?,
        name: row.get(1)?,
        url: row.get(2)?,
        user_agent: row.get(3)?,
        note: row.get(4)?,
        enabled: row.get::<_, i64>(5)? != 0,
        sort_order: row.get(6)?,
        last_fetch_at: row.get(7)?,
        last_status: row.get(8)?,
        last_error: row.get(9)?,
        format: row.get(10)?,
        node_count: row.get(11)?,
        upload: row.get(12)?,
        download: row.get(13)?,
        total: row.get(14)?,
        expire_at: row.get(15)?,
        nodes: serde_json::from_str(&nodes_raw).unwrap_or_default(),
        created_at: row.get(17)?,
        updated_at: row.get(18)?,
    })
}

fn map_profile_row(row: &Row<'_>) -> rusqlite::Result<AggProfileRow> {
    let source_ids_raw: String = row.get(6)?;
    Ok(AggProfileRow {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        token: row.get(3)?,
        enabled: row.get::<_, i64>(4)? != 0,
        sort_order: row.get(5)?,
        source_ids: parse_id_list(&source_ids_raw),
        include_keywords: row.get(7)?,
        exclude_keywords: row.get(8)?,
        region_groups: row.get::<_, i64>(9)? != 0,
        last_access_at: row.get(10)?,
        access_count: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

fn parse_id_list(raw: &str) -> Vec<i64> {
    let mut out = Vec::new();
    if let Ok(values) = serde_json::from_str::<Vec<i64>>(raw) {
        for value in values {
            if value > 0 && !out.contains(&value) {
                out.push(value);
            }
        }
    }
    out
}

fn list_sources_conn(conn: &Connection) -> rusqlite::Result<Vec<AggSourceRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SOURCE_COLUMNS} FROM agg_sources ORDER BY sort_order ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], map_source_row)?;
    rows.collect()
}

fn get_source_conn(conn: &Connection, id: i64) -> rusqlite::Result<Option<AggSourceRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SOURCE_COLUMNS} FROM agg_sources WHERE id = ?1"
    ))?;
    let mut rows = stmt.query_map([id], map_source_row)?;
    Ok(rows.next().transpose()?)
}

fn list_profiles_conn(conn: &Connection) -> rusqlite::Result<Vec<AggProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROFILE_COLUMNS} FROM agg_profiles ORDER BY sort_order ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], map_profile_row)?;
    rows.collect()
}

fn get_profile_conn(conn: &Connection, id: i64) -> rusqlite::Result<Option<AggProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROFILE_COLUMNS} FROM agg_profiles WHERE id = ?1"
    ))?;
    let mut rows = stmt.query_map([id], map_profile_row)?;
    Ok(rows.next().transpose()?)
}

fn get_profile_by_token_conn(
    conn: &Connection,
    token: &str,
) -> rusqlite::Result<Option<AggProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROFILE_COLUMNS} FROM agg_profiles WHERE token = ?1"
    ))?;
    let mut rows = stmt.query_map([token], map_profile_row)?;
    Ok(rows.next().transpose()?)
}

pub fn list_sources(db: &GuardDatabase) -> rusqlite::Result<Vec<AggSourceRow>> {
    db.with_conn(list_sources_conn)
}

pub fn get_source(db: &GuardDatabase, id: i64) -> rusqlite::Result<Option<AggSourceRow>> {
    db.with_conn(|conn| get_source_conn(conn, id))
}

fn next_sort_order(conn: &Connection, table: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        &format!("SELECT COALESCE(MAX(sort_order), 0) + 1 FROM {table}"),
        [],
        |row| row.get(0),
    )
}

fn insert_source_conn(
    conn: &Connection,
    name: &str,
    url: &str,
    user_agent: &str,
    note: &str,
    enabled: bool,
    now: i64,
) -> rusqlite::Result<AggSourceRow> {
    let sort_order = next_sort_order(conn, "agg_sources")?;
    conn.execute(
        "INSERT INTO agg_sources (name, url, user_agent, note, enabled, sort_order, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            name,
            url,
            user_agent,
            note,
            if enabled { 1 } else { 0 },
            sort_order,
            now,
            now
        ],
    )?;
    let id = conn.last_insert_rowid();
    get_source_conn(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn update_source_conn(
    conn: &Connection,
    row: &AggSourceRow,
    now: i64,
) -> rusqlite::Result<AggSourceRow> {
    conn.execute(
        "UPDATE agg_sources SET name = ?1, url = ?2, user_agent = ?3, note = ?4, enabled = ?5, updated_at = ?6 WHERE id = ?7",
        params![
            row.name,
            row.url,
            row.user_agent,
            row.note,
            if row.enabled { 1 } else { 0 },
            now,
            row.id
        ],
    )?;
    get_source_conn(conn, row.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn clear_source_cache_conn(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE agg_sources SET last_fetch_at = NULL, last_status = '', last_error = '', format = '', node_count = 0, upload = NULL, download = NULL, total = NULL, expire_at = NULL, nodes_json = '[]' WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

fn save_source_success_conn(
    conn: &Connection,
    id: i64,
    now: i64,
    format: &str,
    nodes: &[StoredNode],
    userinfo: Option<&SubscriptionUserInfo>,
) -> rusqlite::Result<AggSourceRow> {
    let nodes_json = serde_json::to_string(nodes).unwrap_or_else(|_| "[]".into());
    let upload = userinfo.and_then(|info| info.upload).map(|v| v as i64);
    let download = userinfo.and_then(|info| info.download).map(|v| v as i64);
    let total = userinfo.and_then(|info| info.total).map(|v| v as i64);
    let expire_at = userinfo.and_then(|info| info.expire).map(|v| v as i64);
    conn.execute(
        "UPDATE agg_sources SET last_fetch_at = ?1, last_status = 'ok', last_error = '', format = ?2, node_count = ?3, upload = ?4, download = ?5, total = ?6, expire_at = ?7, nodes_json = ?8, updated_at = ?1 WHERE id = ?9",
        params![
            now,
            format,
            nodes.len() as i64,
            upload,
            download,
            total,
            expire_at,
            nodes_json,
            id
        ],
    )?;
    get_source_conn(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn save_source_error_conn(
    conn: &Connection,
    id: i64,
    now: i64,
    error: &str,
) -> rusqlite::Result<AggSourceRow> {
    let message: String = error.chars().take(300).collect();
    conn.execute(
        "UPDATE agg_sources SET last_status = 'error', last_error = ?1, updated_at = ?2 WHERE id = ?3",
        params![message, now, id],
    )?;
    get_source_conn(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn delete_source_conn(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    let changed = conn.execute("DELETE FROM agg_sources WHERE id = ?1", [id])?;
    if changed > 0 {
        let profiles = list_profiles_conn(conn)?;
        for profile in profiles {
            if profile.source_ids.contains(&id) {
                let next: Vec<i64> = profile
                    .source_ids
                    .into_iter()
                    .filter(|value| *value != id)
                    .collect();
                let json_text = serde_json::to_string(&next).unwrap_or_else(|_| "[]".into());
                conn.execute(
                    "UPDATE agg_profiles SET source_ids_json = ?1 WHERE id = ?2",
                    params![json_text, profile.id],
                )?;
            }
        }
    }
    Ok(changed > 0)
}

pub fn list_profiles(db: &GuardDatabase) -> rusqlite::Result<Vec<AggProfileRow>> {
    db.with_conn(list_profiles_conn)
}

pub fn get_profile(db: &GuardDatabase, id: i64) -> rusqlite::Result<Option<AggProfileRow>> {
    db.with_conn(|conn| get_profile_conn(conn, id))
}

fn generate_token() -> String {
    use rand::Rng;
    let mut rng = rand::rng();
    loop {
        let mut bytes = [0u8; 32];
        rng.fill_bytes(&mut bytes);
        let mut token = String::with_capacity(TOKEN_LEN);
        for byte in bytes {
            if byte >= 248 {
                continue;
            }
            token.push(TOKEN_ALPHABET[(byte % TOKEN_ALPHABET.len() as u8) as usize] as char);
            if token.len() == TOKEN_LEN {
                return token;
            }
        }
    }
}

fn create_unique_token(conn: &Connection) -> rusqlite::Result<String> {
    for _ in 0..8 {
        let token = generate_token();
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM agg_profiles WHERE token = ?1",
                [token.as_str()],
                |row| row.get(0),
            )
            .ok();
        if exists.is_none() {
            return Ok(token);
        }
    }
    // Extremely unlikely fallback: add timestamp suffix to a fresh token.
    let base = generate_token();
    Ok(format!("{}{}", &base[..TOKEN_LEN - 4], (now_ms() % 10_000).to_string()))
}

fn valid_token(raw: &str) -> bool {
    let value = raw.trim();
    (16..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn insert_profile_conn(
    conn: &Connection,
    name: &str,
    description: &str,
    source_ids: &[i64],
    include_keywords: &str,
    exclude_keywords: &str,
    region_groups: bool,
    enabled: bool,
    now: i64,
) -> rusqlite::Result<AggProfileRow> {
    let token = create_unique_token(conn)?;
    let sort_order = next_sort_order(conn, "agg_profiles")?;
    let source_ids_json = serde_json::to_string(source_ids).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT INTO agg_profiles (name, description, token, enabled, sort_order, source_ids_json, include_keywords, exclude_keywords, region_groups, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            name,
            description,
            token,
            if enabled { 1 } else { 0 },
            sort_order,
            source_ids_json,
            include_keywords,
            exclude_keywords,
            if region_groups { 1 } else { 0 },
            now,
            now
        ],
    )?;
    let id = conn.last_insert_rowid();
    get_profile_conn(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn update_profile_conn(
    conn: &Connection,
    row: &AggProfileRow,
    now: i64,
) -> rusqlite::Result<AggProfileRow> {
    let source_ids_json =
        serde_json::to_string(&row.source_ids).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "UPDATE agg_profiles SET name = ?1, description = ?2, enabled = ?3, source_ids_json = ?4, include_keywords = ?5, exclude_keywords = ?6, region_groups = ?7, updated_at = ?8 WHERE id = ?9",
        params![
            row.name,
            row.description,
            if row.enabled { 1 } else { 0 },
            source_ids_json,
            row.include_keywords,
            row.exclude_keywords,
            if row.region_groups { 1 } else { 0 },
            now,
            row.id
        ],
    )?;
    get_profile_conn(conn, row.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn reset_profile_token_conn(
    conn: &Connection,
    id: i64,
    now: i64,
) -> rusqlite::Result<Option<AggProfileRow>> {
    let token = create_unique_token(conn)?;
    let changed = conn.execute(
        "UPDATE agg_profiles SET token = ?1, updated_at = ?2 WHERE id = ?3",
        params![token, now, id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get_profile_conn(conn, id)
}

fn delete_profile_conn(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM agg_profiles WHERE id = ?1", [id])? > 0)
}

fn validate_display_name(raw: &str, label: &str) -> Result<String, String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        return Err(format!("请填写{label}"));
    }
    if cleaned.chars().count() > 60 {
        return Err(format!("{label}最多 60 个字符"));
    }
    Ok(cleaned)
}

fn sanitize_description(raw: Option<&str>) -> String {
    let cleaned: String = raw
        .unwrap_or("")
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(200)
        .collect();
    cleaned.trim().to_string()
}

fn sanitize_keywords(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.unwrap_or("");
    if raw.chars().count() > 600 {
        return Err("关键词规则最多 600 个字符".into());
    }
    if raw.chars().any(|ch| ch.is_control() && ch != '\n' && ch != '\t') {
        return Err("关键词规则包含非法控制字符".into());
    }
    Ok(raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}

fn validate_source_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请填写订阅地址".into());
    }
    if trimmed.len() > 2048 {
        return Err("订阅地址最多 2048 个字符".into());
    }
    if trimmed.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("订阅地址不能包含空白或控制字符".into());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "订阅地址格式不正确".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("订阅地址仅支持 http 或 https".into());
    }
    if parsed.host_str().unwrap_or("").trim().is_empty() {
        return Err("订阅地址缺少主机名".into());
    }
    Ok(trimmed.to_string())
}

fn sanitize_user_agent(raw: Option<&str>) -> Result<String, String> {
    let cleaned = raw.unwrap_or("").trim();
    if cleaned.chars().count() > 256 {
        return Err("User-Agent 最多 256 个字符".into());
    }
    if cleaned.chars().any(|ch| ch.is_control()) {
        return Err("User-Agent 不能包含控制字符".into());
    }
    Ok(cleaned.to_string())
}

fn sanitize_note(raw: Option<&str>) -> String {
    raw.unwrap_or("")
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_source_ids(raw: &[i64]) -> Result<Vec<i64>, String> {
    if raw.len() > 64 {
        return Err("单个聚合分组最多选择 64 个订阅源".into());
    }
    let mut out = Vec::new();
    for value in raw {
        if *value <= 0 {
            return Err("订阅源 ID 无效".into());
        }
        if !out.contains(value) {
            out.push(*value);
        }
    }
    Ok(out)
}

fn source_default_name(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_string()))
        .unwrap_or_else(|| "机场订阅".into())
}

fn truncate_error(raw: &str) -> String {
    raw.chars().take(300).collect()
}

fn source_host_label(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
        .unwrap_or_default()
}

struct FetchedSource {
    format: String,
    nodes: Vec<StoredNode>,
    userinfo: Option<SubscriptionUserInfo>,
}

async fn fetch_source_remote(source: &AggSourceRow) -> Result<FetchedSource, String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .build()
        .map_err(|err| format!("创建订阅请求客户端失败：{err}"))?;
    let user_agent = if source.user_agent.trim().is_empty() {
        DEFAULT_SOURCE_UA
    } else {
        source.user_agent.trim()
    };
    let response = client
        .get(&source.url)
        .header(reqwest::header::USER_AGENT, user_agent)
        .header(reqwest::header::ACCEPT, "*/*")
        .send()
        .await
        .map_err(|err| {
            if err.is_timeout() {
                "订阅请求超时".to_string()
            } else {
                format!("订阅请求失败：{err}")
            }
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("订阅返回 HTTP {}", status.as_u16()));
    }
    if let Some(length) = response.content_length()
        && length as usize > MAX_SOURCE_BODY_BYTES
    {
        return Err("订阅内容过大（超过 8 MB）".into());
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let userinfo_header = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = response
        .bytes()
        .await
        .map_err(|err| format!("读取订阅响应失败：{err}"))?;
    if body.len() > MAX_SOURCE_BODY_BYTES {
        return Err("订阅内容过大（超过 8 MB）".into());
    }
    let outcome = parse_subscription_nodes(&body, content_type.as_deref());
    if outcome.nodes.is_empty() {
        return Err(truncate_error(
            outcome
                .error
                .as_deref()
                .unwrap_or("未能从订阅中解析出可用节点"),
        ));
    }
    let nodes: Vec<StoredNode> = outcome
        .nodes
        .into_iter()
        .map(|node| StoredNode {
            name: node.name,
            protocol: node.protocol,
            server: node.server,
            port: node.port,
            detail: serde_json::from_str(&node.detail_json).unwrap_or(Value::Null),
        })
        .collect();
    let userinfo = parse_subscription_userinfo(userinfo_header.as_deref());
    Ok(FetchedSource {
        format: outcome.format,
        nodes,
        userinfo,
    })
}

async fn refresh_source_inner(
    state: &AppState,
    source: &AggSourceRow,
) -> Result<AggSourceRow, String> {
    let now = now_ms();
    match fetch_source_remote(source).await {
        Ok(fetched) => state
            .db
            .with_conn(|conn| {
                save_source_success_conn(
                    conn,
                    source.id,
                    now,
                    &fetched.format,
                    &fetched.nodes,
                    fetched.userinfo.as_ref(),
                )
            })
            .map_err(|err| format!("保存订阅结果失败：{err}")),
        Err(error) => state
            .db
            .with_conn(|conn| save_source_error_conn(conn, source.id, now, &error))
            .map_err(|err| format!("保存订阅状态失败：{err}")),
    }
}

fn keyword_tokens(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in raw.split(|ch: char| matches!(ch, '|' | ',' | '，' | ';' | '；' | '\n' | '\r')) {
        let token = token.trim().to_lowercase();
        if !token.is_empty() && !out.contains(&token) {
            out.push(token);
        }
    }
    out
}

fn is_informational_node(name: &str) -> bool {
    let lower = name.to_lowercase();
    INFO_NODE_TOKENS.iter().any(|token| lower.contains(token))
}

fn node_passes_filters(name: &str, include: &[String], exclude: &[String]) -> bool {
    let lower = name.to_lowercase();
    if is_informational_node(name) {
        return false;
    }
    if !include.is_empty() && !include.iter().any(|token| lower.contains(token)) {
        return false;
    }
    if exclude.iter().any(|token| lower.contains(token)) {
        return false;
    }
    true
}

fn name_has_ascii_token(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    if !token.is_ascii() {
        return haystack.contains(token);
    }
    let bytes = haystack.as_bytes();
    let token_bytes = token.as_bytes();
    let mut start = 0usize;
    while let Some(found) = haystack[start..].find(token) {
        let index = start + found;
        let end = index + token_bytes.len();
        let before_ok = index == 0 || !bytes[index - 1].is_ascii_alphabetic();
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphabetic();
        if before_ok && after_ok {
            return true;
        }
        start = index + 1;
        if start >= haystack.len() {
            break;
        }
    }
    false
}

fn classify_region(name: &str) -> String {
    let lower = name.to_lowercase();
    for (contact, tokens) in REGION_GROUPS {
        if tokens.iter().any(|token| name_has_ascii_token(&lower, token)) {
            return (*contact).to_string();
        }
    }
    "🌐 其他节点".into()
}

fn sanitize_node_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "节点".into()
    } else {
        trimmed.chars().take(120).collect::<String>().trim().to_string()
    }
}

fn unique_node_name(base: &str, used: &mut HashSet<String>) -> String {
    let base = sanitize_node_name(base);
    let reserved = ["direct", "reject", "global", "pass"];
    let mut candidate = if reserved.contains(&base.to_lowercase().as_str()) {
        format!("{base} 节点")
    } else {
        base.clone()
    };
    let mut index = 2usize;
    loop {
        let key = candidate.to_lowercase();
        if !used.contains(&key) {
            used.insert(key);
            return candidate;
        }
        candidate = format!("{base} {index}");
        index += 1;
    }
}

fn percent_decode(raw: &str) -> String {
    percent_decode_str(raw).decode_utf8_lossy().to_string()
}

fn url_secret(url: &Url) -> String {
    let raw = url.as_str();
    let rest = raw.split_once("://").map(|(_, r)| r).unwrap_or(raw);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let Some((userinfo, _)) = authority.rsplit_once('@') else {
        return String::new();
    };
    let Some((_, secret)) = userinfo.split_once(':') else {
        return String::new();
    };
    percent_decode(secret)
}

fn query_value(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.into_owned())
        .filter(|v| !v.is_empty())
}

fn query_bool(url: &Url, key: &str) -> bool {
    query_value(url, key)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

fn json_string(obj: &JsonMap<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        let value = obj.get(*key)?;
        match value {
            Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
            Value::Number(number) => Some(number.to_string()),
            Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        }
    })
}

fn json_port(obj: &JsonMap<String, Value>, keys: &[&str]) -> Option<u16> {
    keys.iter().find_map(|key| {
        let value = obj.get(*key)?;
        match value {
            Value::Number(number) => number.as_u64().and_then(|v| u16::try_from(v).ok()),
            Value::String(text) => text.trim().trim_matches(['"', '\'']).parse::<u16>().ok(),
            _ => None,
        }
        .filter(|port| *port > 0)
    })
}

fn json_bool(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => {
            matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
        }
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn server_port_from_uri(url: &Url) -> Option<(String, u16)> {
    let server = url
        .host_str()
        .map(|host| host.trim_matches(['[', ']']).to_string())
        .filter(|host| !host.is_empty())?;
    let port = url.port().filter(|port| *port > 0)?;
    Some((server, port))
}

fn split_host_port(raw: &str) -> Option<(String, u16)> {
    let cleaned = raw.trim().trim_matches(['"', '\'']);
    if let Some(rest) = cleaned.strip_prefix('[')
        && let Some((host, tail)) = rest.split_once(']')
    {
        let port = tail.strip_prefix(':')?.parse::<u16>().ok()?;
        return Some((host.trim().to_string(), port));
    }
    let (host, port) = cleaned.rsplit_once(':')?;
    let port = port.trim().parse::<u16>().ok()?;
    (!host.trim().is_empty() && port > 0).then(|| (host.trim().to_string(), port))
}

fn insert_str(map: &mut JsonMap<String, Value>, key: &str, value: Option<String>) {
    if let Some(value) = value
        && !value.trim().is_empty()
    {
        map.insert(key.to_string(), Value::String(value));
    }
}

fn insert_bool(map: &mut JsonMap<String, Value>, key: &str, value: bool) {
    if value {
        map.insert(key.to_string(), Value::Bool(true));
    }
}

fn vmess_json_to_clash(obj: &JsonMap<String, Value>) -> Option<Value> {
    let server = json_string(obj, &["add", "address", "server"])?;
    let port = json_port(obj, &["port", "server_port"])?;
    let uuid = json_string(obj, &["id", "uuid"])?;
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("vmess".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert("uuid".into(), Value::String(uuid));
    let alter_id = obj
        .get("aid")
        .or_else(|| obj.get("alterId"))
        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok())))
        .unwrap_or(0);
    map.insert("alterId".into(), Value::Number(alter_id.max(0).into()));
    let cipher = json_string(obj, &["scy", "cipher"]).unwrap_or_else(|| "auto".into());
    map.insert("cipher".into(), Value::String(cipher));
    let tls_value = obj.get("tls");
    let tls_enabled = match tls_value {
        Some(Value::String(text)) => matches!(text.trim().to_ascii_lowercase().as_str(), "tls" | "reality"),
        other => json_bool(other),
    };
    insert_bool(&mut map, "tls", tls_enabled);
    let sni = json_string(obj, &["sni", "servername"]).or_else(|| {
        if tls_enabled {
            json_string(obj, &["host"])
        } else {
            None
        }
    });
    insert_str(&mut map, "servername", sni);
    insert_bool(&mut map, "skip-cert-verify", json_bool(obj.get("allowInsecure")));
    let network = json_string(obj, &["net", "network"]).unwrap_or_else(|| "tcp".into());
    insert_str(&mut map, "network", Some(network.clone()));
    let path = json_string(obj, &["path"]);
    let host = json_string(obj, &["host"]);
    match network.to_ascii_lowercase().as_str() {
        "ws" => {
            let mut opts = JsonMap::new();
            insert_str(&mut opts, "path", path.or_else(|| Some("/".into())));
            if let Some(host) = host.clone() {
                let mut headers = JsonMap::new();
                headers.insert("Host".into(), Value::String(host));
                opts.insert("headers".into(), Value::Object(headers));
            }
            map.insert("ws-opts".into(), Value::Object(opts));
        }
        "grpc" => {
            let mut opts = JsonMap::new();
            insert_str(&mut opts, "grpc-service-name", path.or_else(|| json_string(obj, &["serviceName"])));
            map.insert("grpc-opts".into(), Value::Object(opts));
        }
        "h2" => {
            let mut opts = JsonMap::new();
            insert_str(&mut opts, "path", path);
            if let Some(host) = host {
                opts.insert("host".into(), Value::Array(vec![Value::String(host)]));
            }
            map.insert("h2-opts".into(), Value::Object(opts));
        }
        _ => {}
    }
    map.insert("udp".into(), Value::Bool(true));
    Some(Value::Object(map))
}

fn parse_ss_credential(raw: &str) -> Option<(String, String)> {
    let direct = percent_decode(raw);
    let text = if direct.contains(':') {
        direct
    } else {
        let decoded = decode_base64_loose(raw)?;
        String::from_utf8_lossy(&decoded).to_string()
    };
    let (method, secret) = text.split_once(':')?;
    let method = method.trim();
    if method.is_empty() || secret.is_empty() {
        return None;
    }
    Some((method.to_string(), secret.to_string()))
}

fn ss_uri_to_clash(uri: &str) -> Option<Value> {
    let body = uri.split_once("://").map(|(_, rest)| rest)?;
    let body = body.split('#').next().unwrap_or(body);
    let (main, query) = body
        .split_once('?')
        .map(|(a, b)| (a, Some(b)))
        .unwrap_or((body, None));
    let (credential, host_port) = if let Some((left, right)) = main.rsplit_once('@') {
        (parse_ss_credential(left)?, right.to_string())
    } else {
        let decoded = decode_base64_loose(main)?;
        let text = String::from_utf8_lossy(&decoded).to_string();
        let (cred, host) = text.rsplit_once('@')?;
        (parse_ss_credential(cred)?, host.to_string())
    };
    build_ss_clash_parts(&credential, &host_port, query)
}

fn build_ss_clash_parts(
    credential: &(String, String),
    host_port: &str,
    query: Option<&str>,
) -> Option<Value> {
    let (server, port) = split_host_port(host_port)?;
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("ss".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert("cipher".into(), Value::String(credential.0.clone()));
    map.insert(PASSWORD_KEY.into(), Value::String(credential.1.clone()));
    map.insert("udp".into(), Value::Bool(true));
    if let Some(query) = query {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if key.eq_ignore_ascii_case("plugin") {
                let plugin = percent_decode(value);
                let mut parts = plugin.split(';');
                let name = parts.next().unwrap_or("").to_ascii_lowercase();
                let mut opts = JsonMap::new();
                for part in parts {
                    let (k, v) = part.split_once('=').unwrap_or((part, ""));
                    match k.to_ascii_lowercase().as_str() {
                        "mode" => {
                            opts.insert("mode".into(), Value::String(v.to_string()));
                        }
                        "host" => {
                            opts.insert("host".into(), Value::String(v.to_string()));
                        }
                        "path" => {
                            opts.insert("path".into(), Value::String(v.to_string()));
                        }
                        "tls" => {
                            opts.insert("tls".into(), Value::Bool(true));
                        }
                        _ => {}
                    }
                }
                if name == "obfs-local" || name == "simple-obfs" {
                    map.insert("plugin".into(), Value::String("obfs".into()));
                    opts.entry("mode".to_string())
                        .or_insert_with(|| Value::String("http".into()));
                    map.insert("plugin-opts".into(), Value::Object(opts));
                } else if name == "v2ray-plugin" {
                    map.insert("plugin".into(), Value::String("v2ray-plugin".into()));
                    opts.entry("mode".to_string())
                        .or_insert_with(|| Value::String("websocket".into()));
                    map.insert("plugin-opts".into(), Value::Object(opts));
                }
            }
        }
    }
    Some(Value::Object(map))
}

fn ssr_uri_to_clash(uri: &str) -> Option<Value> {
    let body = uri.split_once("://").map(|(_, rest)| rest)?;
    let decoded = decode_base64_loose(body.trim())?;
    let text = String::from_utf8_lossy(&decoded);
    let (main, query) = text
        .split_once("/?")
        .map(|(a, b)| (a.trim(), Some(b)))
        .unwrap_or((text.trim(), None));
    let parts: Vec<&str> = main.splitn(6, ':').collect();
    if parts.len() < 6 {
        return None;
    }
    let server = parts[0].trim_matches(['[', ']']).to_string();
    let port = parts[1].trim().parse::<u16>().ok()?;
    let protocol = parts[2].trim();
    let method = parts[3].trim();
    let obfs = parts[4].trim();
    let pass = decode_base64_loose(parts[5].trim())
        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
        .unwrap_or_else(|| parts[5].trim().to_string());
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("ssr".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert("cipher".into(), Value::String(method.to_string()));
    map.insert(PASSWORD_KEY.into(), Value::String(pass));
    map.insert("protocol".into(), Value::String(protocol.to_string()));
    map.insert("obfs".into(), Value::String(obfs.to_string()));
    if let Some(query) = query {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let decoded_value = decode_base64_loose(value)
                .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
                .unwrap_or_else(|| percent_decode(value));
            match key.to_ascii_lowercase().as_str() {
                "obfsparam" => insert_str(&mut map, "obfs-param", Some(decoded_value)),
                "protoparam" => insert_str(&mut map, "protocol-param", Some(decoded_value)),
                _ => {}
            }
        }
    }
    map.insert("udp".into(), Value::Bool(true));
    Some(Value::Object(map))
}

fn apply_transport_clash(
    map: &mut JsonMap<String, Value>,
    network: &str,
    path: Option<String>,
    host: Option<String>,
    service_name: Option<String>,
) {
    let network = network.trim().to_ascii_lowercase();
    let network = if network.is_empty() { "tcp".into() } else { network };
    insert_str(map, "network", Some(network.clone()));
    match network.as_str() {
        "ws" => {
            let mut opts = JsonMap::new();
            insert_str(&mut opts, "path", path.or_else(|| Some("/".into())));
            if let Some(host) = host {
                let mut headers = JsonMap::new();
                headers.insert("Host".into(), Value::String(host));
                opts.insert("headers".into(), Value::Object(headers));
            }
            map.insert("ws-opts".into(), Value::Object(opts));
        }
        "grpc" => {
            let mut opts = JsonMap::new();
            insert_str(&mut opts, "grpc-service-name", service_name.or(path));
            map.insert("grpc-opts".into(), Value::Object(opts));
        }
        "h2" => {
            let mut opts = JsonMap::new();
            insert_str(&mut opts, "path", path);
            if let Some(host) = host {
                opts.insert("host".into(), Value::Array(vec![Value::String(host)]));
            }
            map.insert("h2-opts".into(), Value::Object(opts));
        }
        _ => {}
    }
}

fn vless_uri_to_clash(url: &Url) -> Option<Value> {
    let (server, port) = server_port_from_uri(url)?;
    let uuid = percent_decode(url.username());
    if uuid.is_empty() {
        return None;
    }
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("vless".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert("uuid".into(), Value::String(uuid));
    let security = query_value(url, "security").unwrap_or_default().to_ascii_lowercase();
    let tls_enabled = matches!(security.as_str(), "tls" | "reality");
    insert_bool(&mut map, "tls", tls_enabled);
    insert_str(&mut map, "servername", query_value(url, "sni").or_else(|| query_value(url, "host")));
    insert_bool(
        &mut map,
        "skip-cert-verify",
        query_bool(url, "allowInsecure") || query_bool(url, "insecure"),
    );
    insert_str(&mut map, "flow", query_value(url, "flow"));
    insert_str(&mut map, "client-fingerprint", query_value(url, "fp"));
    if security == "reality" {
        let mut opts = JsonMap::new();
        insert_str(&mut opts, "public-key", query_value(url, "pbk"));
        insert_str(&mut opts, "short-id", query_value(url, "sid"));
        map.insert("reality-opts".into(), Value::Object(opts));
    }
    let network = query_value(url, "type").unwrap_or_else(|| "tcp".into());
    apply_transport_clash(
        &mut map,
        &network,
        query_value(url, "path"),
        query_value(url, "host"),
        query_value(url, "serviceName"),
    );
    map.insert("udp".into(), Value::Bool(true));
    Some(Value::Object(map))
}

fn trojan_uri_to_clash(url: &Url) -> Option<Value> {
    let (server, port) = server_port_from_uri(url)?;
    let secret = percent_decode(url.username());
    if secret.is_empty() {
        return None;
    }
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("trojan".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert(PASSWORD_KEY.into(), Value::String(secret));
    insert_str(&mut map, "sni", query_value(url, "sni").or_else(|| query_value(url, "peer")));
    insert_bool(
        &mut map,
        "skip-cert-verify",
        query_bool(url, "allowInsecure") || query_bool(url, "insecure"),
    );
    let network = query_value(url, "type").unwrap_or_default();
    if !network.is_empty() {
        apply_transport_clash(
            &mut map,
            &network,
            query_value(url, "path"),
            query_value(url, "host"),
            query_value(url, "serviceName"),
        );
    }
    map.insert("udp".into(), Value::Bool(true));
    Some(Value::Object(map))
}

fn hysteria2_uri_to_clash(url: &Url) -> Option<Value> {
    let (server, port) = server_port_from_uri(url)?;
    let secret = percent_decode(url.username());
    let secret = if secret.is_empty() {
        query_value(url, "auth").unwrap_or_default()
    } else {
        secret
    };
    if secret.is_empty() {
        return None;
    }
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("hysteria2".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert(PASSWORD_KEY.into(), Value::String(secret));
    insert_str(&mut map, "sni", query_value(url, "sni").or_else(|| query_value(url, "peer")));
    insert_bool(
        &mut map,
        "skip-cert-verify",
        query_bool(url, "insecure") || query_bool(url, "allowInsecure"),
    );
    insert_str(&mut map, "obfs", query_value(url, "obfs"));
    insert_str(&mut map, OBFS_PASSWORD_KEY, query_value(url, OBFS_PASSWORD_KEY));
    insert_str(&mut map, "up", query_value(url, "up"));
    insert_str(&mut map, "down", query_value(url, "down"));
    Some(Value::Object(map))
}

fn tuic_uri_to_clash(url: &Url) -> Option<Value> {
    let (server, port) = server_port_from_uri(url)?;
    let uuid = percent_decode(url.username());
    let secret = url_secret(url);
    if uuid.is_empty() {
        return None;
    }
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("tuic".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert("uuid".into(), Value::String(uuid));
    if !secret.is_empty() {
        map.insert(PASSWORD_KEY.into(), Value::String(secret));
    }
    insert_str(&mut map, "sni", query_value(url, "sni"));
    insert_bool(
        &mut map,
        "skip-cert-verify",
        query_bool(url, "insecure") || query_bool(url, "allowInsecure"),
    );
    if let Some(alpn) = query_value(url, "alpn") {
        let items: Vec<Value> = alpn
            .split(',')
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .map(Value::String)
            .collect();
        if !items.is_empty() {
            map.insert("alpn".into(), Value::Array(items));
        }
    }
    insert_str(&mut map, "congestion-controller", query_value(url, "congestion_controller"));
    insert_str(&mut map, "udp-relay-mode", query_value(url, "udp_relay_mode"));
    Some(Value::Object(map))
}

fn anytls_uri_to_clash(url: &Url) -> Option<Value> {
    let (server, port) = server_port_from_uri(url)?;
    let secret = percent_decode(url.username());
    if secret.is_empty() {
        return None;
    }
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String("anytls".into()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    map.insert(PASSWORD_KEY.into(), Value::String(secret));
    insert_str(&mut map, "sni", query_value(url, "sni"));
    insert_bool(
        &mut map,
        "skip-cert-verify",
        query_bool(url, "insecure") || query_bool(url, "allowInsecure"),
    );
    map.insert("udp".into(), Value::Bool(true));
    Some(Value::Object(map))
}

fn http_proxy_uri_to_clash(url: &Url, socks: bool) -> Option<Value> {
    let (server, port) = server_port_from_uri(url)?;
    let mut map = JsonMap::new();
    map.insert(
        "type".into(),
        Value::String(if socks { "socks5".into() } else { "http".into() }),
    );
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    let username = percent_decode(url.username());
    let secret = url_secret(url);
    if !username.is_empty() {
        map.insert("username".into(), Value::String(username));
    }
    if !secret.is_empty() {
        map.insert(PASSWORD_KEY.into(), Value::String(secret));
    }
    insert_bool(&mut map, "tls", url.scheme().eq_ignore_ascii_case("https"));
    Some(Value::Object(map))
}

fn clash_proxy_from_uri(uri: &str) -> Option<Value> {
    let trimmed = uri.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("vmess://") {
        let body = trimmed.split_once("://").map(|(_, rest)| rest)?;
        let body = body.split('#').next().unwrap_or(body);
        let decoded = decode_base64_loose(body)?;
        let value: Value = serde_json::from_slice(&decoded).ok()?;
        return value.as_object().and_then(vmess_json_to_clash);
    }
    if lower.starts_with("ss://") {
        return ss_uri_to_clash(trimmed);
    }
    if lower.starts_with("ssr://") {
        return ssr_uri_to_clash(trimmed);
    }
    let url = Url::parse(trimmed).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    match scheme.as_str() {
        "vless" => vless_uri_to_clash(&url),
        "trojan" => trojan_uri_to_clash(&url),
        "hysteria2" | "hy2" => hysteria2_uri_to_clash(&url),
        "tuic" => tuic_uri_to_clash(&url),
        "anytls" => anytls_uri_to_clash(&url),
        "http" | "https" => http_proxy_uri_to_clash(&url, false),
        "socks5" | "socks" => http_proxy_uri_to_clash(&url, true),
        _ => None,
    }
}

fn json_tls_enabled(obj: &JsonMap<String, Value>) -> (bool, Option<String>, bool) {
    let tls = obj.get("tls");
    match tls {
        Some(Value::Bool(flag)) => (*flag, None, false),
        Some(Value::Object(tls_obj)) => {
            let enabled = json_bool(tls_obj.get("enabled"))
                || json_bool(tls_obj.get("reality").and_then(Value::as_object).and_then(|r| r.get("enabled")));
            let sni = json_string(tls_obj, &["server_name", "sni"]);
            let insecure = json_bool(tls_obj.get("insecure"));
            (enabled, sni, insecure)
        }
        _ => (json_bool(tls), None, false),
    }
}

fn json_transport_map(obj: &JsonMap<String, Value>) -> (String, Option<String>, Option<String>, Option<String>) {
    if let Some(transport) = obj.get("transport").and_then(Value::as_object) {
        let network = json_string(transport, &["type"]).unwrap_or_else(|| "tcp".into());
        let path = json_string(transport, &["path"]);
        let host = transport
            .get("headers")
            .and_then(Value::as_object)
            .and_then(|headers| json_string(headers, &["Host", "host"]));
        let service = json_string(transport, &["service_name"]).or(path.clone());
        return (network, path, host, service);
    }
    let network = json_string(obj, &["network", "net"]).unwrap_or_else(|| "tcp".into());
    let path = json_string(obj, &["path"]);
    let host = json_string(obj, &["host"]);
    let service = json_string(obj, &["serviceName", "service_name"]).or(path.clone());
    (network, path, host, service)
}

fn structured_json_to_clash(obj: &JsonMap<String, Value>) -> Option<Value> {
    let kind = json_string(obj, &["type", "protocol"])?.to_ascii_lowercase();
    let server = json_string(obj, &["server", "address"])?;
    let port = json_port(obj, &["port", "server_port", "serverPort"])?;
    let (tls_enabled, sni, insecure) = json_tls_enabled(obj);
    let (network, path, host, service) = json_transport_map(obj);
    let mut map = JsonMap::new();
    map.insert("type".into(), Value::String(kind.clone()));
    map.insert("server".into(), Value::String(server));
    map.insert("port".into(), Value::Number(port.into()));
    match kind.as_str() {
        "vmess" => {
            let uuid = json_string(obj, &["uuid", "id"])?;
            map.insert("uuid".into(), Value::String(uuid));
            let alter_id = obj
                .get("alter_id")
                .or_else(|| obj.get("alterId"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            map.insert("alterId".into(), Value::Number(alter_id.into()));
            let cipher = json_string(obj, &["security", "cipher"]).unwrap_or_else(|| "auto".into());
            map.insert("cipher".into(), Value::String(cipher));
            insert_bool(&mut map, "tls", tls_enabled);
            insert_str(&mut map, "servername", sni.or(host.clone()));
            insert_bool(&mut map, "skip-cert-verify", insecure);
            apply_transport_clash(&mut map, &network, path, host, service);
            map.insert("udp".into(), Value::Bool(true));
        }
        "vless" => {
            let uuid = json_string(obj, &["uuid", "id"])?;
            map.insert("uuid".into(), Value::String(uuid));
            insert_bool(&mut map, "tls", tls_enabled);
            insert_str(&mut map, "servername", sni.clone());
            insert_bool(&mut map, "skip-cert-verify", insecure);
            insert_str(&mut map, "flow", json_string(obj, &["flow"]));
            if let Some(tls_obj) = obj.get("tls").and_then(Value::as_object) {
                if let Some(utls) = tls_obj.get("utls").and_then(Value::as_object) {
                    insert_str(&mut map, "client-fingerprint", json_string(utls, &["fingerprint"]));
                }
                if let Some(reality) = tls_obj.get("reality").and_then(Value::as_object)
                    && json_bool(reality.get("enabled"))
                {
                    let mut opts = JsonMap::new();
                    insert_str(&mut opts, "public-key", json_string(reality, &["public_key", "publicKey"]));
                    insert_str(&mut opts, "short-id", json_string(reality, &["short_id", "shortId"]));
                    map.insert("reality-opts".into(), Value::Object(opts));
                }
            }
            apply_transport_clash(&mut map, &network, path, host, service);
            map.insert("udp".into(), Value::Bool(true));
        }
        "trojan" => {
            let secret = json_string(obj, &[PASSWORD_KEY])?;
            map.insert(PASSWORD_KEY.into(), Value::String(secret));
            insert_str(&mut map, "sni", sni);
            insert_bool(&mut map, "skip-cert-verify", insecure);
            apply_transport_clash(&mut map, &network, path, host, service);
            map.insert("udp".into(), Value::Bool(true));
        }
        "shadowsocks" | "ss" => {
            map.insert("type".into(), Value::String("ss".into()));
            let method = json_string(obj, &["method", "cipher"])?;
            let secret = json_string(obj, &[PASSWORD_KEY])?;
            map.insert("cipher".into(), Value::String(method));
            map.insert(PASSWORD_KEY.into(), Value::String(secret));
            map.insert("udp".into(), Value::Bool(true));
        }
        "hysteria2" | "hy2" => {
            map.insert("type".into(), Value::String("hysteria2".into()));
            let secret = json_string(obj, &[PASSWORD_KEY]).or_else(|| json_string(obj, &["auth_str"]))?;
            map.insert(PASSWORD_KEY.into(), Value::String(secret));
            insert_str(&mut map, "sni", sni);
            insert_bool(&mut map, "skip-cert-verify", insecure);
            if let Some(obfs) = obj.get("obfs").and_then(Value::as_object) {
                insert_str(&mut map, "obfs", json_string(obfs, &["type"]));
                insert_str(&mut map, OBFS_PASSWORD_KEY, json_string(obfs, &[PASSWORD_KEY]));
            }
        }
        "tuic" => {
            let uuid = json_string(obj, &["uuid"])?;
            map.insert("uuid".into(), Value::String(uuid));
            insert_str(&mut map, PASSWORD_KEY, json_string(obj, &[PASSWORD_KEY]));
            insert_str(&mut map, "sni", sni);
            insert_bool(&mut map, "skip-cert-verify", insecure);
            if let Some(alpn) = obj.get("alpn") {
                map.insert("alpn".into(), alpn.clone());
            }
        }
        _ => return None,
    }
    Some(Value::Object(map))
}

fn clash_proxy_from_node(node: &StoredNode) -> Option<(String, Value)> {
    let detail = node.detail.as_object()?;
    if let Some(uri) = detail.get("uri").and_then(Value::as_str)
        && let Some(proxy) = clash_proxy_from_uri(uri)
    {
        return Some((node.name.clone(), proxy));
    }
    if detail.get("add").is_some() && detail.get("id").is_some() {
        return vmess_json_to_clash(detail).map(|proxy| (node.name.clone(), proxy));
    }
    if detail.contains_key("type") {
        if detail.contains_key("port") {
            let mut map = detail.clone();
            let kind = map.get("type").and_then(Value::as_str)?.to_ascii_lowercase();
            if !matches!(kind.as_str(), "unknown" | "direct" | "reject") {
                map.insert("type".into(), Value::String(kind));
                if map.get("server").and_then(Value::as_str).map(str::trim).unwrap_or("").is_empty() {
                    return None;
                }
                return Some((node.name.clone(), Value::Object(map)));
            }
            return None;
        }
        if let Some(proxy) = structured_json_to_clash(detail) {
            return Some((node.name.clone(), proxy));
        }
    }
    None
}

struct BuiltProfile {
    proxies: Vec<(String, Value)>,
    region_groups: Vec<(String, Vec<String>)>,
}

fn build_profile(profile: &AggProfileRow, sources: &[AggSourceRow]) -> BuiltProfile {
    let include = keyword_tokens(&profile.include_keywords);
    let exclude = keyword_tokens(&profile.exclude_keywords);
    let source_map: HashMap<i64, &AggSourceRow> =
        sources.iter().map(|source| (source.id, source)).collect();
    let mut used_names = HashSet::new();
    let mut proxies: Vec<(String, Value)> = Vec::new();
    for source_id in &profile.source_ids {
        let Some(source) = source_map.get(source_id) else {
            continue;
        };
        if !source.enabled {
            continue;
        }
        for node in &source.nodes {
            if !node_passes_filters(&node.name, &include, &exclude) {
                continue;
            }
            let Some((_name, mut proxy)) = clash_proxy_from_node(node) else {
                continue;
            };
            let Some(map) = proxy.as_object_mut() else {
                continue;
            };
            let name = unique_node_name(&node.name, &mut used_names);
            map.insert("name".into(), Value::String(name.clone()));
            proxies.push((name, proxy));
        }
    }
    let mut region_map: HashMap<String, Vec<String>> = HashMap::new();
    for (name, _) in &proxies {
        let region = classify_region(name);
        region_map.entry(region).or_default().push(name.clone());
    }
    let mut region_groups = Vec::new();
    for (region, _) in REGION_GROUPS {
        if let Some(names) = region_map.remove(*region) {
            region_groups.push(((*region).to_string(), names));
        }
    }
    if let Some(names) = region_map.remove("🌐 其他节点") {
        region_groups.push(("🌐 其他节点".into(), names));
    }
    BuiltProfile {
        proxies,
        region_groups,
    }
}

fn build_clash_yaml(profile: &AggProfileRow, built: &BuiltProfile) -> String {
    let mut root = serde_yaml::Mapping::new();
    let mut insert = |key: &str, value: Value| {
        if let Ok(yaml_value) = serde_yaml::to_value(value) {
            root.insert(serde_yaml::Value::String(key.to_string()), yaml_value);
        }
    };
    insert("mixed-port", json!(7890));
    insert("allow-lan", json!(false));
    insert("mode", json!("rule"));
    insert("log-level", json!("info"));
    let proxies: Vec<Value> = built.proxies.iter().map(|(_, proxy)| proxy.clone()).collect();
    insert("proxies", Value::Array(proxies));
    let mut groups: Vec<Value> = Vec::new();
    let node_names: Vec<Value> = built
        .proxies
        .iter()
        .map(|(name, _)| Value::String(name.clone()))
        .collect();
    if !built.proxies.is_empty() {
        let auto_group_name = "⚡ 自动选择";
        let select_group_name = "🚀 节点选择";
        let mut select_members: Vec<Value> = vec![Value::String(auto_group_name.into())];
        if profile.region_groups {
            for (region, _) in &built.region_groups {
                select_members.push(Value::String(region.clone()));
            }
        } else {
            select_members.extend(node_names.iter().cloned());
        }
        select_members.push(Value::String("DIRECT".into()));
        groups.push(json!({
            "name": select_group_name,
            "type": "select",
            "proxies": select_members,
        }));
        groups.push(json!({
            "name": auto_group_name,
            "type": "url-test",
            "proxies": node_names,
            "url": "http://www.gstatic.com/generate_204",
            "interval": 300,
            "tolerance": 50,
        }));
        if profile.region_groups {
            for (region, names) in &built.region_groups {
                let members: Vec<Value> = names.iter().map(|name| Value::String(name.clone())).collect();
                groups.push(json!({
                    "name": region,
                    "type": "select",
                    "proxies": members,
                }));
            }
        }
    }
    insert("proxy-groups", Value::Array(groups));
    let rules = if built.proxies.is_empty() {
        json!(["GEOIP,CN,DIRECT", "MATCH,DIRECT"])
    } else {
        json!(["GEOIP,CN,DIRECT", "MATCH,🚀 节点选择"])
    };
    insert("rules", rules);
    let body = serde_yaml::to_string(&serde_yaml::Value::Mapping(root)).unwrap_or_default();
    format!(
        "# Subgate 订阅聚合 · {}\n# 生成时间戳：{}\n{}",
        profile.name.replace('\n', " "),
        now_ms(),
        body
    )
}

fn source_view(row: &AggSourceRow) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "url": row.url,
        "host": source_host_label(&row.url),
        "userAgent": row.user_agent,
        "note": row.note,
        "enabled": row.enabled,
        "sortOrder": row.sort_order,
        "lastFetchAt": row.last_fetch_at,
        "lastStatus": row.last_status,
        "lastError": row.last_error,
        "format": row.format,
        "nodeCount": row.node_count,
        "upload": row.upload,
        "download": row.download,
        "total": row.total,
        "expireAt": row.expire_at,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
    })
}

fn profile_view(profile: &AggProfileRow, sources: &[AggSourceRow]) -> Value {
    let enabled_ids: HashSet<i64> = sources
        .iter()
        .filter(|source| source.enabled)
        .map(|source| source.id)
        .collect();
    let source_count = profile
        .source_ids
        .iter()
        .filter(|id| enabled_ids.contains(id))
        .count();
    let built = build_profile(profile, sources);
    let groups: Vec<Value> = if profile.region_groups {
        built
            .region_groups
            .iter()
            .map(|(name, names)| json!({"name": name, "count": names.len()}))
            .collect()
    } else {
        Vec::new()
    };
    json!({
        "id": profile.id,
        "name": profile.name,
        "description": profile.description,
        "token": profile.token,
        "link": format!("/agg/{}", profile.token),
        "enabled": profile.enabled,
        "sortOrder": profile.sort_order,
        "sourceIds": profile.source_ids,
        "sourceCount": source_count,
        "includeKeywords": profile.include_keywords,
        "excludeKeywords": profile.exclude_keywords,
        "regionGroups": profile.region_groups,
        "nodeCount": built.proxies.len(),
        "groups": groups,
        "lastAccessAt": profile.last_access_at,
        "accessCount": profile.access_count,
        "createdAt": profile.created_at,
        "updatedAt": profile.updated_at,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInput {
    pub name: Option<String>,
    pub url: Option<String>,
    pub user_agent: Option<String>,
    pub note: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    pub name: Option<String>,
    pub description: Option<String>,
    pub source_ids: Option<Vec<i64>>,
    pub include_keywords: Option<String>,
    pub exclude_keywords: Option<String>,
    pub region_groups: Option<bool>,
    pub enabled: Option<bool>,
}

pub async fn list_sources_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match list_sources(&state.db) {
        Ok(items) => Json(json!({
            "items": items.iter().map(source_view).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn create_source_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SourceInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let raw_url = match input.url {
        Some(value) => value,
        None => return api_error(StatusCode::BAD_REQUEST, "请填写订阅地址"),
    };
    let url = match validate_source_url(&raw_url) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let name = match input.name.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => match validate_display_name(value, "订阅源名称") {
            Ok(value) => value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        },
        None => source_default_name(&url),
    };
    let user_agent = match sanitize_user_agent(input.user_agent.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let note = sanitize_note(input.note.as_deref());
    let enabled = input.enabled.unwrap_or(true);
    let now = now_ms();
    let inserted = match state.db.with_conn(|conn| {
        insert_source_conn(conn, &name, &url, &user_agent, &note, enabled, now)
    }) {
        Ok(row) => row,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("创建订阅源失败：{err}"),
            );
        }
    };
    let refreshed = refresh_source_inner(&state, &inserted).await;
    let row = match refreshed {
        Ok(row) => row,
        Err(err) => {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err);
        }
    };
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "aggregation.source.create",
        &format!("#{} {}", row.id, row.name),
        &format!("nodes={} enabled={}", row.node_count, row.enabled),
    );
    (StatusCode::CREATED, Json(source_view(&row))).into_response()
}

pub async fn update_source_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<SourceInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let current = match get_source(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "订阅源不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let mut next = current.clone();
    if let Some(name) = input.name.as_deref() {
        match validate_display_name(name, "订阅源名称") {
            Ok(value) => next.name = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    let mut url_changed = false;
    if let Some(raw_url) = input.url.as_deref() {
        match validate_source_url(raw_url) {
            Ok(value) => {
                url_changed = value != current.url;
                next.url = value;
            }
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    let mut ua_changed = false;
    if let Some(raw_ua) = input.user_agent.as_deref() {
        match sanitize_user_agent(Some(raw_ua)) {
            Ok(value) => {
                ua_changed = value != current.user_agent;
                next.user_agent = value;
            }
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(note) = input.note.as_deref() {
        next.note = sanitize_note(Some(note));
    }
    next.enabled = input.enabled.unwrap_or(current.enabled);
    let now = now_ms();
    let updated = match state.db.with_conn(|conn| {
        if url_changed {
            clear_source_cache_conn(conn, id)?;
        }
        update_source_conn(conn, &next, now)
    }) {
        Ok(row) => row,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("更新订阅源失败：{err}"),
            );
        }
    };
    let row = if url_changed || ua_changed {
        match refresh_source_inner(&state, &updated).await {
            Ok(row) => row,
            Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
        }
    } else {
        updated
    };
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "aggregation.source.update",
        &format!("#{} {}", row.id, row.name),
        &format!("nodes={} enabled={}", row.node_count, row.enabled),
    );
    Json(source_view(&row)).into_response()
}

pub async fn delete_source_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match state.db.with_conn(|conn| delete_source_conn(conn, id)) {
        Ok(true) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.source.delete",
                &format!("id={id}"),
                "deleted",
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "订阅源不存在"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn refresh_source_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let source = match get_source(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "订阅源不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    match refresh_source_inner(&state, &source).await {
        Ok(row) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.source.refresh",
                &format!("#{} {}", row.id, row.name),
                &format!("status={} nodes={}", row.last_status, row.node_count),
            );
            Json(json!({
                "ok": row.last_status == "ok",
                "error": row.last_error,
                "source": source_view(&row),
            }))
            .into_response()
        }
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub async fn refresh_all_sources_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let sources = match list_sources(&state.db) {
        Ok(items) => items,
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let mut refreshed = 0usize;
    let mut failed = 0usize;
    for source in sources.iter().filter(|source| source.enabled) {
        match refresh_source_inner(&state, source).await {
            Ok(row) => {
                if row.last_status == "ok" {
                    refreshed += 1;
                } else {
                    failed += 1;
                }
            }
            Err(_) => failed += 1,
        }
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "aggregation.source.refresh_all",
        "all",
        &format!("refreshed={refreshed} failed={failed}"),
    );
    let items = list_sources(&state.db).unwrap_or_default();
    Json(json!({
        "ok": true,
        "refreshed": refreshed,
        "failed": failed,
        "items": items.iter().map(source_view).collect::<Vec<_>>(),
    }))
    .into_response()
}

pub async fn list_profiles_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let sources = list_sources(&state.db).unwrap_or_default();
    match list_profiles(&state.db) {
        Ok(profiles) => Json(json!({
            "items": profiles.iter().map(|profile| profile_view(profile, &sources)).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn create_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ProfileInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let name = match validate_display_name(input.name.as_deref().unwrap_or(""), "聚合分组名称") {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let description = sanitize_description(input.description.as_deref());
    let include_keywords = match sanitize_keywords(input.include_keywords.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let exclude_keywords = match sanitize_keywords(input.exclude_keywords.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let sources = list_sources(&state.db).unwrap_or_default();
    let source_ids = match input.source_ids {
        Some(ids) => match sanitize_source_ids(&ids) {
            Ok(ids) => ids,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        },
        None => sources
            .iter()
            .filter(|source| source.enabled)
            .map(|source| source.id)
            .collect(),
    };
    let region_groups = input.region_groups.unwrap_or(true);
    let enabled = input.enabled.unwrap_or(true);
    let now = now_ms();
    match state.db.with_conn(|conn| {
        insert_profile_conn(
            conn,
            &name,
            &description,
            &source_ids,
            &include_keywords,
            &exclude_keywords,
            region_groups,
            enabled,
            now,
        )
    }) {
        Ok(profile) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.create",
                &format!("#{} {}", profile.id, profile.name),
                &format!("sources={} regionGroups={}", profile.source_ids.len(), profile.region_groups),
            );
            (StatusCode::CREATED, Json(profile_view(&profile, &sources))).into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("创建聚合分组失败：{err}"),
        ),
    }
}

pub async fn update_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<ProfileInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let current = match get_profile(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let mut next = current.clone();
    if let Some(name) = input.name.as_deref() {
        match validate_display_name(name, "聚合分组名称") {
            Ok(value) => next.name = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(description) = input.description.as_deref() {
        next.description = sanitize_description(Some(description));
    }
    if let Some(ids) = input.source_ids.as_ref() {
        match sanitize_source_ids(ids) {
            Ok(ids) => next.source_ids = ids,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(keywords) = input.include_keywords.as_deref() {
        match sanitize_keywords(Some(keywords)) {
            Ok(value) => next.include_keywords = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(keywords) = input.exclude_keywords.as_deref() {
        match sanitize_keywords(Some(keywords)) {
            Ok(value) => next.exclude_keywords = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(region_groups) = input.region_groups {
        next.region_groups = region_groups;
    }
    if let Some(enabled) = input.enabled {
        next.enabled = enabled;
    }
    let now = now_ms();
    match state.db.with_conn(|conn| update_profile_conn(conn, &next, now)) {
        Ok(profile) => {
            let sources = list_sources(&state.db).unwrap_or_default();
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.update",
                &format!("#{} {}", profile.id, profile.name),
                &format!("sources={} enabled={}", profile.source_ids.len(), profile.enabled),
            );
            Json(profile_view(&profile, &sources)).into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("更新聚合分组失败：{err}"),
        ),
    }
}

pub async fn delete_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match state.db.with_conn(|conn| delete_profile_conn(conn, id)) {
        Ok(true) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.delete",
                &format!("id={id}"),
                "deleted",
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn reset_profile_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let now = now_ms();
    match state.db.with_conn(|conn| reset_profile_token_conn(conn, id, now)) {
        Ok(Some(profile)) => {
            let sources = list_sources(&state.db).unwrap_or_default();
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.reset_token",
                &format!("#{} {}", profile.id, profile.name),
                "token reset",
            );
            Json(profile_view(&profile, &sources)).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub fn serve_profile_by_token(
    db: &GuardDatabase,
    token: &str,
    now: i64,
) -> Result<Option<PublicProfileOutput>, String> {
    let normalized = token.trim().to_ascii_lowercase();
    if !valid_token(&normalized) {
        return Ok(None);
    }
    let loaded = db
        .with_conn(|conn| {
            let profile = get_profile_by_token_conn(conn, &normalized)?;
            let Some(profile) = profile else {
                return Ok(None);
            };
            if !profile.enabled {
                return Ok(None);
            }
            let sources = list_sources_conn(conn)?;
            Ok(Some((profile, sources)))
        })
        .map_err(|err| err.to_string())?;
    let Some((profile, sources)) = loaded else {
        return Ok(None);
    };
    let built = build_profile(&profile, &sources);
    let body = build_clash_yaml(&profile, &built);
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE agg_profiles SET last_access_at = ?1, access_count = access_count + 1 WHERE id = ?2",
            params![now, profile.id],
        )?;
        Ok(())
    })
    .map_err(|err| err.to_string())?;
    let ascii: String = profile
        .name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let filename = if ascii.is_empty() {
        "subscription.yaml".into()
    } else {
        format!("{ascii}.yaml")
    };
    Ok(Some(PublicProfileOutput { body, filename }))
}

pub fn spawn_refresh_task(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(REFRESH_SCAN_SECS));
        loop {
            interval.tick().await;
            let now = now_ms();
            let sources = match list_sources(&state.db) {
                Ok(items) => items,
                Err(_) => continue,
            };
            for source in sources.iter().filter(|source| source.enabled) {
                let stale = source
                    .last_fetch_at
                    .map(|ts| now.saturating_sub(ts) >= SOURCE_STALE_MS)
                    .unwrap_or(true);
                if stale {
                    let _ = refresh_source_inner(&state, source).await;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source_with_nodes(id: i64, name: &str, nodes: Vec<StoredNode>) -> AggSourceRow {
        AggSourceRow {
            id,
            name: name.into(),
            url: "https://example.com/sub".into(),
            user_agent: String::new(),
            note: String::new(),
            enabled: true,
            sort_order: 1,
            last_fetch_at: Some(1),
            last_status: "ok".into(),
            last_error: String::new(),
            format: "clash".into(),
            node_count: nodes.len() as i64,
            upload: None,
            download: None,
            total: None,
            expire_at: None,
            nodes,
            created_at: 1,
            updated_at: 1,
        }
    }

    fn clash_node(name: &str) -> StoredNode {
        StoredNode {
            name: name.into(),
            protocol: "ss".into(),
            server: "example.com".into(),
            port: Some(8388),
            detail: json!({
                "name": name,
                "type": "ss",
                "server": "example.com",
                "port": 8388,
                "cipher": "aes-128-gcm",
                PASSWORD_KEY: "secret"
            }),
        }
    }

    fn profile_for(source_ids: Vec<i64>) -> AggProfileRow {
        AggProfileRow {
            id: 1,
            name: "测试分组".into(),
            description: String::new(),
            token: "token".into(),
            enabled: true,
            sort_order: 1,
            source_ids,
            include_keywords: String::new(),
            exclude_keywords: String::new(),
            region_groups: true,
            last_access_at: None,
            access_count: 0,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn filters_and_dedupes_nodes_with_region_groups() {
        let source = source_with_nodes(
            1,
            "机场A",
            vec![
                clash_node("香港 01"),
                clash_node("香港 01"),
                clash_node("日本 东京"),
                clash_node("剩余流量：100GB"),
            ],
        );
        let profile = profile_for(vec![1]);
        let built = build_profile(&profile, &[source.clone()]);
        assert_eq!(built.proxies.len(), 3);
        assert_eq!(built.proxies[0].0, "香港 01");
        assert_eq!(built.proxies[1].0, "香港 01 2");
        assert_eq!(built.region_groups.len(), 2);
        assert_eq!(built.region_groups[0].0, "🇭🇰 香港");
        let yaml = build_clash_yaml(&profile, &built);
        assert!(yaml.contains("proxy-groups:"));
        assert!(yaml.contains("🚀 节点选择"));
        assert!(yaml.contains("🇯🇵 日本"));
        let doc: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(doc["proxies"].as_sequence().unwrap().len(), 3);
        assert_eq!(doc["rules"].as_sequence().unwrap().len(), 2);
    }

    #[test]
    fn keyword_filters_apply_to_node_names() {
        let source = source_with_nodes(
            1,
            "机场A",
            vec![clash_node("香港 01"), clash_node("日本 东京")],
        );
        let mut profile = profile_for(vec![1]);
        profile.include_keywords = "香港".into();
        let built = build_profile(&profile, &[source]);
        assert_eq!(built.proxies.len(), 1);
        assert_eq!(built.proxies[0].0, "香港 01");

        let mut profile = profile_for(vec![1]);
        profile.exclude_keywords = "香港".into();
        let built = build_profile(&profile, &[source_with_nodes(1, "机场A", vec![clash_node("香港 01"), clash_node("日本 东京")])]);
        assert_eq!(built.proxies.len(), 1);
        assert_eq!(built.proxies[0].0, "日本 东京");
    }

    #[test]
    fn converts_common_uri_nodes_to_clash() {
        let ss = clash_proxy_from_uri("ss://YWVzLTEyOC1nY206c2VjcmV0@example.com:8388#%E9%A6%99%E6%B8%AF").unwrap();
        assert_eq!(ss["type"], "ss");
        assert_eq!(ss["cipher"], "aes-128-gcm");
        assert_eq!(ss[PASSWORD_KEY], "secret");

        let vless = clash_proxy_from_uri("vless://11111111-1111-1111-1111-111111111111@example.com:443?security=reality&sni=example.com&pbk=abc&sid=def&flow=xtls-rprx-vision#JP").unwrap();
        assert_eq!(vless["type"], "vless");
        assert_eq!(vless["tls"], true);
        assert_eq!(vless["reality-opts"]["public-key"], "abc");

        let trojan = clash_proxy_from_uri("trojan://secret@example.com:443?sni=example.com#US").unwrap();
        assert_eq!(trojan["type"], "trojan");
        assert_eq!(trojan[PASSWORD_KEY], "secret");

        let hy2 = clash_proxy_from_uri("hy2://secret@example.com:443?sni=example.com&obfs=salamander#SG").unwrap();
        assert_eq!(hy2["type"], "hysteria2");
        assert_eq!(hy2["obfs"], "salamander");
    }

    #[tokio::test]
    async fn fetches_remote_clash_subscription_with_userinfo() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let _ = socket.read(&mut buf).await;
            let body = format!(
                "proxies:
  - name: 香港 01
    type: ss
    server: example.com
    port: 8388
    cipher: aes-128-gcm
    {}: secret
",
                PASSWORD_KEY
            );
            let response = format!(
                "HTTP/1.1 200 OK
Content-Type: text/yaml
Subscription-UserInfo: upload=100; download=200; total=1000; expire=1767225600
Content-Length: {}
Connection: close

{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        });
        let mut source = source_with_nodes(1, "远程测试", vec![]);
        source.url = format!("http://{addr}/sub");
        let fetched = fetch_source_remote(&source).await.unwrap();
        assert_eq!(fetched.format, "clash");
        assert_eq!(fetched.nodes.len(), 1);
        assert_eq!(fetched.nodes[0].name, "香港 01");
        let userinfo = fetched.userinfo.unwrap();
        assert_eq!(userinfo.total, Some(1000));
        assert_eq!(userinfo.upload, Some(100));
        assert_eq!(userinfo.download, Some(200));
    }

    #[test]
    fn stores_and_resets_profile_tokens_in_memory_db() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let source = db
            .with_conn(|conn| insert_source_conn(conn, "机场A", "https://example.com/sub", "", "", true, 1))
            .unwrap();
        let profile = db
            .with_conn(|conn| insert_profile_conn(conn, "分组", "", &[source.id], "", "", true, true, 1))
            .unwrap();
        assert!(valid_token(&profile.token));
        assert_eq!(profile.token.len(), TOKEN_LEN);
        let output = serve_profile_by_token(&db, &profile.token, 10).unwrap().unwrap();
        assert!(output.body.contains("proxies:"));
        let reset = db
            .with_conn(|conn| reset_profile_token_conn(conn, profile.id, 20))
            .unwrap()
            .unwrap();
        assert_ne!(reset.token, profile.token);
        assert!(serve_profile_by_token(&db, &profile.token, 30).unwrap().is_none());
        assert!(serve_profile_by_token(&db, &reset.token, 30).unwrap().is_some());
    }
}
