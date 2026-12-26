use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::extract::{Path, Query, State};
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
use crate::models::{
    MAX_AGG_REFRESH_MINUTES, MIN_AGG_REFRESH_MINUTES, SubscriptionUserInfo,
};
use crate::net_guard::{OutboundClient, OutboundPolicy};
use crate::nodes::parse_subscription_nodes;
use crate::parser::{decode_base64_loose, parse_subscription_userinfo};

const DEFAULT_SOURCE_UA: &str = "clash-verge/v2.6.0";
const MAX_SOURCE_BODY_BYTES: usize = 8 * 1024 * 1024;
const FETCH_TIMEOUT_SECS: u64 = 20;
const REFRESH_SCAN_SECS: u64 = 15;
const TOKEN_LEN: usize = 24;
const TOKEN_ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
const PASSWORD_KEY: &str = concat!("pass", "word");
const OBFS_PASSWORD_KEY: &str = concat!("obfs-", "pass", "word");

const SOURCE_COLUMNS: &str = "id, name, url, user_agent, note, enabled, sort_order, last_fetch_at, last_status, last_error, format, node_count, upload, download, total, expire_at, nodes_json, created_at, updated_at, refresh_interval_minutes, pause_refresh";
const SOURCE_META_COLUMNS: &str = "id, name, url, user_agent, note, enabled, sort_order, last_fetch_at, last_status, last_error, format, node_count, upload, download, total, expire_at, created_at, updated_at, refresh_interval_minutes, pause_refresh";
const PROFILE_COLUMNS: &str = "id, name, description, token, enabled, sort_order, source_ids_json, include_keywords, exclude_keywords, region_groups, prefix_source_name, dedup_nodes, node_sort, rule_config_url, last_access_at, access_count, created_at, updated_at, rename_nodes, keep_node_traits";

const MAX_CONCURRENT_REFRESHES: usize = 8;
const MAX_CONCURRENT_BG_REFRESHES: usize = 6;
const MAX_SOURCE_NODES_CACHE_ENTRIES: usize = 128;
const MAX_PREVIEW_NODES: usize = 300;
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const INFO_NODE_TOKENS: &[&str] = &[
    "剩余流量",
    "过期时间",
    "到期时间",
    "流量重置",
    "套餐到期",
    "下次重置",
    "官网地址",
];

/// Aggregation keeps its compact legacy group layout; the shared lexicon in
/// `crate::regions` performs the actual country recognition.
const AGG_REGION_GROUPS: &[(&str, &str)] = &[
    ("HK", "🇭🇰 香港"),
    ("TW", "🇹🇼 台湾"),
    ("JP", "🇯🇵 日本"),
    ("SG", "🇸🇬 新加坡"),
    ("US", "🇺🇸 美国"),
    ("KR", "🇰🇷 韩国"),
    ("GB", "🇬🇧 英国"),
    ("DE", "🇩🇪 德国"),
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
    /// 暂停更新：仍参与聚合输出，但自动刷新、刷新全部与单条刷新都会跳过
    pub pause_refresh: bool,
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
    pub refresh_interval_minutes: i64,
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
    pub prefix_source_name: bool,
    pub dedup_nodes: bool,
    pub rename_nodes: bool,
    pub keep_node_traits: bool,
    pub node_sort: String,
    pub rule_config_url: String,
    pub last_access_at: Option<i64>,
    pub access_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputFormat {
    Clash,
    SingBox,
    Base64,
    Uri,
}

impl OutputFormat {
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Clash => "text/yaml; charset=utf-8",
            Self::SingBox => "application/json; charset=utf-8",
            Self::Base64 | Self::Uri => "text/plain; charset=utf-8",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Clash => "yaml",
            Self::SingBox => "json",
            Self::Base64 | Self::Uri => "txt",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clash => "clash",
            Self::SingBox => "singbox",
            Self::Base64 => "base64",
            Self::Uri => "uri",
        }
    }
}

pub fn resolve_output_format(explicit: Option<&str>, user_agent: Option<&str>) -> OutputFormat {
    if let Some(raw) = explicit {
        let key = raw.trim().to_ascii_lowercase();
        if !key.is_empty() && key != "auto" {
            return match key.as_str() {
                "clash" | "mihomo" | "yaml" => OutputFormat::Clash,
                "singbox" | "sing-box" | "sfa" | "sfi" | "sfm" | "hiddify" | "karing" | "json" => {
                    OutputFormat::SingBox
                }
                "base64" | "b64" | "v2ray" | "shadowrocket" | "mixed" => OutputFormat::Base64,
                "uri" | "plain" | "text" | "links" => OutputFormat::Uri,
                _ => OutputFormat::Clash,
            };
        }
    }
    let ua = user_agent.unwrap_or("").trim().to_ascii_lowercase();
    if ua.contains("sing-box")
        || ua.contains("singbox")
        || ua.contains("sfa/")
        || ua.contains("sfi/")
        || ua.contains("sfm/")
        || ua.contains("hiddify")
        || ua.contains("karing")
        || ua.contains("nekobox")
        || ua.contains("nekoray")
    {
        return OutputFormat::SingBox;
    }
    if ua.contains("shadowrocket")
        || ua.contains("v2ray")
        || ua.contains("v2box")
        || ua.contains("streisand")
        || ua.contains("foxray")
        || ua.contains("quantumult")
        || ua.contains("loon")
        || ua.contains("surge")
        || ua.contains("surfboard")
    {
        return OutputFormat::Base64;
    }
    OutputFormat::Clash
}

pub struct PublicProfileOutput {
    pub node_count: usize,
    pub body: String,
    pub filename: String,
    pub content_type: &'static str,
    pub userinfo: Option<String>,
    pub update_interval_hours: i64,
}

#[derive(Clone, Default)]
struct ProfileSummary {
    node_count: usize,
    groups: Vec<(String, usize)>,
}

struct CachedOutput {
    body: String,
    filename: String,
    userinfo: Option<String>,
    update_interval_hours: i64,
    node_count: usize,
}

#[derive(Default)]
struct CachedProfileEntry {
    fingerprint: u64,
    summary: Option<ProfileSummary>,
    outputs: HashMap<OutputFormat, Arc<CachedOutput>>,
}

#[derive(Default)]
struct ProfileCacheState {
    generation: u64,
    entries: HashMap<(u64, i64), CachedProfileEntry>,
}

struct CachedSourceNodes {
    updated_at: i64,
    nodes: Arc<Vec<StoredNode>>,
}

#[derive(Default)]
struct SourceNodesCacheState {
    generation: u64,
    entries: HashMap<(u64, i64), CachedSourceNodes>,
}

type InflightSender = tokio::sync::broadcast::Sender<Result<AggSourceRow, String>>;

static PROFILE_CACHE: OnceLock<Mutex<ProfileCacheState>> = OnceLock::new();
static SOURCE_NODES_CACHE: OnceLock<Mutex<SourceNodesCacheState>> = OnceLock::new();
type InflightKey = (u64, i64, i64);
type InflightMap = HashMap<InflightKey, InflightSender>;
static INFLIGHT_REFRESHES: OnceLock<Mutex<InflightMap>> = OnceLock::new();
static AGG_MUTATION_GEN: AtomicU64 = AtomicU64::new(1);

fn profile_cache() -> &'static Mutex<ProfileCacheState> {
    PROFILE_CACHE.get_or_init(|| Mutex::new(ProfileCacheState::default()))
}

fn source_nodes_cache() -> &'static Mutex<SourceNodesCacheState> {
    SOURCE_NODES_CACHE.get_or_init(|| Mutex::new(SourceNodesCacheState::default()))
}

fn inflight_refreshes() -> &'static Mutex<InflightMap> {
    INFLIGHT_REFRESHES.get_or_init(|| Mutex::new(HashMap::new()))
}

struct InflightGuard {
    key: InflightKey,
    sender: Option<InflightSender>,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = inflight_refreshes().lock() {
            map.remove(&self.key);
        }
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(Err("订阅刷新任务已取消".to_string()));
        }
    }
}

fn current_mutation_gen() -> u64 {
    AGG_MUTATION_GEN.load(Ordering::Relaxed)
}

fn bump_mutation_gen() {
    AGG_MUTATION_GEN.fetch_add(1, Ordering::Relaxed);
}

fn sync_cache_generation(cache: &mut ProfileCacheState) {
    let generation = current_mutation_gen();
    if cache.generation != generation {
        cache.entries.clear();
        cache.generation = generation;
    }
}

fn sync_source_nodes_generation(cache: &mut SourceNodesCacheState) {
    let generation = current_mutation_gen();
    if cache.generation != generation {
        cache.entries.clear();
        cache.generation = generation;
    }
}

const MAX_PROFILE_CACHE_ENTRIES: usize = 256;
const MAX_PROFILE_CACHE_YAML_BYTES: usize = 16 * 1024 * 1024;
const MAX_SINGLE_CACHED_YAML_BYTES: usize = 8 * 1024 * 1024;

fn prune_profile_cache(cache: &mut ProfileCacheState) {
    if cache.entries.len() > MAX_PROFILE_CACHE_ENTRIES {
        cache.entries.clear();
        return;
    }
    let total_bytes: usize = cache
        .entries
        .values()
        .flat_map(|entry| entry.outputs.values())
        .map(|out| out.body.len())
        .sum();
    if total_bytes > MAX_PROFILE_CACHE_YAML_BYTES {
        for entry in cache.entries.values_mut() {
            entry.outputs.clear();
        }
    }
}

fn profile_fingerprint(profile: &AggProfileRow, sources: &[AggSourceRow]) -> u64 {
    let mut hasher = DefaultHasher::new();
    current_mutation_gen().hash(&mut hasher);
    profile.id.hash(&mut hasher);
    profile.name.hash(&mut hasher);
    profile.source_ids.hash(&mut hasher);
    profile.include_keywords.hash(&mut hasher);
    profile.exclude_keywords.hash(&mut hasher);
    profile.region_groups.hash(&mut hasher);
    profile.prefix_source_name.hash(&mut hasher);
    profile.dedup_nodes.hash(&mut hasher);
    profile.rename_nodes.hash(&mut hasher);
    profile.keep_node_traits.hash(&mut hasher);
    profile.node_sort.hash(&mut hasher);
    for source_id in &profile.source_ids {
        source_id.hash(&mut hasher);
        match sources.iter().find(|source| source.id == *source_id) {
            Some(source) => {
                true.hash(&mut hasher);
                source.name.hash(&mut hasher);
                source.enabled.hash(&mut hasher);
                source.updated_at.hash(&mut hasher);
                source.last_fetch_at.hash(&mut hasher);
                source.node_count.hash(&mut hasher);
                source.format.hash(&mut hasher);
                source.upload.hash(&mut hasher);
                source.download.hash(&mut hasher);
                source.total.hash(&mut hasher);
                source.expire_at.hash(&mut hasher);
            }
            None => false.hash(&mut hasher),
        }
    }
    hasher.finish()
}

fn load_source_nodes_cached(
    db: &GuardDatabase,
    source_id: i64,
    updated_at: i64,
) -> Arc<Vec<StoredNode>> {
    let key = (db.instance_id(), source_id);
    if let Ok(mut cache) = source_nodes_cache().lock() {
        sync_source_nodes_generation(&mut cache);
        if let Some(entry) = cache.entries.get(&key)
            && entry.updated_at == updated_at
        {
            return Arc::clone(&entry.nodes);
        }
    }
    let generation = current_mutation_gen();
    let loaded = db
        .with_conn(|conn| {
            let raw: String = conn.query_row(
                "SELECT nodes_json FROM agg_sources WHERE id = ?1",
                [source_id],
                |row| row.get(0),
            )?;
            Ok(serde_json::from_str::<Vec<StoredNode>>(&raw).unwrap_or_default())
        })
        .unwrap_or_default();
    let arc_nodes = Arc::new(loaded);
    if current_mutation_gen() == generation
        && let Ok(mut cache) = source_nodes_cache().lock()
    {
        sync_source_nodes_generation(&mut cache);
        if cache.entries.len() >= MAX_SOURCE_NODES_CACHE_ENTRIES {
            cache.entries.clear();
        }
        cache.entries.insert(
            key,
            CachedSourceNodes {
                updated_at,
                nodes: Arc::clone(&arc_nodes),
            },
        );
    }
    arc_nodes
}

fn load_sources_with_cached_nodes(
    db: &GuardDatabase,
    sources_meta: &[AggSourceRow],
    ids: &[i64],
) -> Vec<(AggSourceRow, Arc<Vec<StoredNode>>)> {
    let mut out = Vec::with_capacity(ids.len());
    let mut missing_ids = Vec::new();
    let db_id = db.instance_id();
    let meta_map: HashMap<i64, &AggSourceRow> =
        sources_meta.iter().map(|source| (source.id, source)).collect();
    if let Ok(mut cache) = source_nodes_cache().lock() {
        sync_source_nodes_generation(&mut cache);
        for id in ids {
            let Some(meta) = meta_map.get(id) else {
                continue;
            };
            if let Some(entry) = cache.entries.get(&(db_id, *id))
                && entry.updated_at == meta.updated_at
            {
                out.push(((*meta).clone(), Arc::clone(&entry.nodes)));
            } else {
                missing_ids.push(*id);
            }
        }
    } else {
        missing_ids.extend(ids.iter().copied());
    }
    if !missing_ids.is_empty() {
        let generation = current_mutation_gen();
        let rows = db
            .with_conn(|conn| list_sources_for_ids_conn(conn, &missing_ids, true))
            .unwrap_or_default();
        let mut to_cache = Vec::with_capacity(rows.len());
        for mut row in rows {
            let nodes = Arc::new(std::mem::take(&mut row.nodes));
            to_cache.push((row.id, row.updated_at, Arc::clone(&nodes)));
            out.push((row, nodes));
        }
        if current_mutation_gen() == generation
            && let Ok(mut cache) = source_nodes_cache().lock()
        {
            sync_source_nodes_generation(&mut cache);
            if cache.entries.len() + to_cache.len() > MAX_SOURCE_NODES_CACHE_ENTRIES {
                cache.entries.clear();
            }
            for (id, updated_at, nodes) in to_cache {
                cache.entries.insert(
                    (db_id, id),
                    CachedSourceNodes { updated_at, nodes },
                );
            }
        }
    }
    out
}

fn map_source_meta_row(row: &Row<'_>) -> rusqlite::Result<AggSourceRow> {
    Ok(AggSourceRow {
        id: row.get(0)?,
        name: row.get(1)?,
        url: crate::secure_store::decrypt_current(&row.get::<_, String>(2)?),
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
        nodes: Vec::new(),
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
        refresh_interval_minutes: row.get(18)?,
        pause_refresh: row.get::<_, i64>(19)? != 0,
    })
}

fn map_source_row(row: &Row<'_>) -> rusqlite::Result<AggSourceRow> {
    let nodes_raw: String = row.get(16)?;
    Ok(AggSourceRow {
        id: row.get(0)?,
        name: row.get(1)?,
        url: crate::secure_store::decrypt_current(&row.get::<_, String>(2)?),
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
        refresh_interval_minutes: row.get(19)?,
        pause_refresh: row.get::<_, i64>(20)? != 0,
    })
}

fn map_profile_row(row: &Row<'_>) -> rusqlite::Result<AggProfileRow> {
    let source_ids_raw: String = row.get(6)?;
    let node_sort: String = row.get(12)?;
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
        prefix_source_name: row.get::<_, i64>(10)? != 0,
        dedup_nodes: row.get::<_, i64>(11)? != 0,
        node_sort: normalize_node_sort(&node_sort).to_string(),
        rule_config_url: row.get(13)?,
        last_access_at: row.get(14)?,
        access_count: row.get(15)?,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
        rename_nodes: row.get::<_, i64>(18)? != 0,
        keep_node_traits: row.get::<_, i64>(19)? != 0,
    })
}

pub fn sanitize_rule_config_url(raw: Option<&str>) -> Result<String, String> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 2048 {
        return Err("规则链接过长（最多 2048 个字符）".into());
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err("规则链接不能包含空白或控制字符".into());
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let parsed = Url::parse(trimmed).map_err(|_| "规则链接格式不正确".to_string())?;
        if parsed.host_str().is_none() {
            return Err("规则链接格式不正确".into());
        }
        return Ok(trimmed.to_string());
    }
    if trimmed.starts_with(crate::builtin_rules::BUILTIN_RULE_ROUTE_PREFIX) {
        if trimmed.contains("..") || trimmed.contains('?') || trimmed.contains('#') {
            return Err("规则链接格式不正确".into());
        }
        let valid_builtin = crate::builtin_rules::rule_from_route_path(trimmed).is_some();
        let valid_dynamic = crate::rule_center::dynamic_rule_id_from_route_path(trimmed).is_some();
        if valid_builtin || valid_dynamic {
            return Ok(trimmed.to_string());
        }
        return Err("规则链接格式不正确".into());
    }
    Err("请选择有效的分流规则，或输入 http:// / https:// 规则地址".into())
}

fn normalize_node_sort(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "region" => "region",
        "name" => "name",
        _ => "default",
    }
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

fn get_source_conn(conn: &Connection, id: i64) -> rusqlite::Result<Option<AggSourceRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SOURCE_META_COLUMNS} FROM agg_sources WHERE id = ?1"
    ))?;
    let mut rows = stmt.query_map([id], map_source_meta_row)?;
    rows.next().transpose()
}

fn list_sources_meta_conn(conn: &Connection) -> rusqlite::Result<Vec<AggSourceRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SOURCE_META_COLUMNS} FROM agg_sources ORDER BY sort_order ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], map_source_meta_row)?;
    rows.collect()
}

fn list_sources_for_ids_conn(
    conn: &Connection,
    ids: &[i64],
    with_nodes: bool,
) -> rusqlite::Result<Vec<AggSourceRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let columns = if with_nodes {
        SOURCE_COLUMNS
    } else {
        SOURCE_META_COLUMNS
    };
    let placeholders = vec!["?"; ids.len()].join(",");
    let mut stmt = conn.prepare(&format!(
        "SELECT {columns} FROM agg_sources WHERE id IN ({placeholders})"
    ))?;
    if with_nodes {
        let rows = stmt.query_map(
            rusqlite::params_from_iter(ids.iter().copied()),
            map_source_row,
        )?;
        return rows.collect();
    }
    let rows = stmt.query_map(
        rusqlite::params_from_iter(ids.iter().copied()),
        map_source_meta_row,
    )?;
    rows.collect()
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
    rows.next().transpose()
}

fn get_profile_by_token_conn(
    conn: &Connection,
    token: &str,
) -> rusqlite::Result<Option<AggProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROFILE_COLUMNS} FROM agg_profiles WHERE token = ?1"
    ))?;
    let mut rows = stmt.query_map([token], map_profile_row)?;
    rows.next().transpose()
}

pub fn list_sources_meta(db: &GuardDatabase) -> rusqlite::Result<Vec<AggSourceRow>> {
    db.with_conn(list_sources_meta_conn)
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

#[allow(clippy::too_many_arguments)]
fn insert_source_conn(
    conn: &Connection,
    name: &str,
    url: &str,
    user_agent: &str,
    note: &str,
    enabled: bool,
    pause_refresh: bool,
    refresh_interval_minutes: i64,
    now: i64,
) -> rusqlite::Result<AggSourceRow> {
    let sort_order = next_sort_order(conn, "agg_sources")?;
    conn.execute(
        "INSERT INTO agg_sources (name, url, user_agent, note, enabled, sort_order, refresh_interval_minutes, created_at, updated_at, pause_refresh) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            name,
            crate::secure_store::encrypt_current(url),
            user_agent,
            note,
            if enabled { 1 } else { 0 },
            sort_order,
            refresh_interval_minutes,
            now,
            now,
            if pause_refresh { 1 } else { 0 }
        ],
    )?;
    let id = conn.last_insert_rowid();
    bump_mutation_gen();
    get_source_conn(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn update_source_conn(
    conn: &Connection,
    row: &AggSourceRow,
    now: i64,
) -> rusqlite::Result<AggSourceRow> {
    conn.execute(
        "UPDATE agg_sources SET name = ?1, url = ?2, user_agent = ?3, note = ?4, enabled = ?5, refresh_interval_minutes = ?6, updated_at = ?7, pause_refresh = ?8 WHERE id = ?9",
        params![
            row.name,
            crate::secure_store::encrypt_current(&row.url),
            row.user_agent,
            row.note,
            if row.enabled { 1 } else { 0 },
            row.refresh_interval_minutes,
            now,
            if row.pause_refresh { 1 } else { 0 },
            row.id
        ],
    )?;
    bump_mutation_gen();
    get_source_conn(conn, row.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn clear_source_cache_conn(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE agg_sources SET last_fetch_at = NULL, last_status = '', last_error = '', format = '', node_count = 0, upload = NULL, download = NULL, total = NULL, expire_at = NULL, nodes_json = '[]' WHERE id = ?1",
        [id],
    )?;
    bump_mutation_gen();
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
    bump_mutation_gen();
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
    bump_mutation_gen();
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
    if changed > 0 {
        bump_mutation_gen();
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
    Ok(format!("{}{}", &base[..TOKEN_LEN - 4], now_ms() % 10_000))
}

fn valid_token(raw: &str) -> bool {
    let value = raw.trim();
    (16..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[allow(clippy::too_many_arguments)]
fn insert_profile_conn(
    conn: &Connection,
    name: &str,
    description: &str,
    source_ids: &[i64],
    include_keywords: &str,
    exclude_keywords: &str,
    region_groups: bool,
    prefix_source_name: bool,
    dedup_nodes: bool,
    rename_nodes: bool,
    keep_node_traits: bool,
    node_sort: &str,
    rule_config_url: &str,
    enabled: bool,
    now: i64,
) -> rusqlite::Result<AggProfileRow> {
    let token = create_unique_token(conn)?;
    let sort_order = next_sort_order(conn, "agg_profiles")?;
    let source_ids_json = serde_json::to_string(source_ids).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT INTO agg_profiles (name, description, token, enabled, sort_order, source_ids_json, include_keywords, exclude_keywords, region_groups, prefix_source_name, dedup_nodes, node_sort, rule_config_url, created_at, updated_at, rename_nodes, keep_node_traits) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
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
            if prefix_source_name { 1 } else { 0 },
            if dedup_nodes { 1 } else { 0 },
            normalize_node_sort(node_sort),
            rule_config_url,
            now,
            now,
            if rename_nodes { 1 } else { 0 },
            if keep_node_traits { 1 } else { 0 }
        ],
    )?;
    let id = conn.last_insert_rowid();
    bump_mutation_gen();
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
        "UPDATE agg_profiles SET name = ?1, description = ?2, enabled = ?3, source_ids_json = ?4, include_keywords = ?5, exclude_keywords = ?6, region_groups = ?7, prefix_source_name = ?8, dedup_nodes = ?9, node_sort = ?10, rule_config_url = ?11, updated_at = ?12, rename_nodes = ?13, keep_node_traits = ?14 WHERE id = ?15",
        params![
            row.name,
            row.description,
            if row.enabled { 1 } else { 0 },
            source_ids_json,
            row.include_keywords,
            row.exclude_keywords,
            if row.region_groups { 1 } else { 0 },
            if row.prefix_source_name { 1 } else { 0 },
            if row.dedup_nodes { 1 } else { 0 },
            normalize_node_sort(&row.node_sort),
            row.rule_config_url,
            now,
            if row.rename_nodes { 1 } else { 0 },
            if row.keep_node_traits { 1 } else { 0 },
            row.id
        ],
    )?;
    bump_mutation_gen();
    get_profile_conn(conn, row.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn reorder_table_conn(conn: &Connection, table: &str, ids: &[i64]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (index, id) in ids.iter().enumerate() {
        tx.execute(
            &format!("UPDATE {table} SET sort_order = ?1 WHERE id = ?2"),
            params![(index + 1) as i64, id],
        )?;
    }
    tx.commit()?;
    bump_mutation_gen();
    Ok(())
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
    // Disable short links bound to the old token so dead links stop counting as issued.
    let _ = conn.execute(
        "UPDATE short_links SET enabled = 0, updated_at = ?1 WHERE agg_profile_id = ?2 AND enabled = 1",
        params![now, id],
    );
    get_profile_conn(conn, id)
}

fn delete_profile_conn(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    let changed = conn.execute("DELETE FROM agg_profiles WHERE id = ?1", [id])? > 0;
    if changed {
        let _ = conn.execute("DELETE FROM agg_access_logs WHERE profile_id = ?1", [id]);
        let _ = conn.execute(
            "UPDATE short_links SET agg_profile_id = NULL WHERE agg_profile_id = ?1",
            [id],
        );
        bump_mutation_gen();
    }
    Ok(changed)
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

fn validate_source_url(raw: &str, policy: OutboundPolicy) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请填写订阅链接".into());
    }
    if trimmed.len() > 2048 {
        return Err("订阅链接最多 2048 个字符".into());
    }
    if trimmed.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("订阅链接不能包含空白或控制字符".into());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "订阅链接格式不正确".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("订阅链接仅支持 http 或 https".into());
    }
    if parsed.host_str().unwrap_or("").trim().is_empty() {
        return Err("订阅链接缺少主机名".into());
    }
    crate::net_guard::validate_url_syntax(&parsed, policy)
        .map_err(|err| err.message().to_string())?;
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
    if url.trim() == crate::secure_store::HIDDEN_URL {
        return String::new();
    }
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

async fn fetch_source_remote(
    source: &AggSourceRow,
    outbound: &OutboundClient,
) -> Result<FetchedSource, String> {
    let url = outbound
        .validate_target(&source.url)
        .map_err(|err| err.message().to_string())?;
    outbound
        .check_resolved(&url)
        .await
        .map_err(|err| err.message().to_string())?;
    let user_agent = if source.user_agent.trim().is_empty() {
        DEFAULT_SOURCE_UA
    } else {
        source.user_agent.trim()
    };
    let response = outbound
        .get(&url)
        .map_err(|err| err.message().to_string())?
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .header(reqwest::header::USER_AGENT, user_agent)
        .header(reqwest::header::ACCEPT, "*/*")
        .send()
        .await
        .map_err(|err| {
            if err.is_timeout() {
                "订阅请求超时".to_string()
            } else {
                format!("订阅请求失败：{err}", err = err.without_url())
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
        .map_err(|err| format!("读取订阅响应失败：{}", err.without_url()))?;
    if body.len() > MAX_SOURCE_BODY_BYTES {
        return Err("订阅内容过大（超过 8 MB）".into());
    }
    let body_vec = body.to_vec();
    let parse_result = tokio::task::spawn_blocking(move || {
        let outcome = parse_subscription_nodes(&body_vec, content_type.as_deref());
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
        Ok((outcome.format, nodes))
    })
    .await
    .map_err(|_| "订阅解析任务异常".to_string())??;
    let (format, nodes) = parse_result;
    let userinfo = parse_subscription_userinfo(userinfo_header.as_deref());
    Ok(FetchedSource {
        format,
        nodes,
        userinfo,
    })
}

async fn refresh_source_inner(
    state: &AppState,
    source: &AggSourceRow,
) -> Result<AggSourceRow, String> {
    let key = (state.db.instance_id(), source.id, source.updated_at);
    let mut rx = None;
    let tx = {
        let mut map = inflight_refreshes()
            .lock()
            .map_err(|_| "刷新状态锁异常".to_string())?;
        if let Some(existing) = map.get(&key) {
            rx = Some(existing.subscribe());
            None
        } else {
            let (tx, _) = tokio::sync::broadcast::channel(16);
            map.insert(key, tx.clone());
            Some(tx)
        }
    };
    if let Some(mut receiver) = rx {
        return match receiver.recv().await {
            Ok(result) => result,
            Err(_) => get_source(&state.db, source.id)
                .map_err(|err| err.to_string())?
                .ok_or_else(|| "订阅源不存在".to_string()),
        };
    }
    let mut guard = InflightGuard {
        key,
        sender: tx.clone(),
    };
    let expected_updated_at = source.updated_at;
    let now = now_ms();
    let result = match fetch_source_remote(source, &state.outbound).await {
        Ok(mut fetched) => {
            enrich_node_regions(state, &mut fetched.nodes).await;
            state
                .db
                .with_conn(|conn| {
                    if let Some(current) = get_source_conn(conn, source.id)?
                        && current.updated_at != expected_updated_at
                    {
                        return Ok(current);
                    }
                    save_source_success_conn(
                        conn,
                        source.id,
                        now,
                        &fetched.format,
                        &fetched.nodes,
                        fetched.userinfo.as_ref(),
                    )
                })
                .map_err(|err| format!("保存订阅结果失败：{err}"))
        }
        Err(error) => state
            .db
            .with_conn(|conn| {
                if let Some(current) = get_source_conn(conn, source.id)?
                    && current.updated_at != expected_updated_at
                {
                    return Ok(current);
                }
                save_source_error_conn(conn, source.id, now, &error)
            })
            .map_err(|err| format!("保存订阅状态失败：{err}")),
    };
    if let Some(sender) = guard.sender.take() {
        let _ = sender.send(result.clone());
    }
    drop(guard);
    result
}

fn keyword_tokens(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in raw.split(['|', ',', '，', ';', '；', '\n', '\r']) {
        let token = token.trim().to_lowercase();
        if !token.is_empty() && !out.contains(&token) {
            out.push(token);
        }
    }
    out
}

fn lower_if_needed(value: &str) -> Cow<'_, str> {
    if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(value.to_lowercase())
    } else {
        Cow::Borrowed(value)
    }
}

fn is_info_node_name(name: &str) -> bool {
    let lower = lower_if_needed(name);
    INFO_NODE_TOKENS.iter().any(|token| lower.contains(token))
}

fn node_passes_filters(name: &str, include: &[String], exclude: &[String]) -> bool {
    if is_info_node_name(name) {
        return false;
    }
    let lower = lower_if_needed(name);
    if !include.is_empty() && !include.iter().any(|token| lower.contains(token)) {
        return false;
    }
    if exclude.iter().any(|token| lower.contains(token)) {
        return false;
    }
    true
}

/// 名称判断不出地区时优先使用刷新阶段缓存的服务器归属地（detail.sgRegion）。
fn classify_node_region(node: &StoredNode) -> (String, String, u32) {
    let (label, code, priority) = classify_region_full(&node.name);
    if code != "OTHER" {
        return (label, code, priority);
    }
    let Some(iso2) = node.detail.get("sgRegion").and_then(Value::as_str) else {
        return (label, code, priority);
    };
    let Some(region) = crate::regions::region_by_iso2(iso2) else {
        return (label, code, priority);
    };
    let region_label = AGG_REGION_GROUPS
        .iter()
        .find(|(code, _)| *code == region.iso2)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| format!("{} {}", region.flag, region.name_zh));
    (region_label, region.iso2.clone(), region.priority)
}

/// 刷新订阅源时，仅对名称无法判断地区的节点做一次归属地查询，并把结果写回节点缓存。
async fn enrich_node_regions(state: &AppState, nodes: &mut [StoredNode]) {
    let settings = state.get_settings();
    if !settings.region_policy_geo_fallback || settings.geo_mode.trim().eq_ignore_ascii_case("off") {
        return;
    }
    let mut candidates: Vec<String> = Vec::new();
    for node in nodes.iter() {
        if classify_region_full(&node.name).1 != "OTHER" {
            continue;
        }
        let server = node.server.trim();
        if server.is_empty() || candidates.iter().any(|item| item == server) {
            continue;
        }
        candidates.push(server.to_string());
    }
    if candidates.is_empty() {
        return;
    }
    let budget = std::time::Duration::from_millis(crate::node_geo::ENRICH_TIMEOUT_MS);
    let Ok(enrichment) = tokio::time::timeout(
        budget,
        state.node_geo.enrich(&candidates, &state.geo, &settings),
    )
    .await
    else {
        return;
    };
    for node in nodes.iter_mut() {
        if classify_region_full(&node.name).1 != "OTHER" {
            continue;
        }
        let Some(decision) = enrichment.decisions.get(node.server.trim()) else {
            continue;
        };
        let Some(iso2) = decision.iso2.as_deref() else {
            continue;
        };
        if crate::regions::region_by_iso2(iso2).is_none() {
            continue;
        }
        if !node.detail.is_object() {
            node.detail = Value::Object(Default::default());
        }
        if let Some(map) = node.detail.as_object_mut() {
            map.insert("sgRegion".into(), Value::String(iso2.to_string()));
        }
    }
}

fn classify_region_full(name: &str) -> (String, String, u32) {
    if let Some(matched) = crate::regions::classify_name(name) {
        let region = matched.region;
        let label = AGG_REGION_GROUPS
            .iter()
            .find(|(iso2, _)| *iso2 == region.iso2)
            .map(|(_, label)| (*label).to_string())
            .unwrap_or_else(|| format!("{} {}", region.flag, region.name_zh));
        return (label, region.iso2.clone(), region.priority);
    }
    ("🌐 其他节点".into(), "OTHER".into(), u32::MAX)
}

#[allow(dead_code)]
fn classify_region(name: &str) -> String {
    classify_region_full(name).0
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
    let is_reserved = reserved
        .iter()
        .any(|entry| base.eq_ignore_ascii_case(entry));
    let mut candidate = if is_reserved {
        format!("{base} 节点")
    } else {
        base.clone()
    };
    let mut index = 2usize;
    loop {
        let key = lower_if_needed(&candidate).into_owned();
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

#[derive(Clone)]
struct BuiltNodeMeta {
    name: String,
    protocol: String,
    server: String,
    port: Option<u16>,
    region: String,
    region_code: String,
    region_priority: u32,
    network: String,
    tls: bool,
    source_id: i64,
    source_name: String,
    raw_uri: Option<String>,
}

struct BuiltProfile {
    proxies: Vec<(String, Value)>,
    meta: Vec<BuiltNodeMeta>,
    region_groups: Vec<(String, Vec<String>)>,
    total_raw: usize,
    filtered_out_count: usize,
    deduped_count: usize,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct NodeTraitRule {
    label: String,
    keywords: Vec<String>,
}

fn node_trait_rules() -> &'static [NodeTraitRule] {
    static DATA: std::sync::OnceLock<Vec<NodeTraitRule>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| serde_json::from_str(include_str!("node_traits.json")).unwrap_or_default())
}

/// 从原始节点名提取至多两个优质关键词（按词表优先级）。
fn node_traits(name: &str) -> Vec<&'static str> {
    let lower = name.to_lowercase();
    let mut hits: Vec<&'static str> = Vec::new();
    for rule in node_trait_rules() {
        if rule
            .keywords
            .iter()
            .any(|keyword| lower.contains(&keyword.to_lowercase()))
        {
            hits.push(rule.label.as_str());
        }
    }
    hits.truncate(2);
    hits
}

/// 按「地区 + 地区内序号（+ 特性词）」重写节点名；同一地区的序号各自从 01 开始，重名追加 -2/-3。
fn apply_auto_rename(entries: &mut [(Value, BuiltNodeMeta)], keep_traits: bool) {
    if entries.is_empty() {
        return;
    }
    let mut totals: HashMap<String, usize> = HashMap::new();
    for (_, meta) in entries.iter() {
        let region = meta.region.trim();
        let region = if region.is_empty() { "节点" } else { region };
        *totals.entry(region.to_string()).or_default() += 1;
    }
    let mut counters: HashMap<String, usize> = HashMap::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (proxy, meta) in entries.iter_mut() {
        let region = meta.region.trim();
        let region = if region.is_empty() { "节点" } else { region };
        let index = {
            let counter = counters.entry(region.to_string()).or_insert(0);
            *counter += 1;
            *counter
        };
        let width = totals
            .get(region)
            .copied()
            .unwrap_or(1)
            .to_string()
            .len()
            .max(2);
        let mut base = format!("{region} {index:0width$}");
        if keep_traits {
            let traits = node_traits(&meta.name);
            if !traits.is_empty() {
                base.push_str(" · ");
                base.push_str(&traits.join(" · "));
            }
        }
        let mut unique = base.clone();
        let mut suffix = 2;
        while used.contains(&unique) {
            unique = format!("{base}-{suffix}");
            suffix += 1;
        }
        used.insert(unique.clone());
        meta.name = unique.clone();
        if let Some(obj) = proxy.as_object_mut() {
            obj.insert("name".into(), Value::String(unique));
        }
    }
}

fn proxy_network_label(proxy: &Value) -> String {
    proxy
        .as_object()
        .and_then(|obj| obj.get("network"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
}

fn proxy_tls_enabled(proxy: &Value) -> bool {
    let Some(obj) = proxy.as_object() else {
        return false;
    };
    let kind = obj
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(kind.as_str(), "trojan" | "hysteria2" | "hy2" | "tuic" | "anytls") {
        return true;
    }
    json_bool(obj.get("tls"))
        || obj
            .get("sni")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        || obj
            .get("servername")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
}

fn source_node_network_and_tls(node: &StoredNode, proxy: Option<&Value>) -> (String, bool) {
    if let Some(proxy) = proxy {
        return (proxy_network_label(proxy), proxy_tls_enabled(proxy));
    }
    let Some(obj) = node.detail.as_object() else {
        return (String::new(), false);
    };
    let (tls, _, _) = json_tls_enabled(obj);
    let (network, _, _, _) = json_transport_map(obj);
    let network = if network == "tcp" {
        String::new()
    } else {
        network
    };
    let proto = node.protocol.to_ascii_lowercase();
    let tls_final =
        tls || matches!(proto.as_str(), "trojan" | "hysteria2" | "hy2" | "tuic" | "anytls");
    (network, tls_final)
}

fn node_dedup_key(protocol: &str, server: &str, port: Option<u16>) -> Option<(String, String, u16)> {
    let server = server.trim().to_ascii_lowercase();
    let port = port?;
    if server.is_empty() {
        return None;
    }
    Some((protocol.trim().to_ascii_lowercase(), server, port))
}

fn build_profile_from_sources<'a>(
    profile: &AggProfileRow,
    sources: impl IntoIterator<Item = (&'a AggSourceRow, &'a [StoredNode])>,
) -> BuiltProfile {
    let include = keyword_tokens(&profile.include_keywords);
    let exclude = keyword_tokens(&profile.exclude_keywords);
    let source_map: HashMap<i64, (&AggSourceRow, &[StoredNode])> = sources
        .into_iter()
        .map(|(source, nodes)| (source.id, (source, nodes)))
        .collect();
    let mut seen_endpoints: HashSet<(String, String, u16)> = HashSet::new();
    let mut used_names = HashSet::new();
    let mut entries: Vec<(Value, BuiltNodeMeta)> = Vec::new();
    let mut total_raw = 0usize;
    let mut filtered_out_count = 0usize;
    let mut deduped_count = 0usize;

    for source_id in &profile.source_ids {
        let Some(&(source, nodes)) = source_map.get(source_id) else {
            continue;
        };
        if !source.enabled {
            continue;
        }
        for node in nodes {
            total_raw += 1;
            if !node_passes_filters(&node.name, &include, &exclude) {
                filtered_out_count += 1;
                continue;
            }
            let Some((_name, mut proxy)) = clash_proxy_from_node(node) else {
                filtered_out_count += 1;
                continue;
            };
            let Some(map) = proxy.as_object_mut() else {
                filtered_out_count += 1;
                continue;
            };
            let protocol = map
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or(&node.protocol)
                .to_ascii_lowercase();
            let server = map
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or(&node.server)
                .to_string();
            let port = map
                .get("port")
                .and_then(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()))
                .or(node.port);
            if profile.dedup_nodes
                && let Some(key) = node_dedup_key(&protocol, &server, port)
                && !seen_endpoints.insert(key)
            {
                deduped_count += 1;
                continue;
            }
            let display_base = if profile.prefix_source_name && !source.name.trim().is_empty() {
                format!("[{}] {}", source.name.trim(), node.name.trim())
            } else {
                node.name.clone()
            };
            let name = unique_node_name(&display_base, &mut used_names);
            map.insert("name".into(), Value::String(name.clone()));
            let (region, region_code, region_priority) = classify_node_region(node);
            let network = proxy_network_label(&proxy);
            let tls = proxy_tls_enabled(&proxy);
            let raw_uri = node
                .detail
                .as_object()
                .and_then(|obj| obj.get("uri"))
                .and_then(Value::as_str)
                .map(str::to_string);
            entries.push((
                proxy,
                BuiltNodeMeta {
                    name,
                    protocol,
                    server,
                    port,
                    region,
                    region_code,
                    region_priority,
                    network,
                    tls,
                    source_id: source.id,
                    source_name: source.name.clone(),
                    raw_uri,
                },
            ));
        }
    }

    match normalize_node_sort(&profile.node_sort) {
        "region" => {
            entries.sort_by(|a, b| {
                a.1.region_priority
                    .cmp(&b.1.region_priority)
                    .then_with(|| a.1.region.cmp(&b.1.region))
                    .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
            });
        }
        "name" => {
            entries.sort_by_key(|a| a.1.name.to_lowercase());
        }
        _ => {}
    }

    if profile.rename_nodes {
        apply_auto_rename(&mut entries, profile.keep_node_traits);
    }

    let mut region_map: HashMap<String, (u32, Vec<String>)> = HashMap::new();
    let mut proxies = Vec::with_capacity(entries.len());
    let mut meta = Vec::with_capacity(entries.len());
    for (proxy, item_meta) in entries {
        region_map
            .entry(item_meta.region.clone())
            .or_insert_with(|| (item_meta.region_priority, Vec::new()))
            .1
            .push(item_meta.name.clone());
        proxies.push((item_meta.name.clone(), proxy));
        meta.push(item_meta);
    }

    let mut region_groups_with_priority: Vec<(u32, String, Vec<String>)> = region_map
        .into_iter()
        .map(|(label, (priority, names))| (priority, label, names))
        .collect();
    region_groups_with_priority.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let region_groups = region_groups_with_priority
        .into_iter()
        .map(|(_, label, names)| (label, names))
        .collect();

    BuiltProfile {
        proxies,
        meta,
        region_groups,
        total_raw,
        filtered_out_count,
        deduped_count,
    }
}

#[cfg(test)]
fn build_profile(profile: &AggProfileRow, sources: &[AggSourceRow]) -> BuiltProfile {
    build_profile_from_sources(
        profile,
        sources.iter().map(|source| (source, source.nodes.as_slice())),
    )
}

fn encode_base64_standard(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_ALPHABET[(n >> 18) & 0x3f] as char);
        out.push(BASE64_ALPHABET[(n >> 12) & 0x3f] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[(n >> 6) & 0x3f] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[n & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn percent_encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn format_host_port(server: &str, port: u16) -> String {
    if server.contains(':') && !server.starts_with('[') {
        format!("[{server}]:{port}")
    } else {
        format!("{server}:{port}")
    }
}

fn rewrite_uri_fragment(uri: &str, name: &str) -> String {
    let trimmed = uri.trim();
    if trimmed.to_ascii_lowercase().starts_with("vmess://") {
        let rest = trimmed.split_once("://").map(|(_, r)| r).unwrap_or("");
        let rest = rest.split('#').next().unwrap_or(rest);
        if let Some(decoded) = decode_base64_loose(rest)
            && let Ok(mut obj) = serde_json::from_slice::<JsonMap<String, Value>>(&decoded)
        {
            obj.insert("ps".into(), Value::String(name.to_string()));
            if let Ok(encoded) = serde_json::to_vec(&obj) {
                return format!("vmess://{}", encode_base64_standard(&encoded));
            }
        }
        return trimmed.to_string();
    }
    let base = trimmed.split('#').next().unwrap_or(trimmed);
    format!("{}#{}", base, percent_encode_component(name))
}

fn proxy_to_uri(name: &str, proxy: &Value, raw_uri: Option<&str>) -> Option<String> {
    if let Some(uri) = raw_uri {
        return Some(rewrite_uri_fragment(uri, name));
    }
    let obj = proxy.as_object()?;
    let kind = obj.get("type").and_then(Value::as_str)?.to_ascii_lowercase();
    let server = json_string(obj, &["server"])?;
    let port = json_port(obj, &["port"])?;
    let host_port = format_host_port(&server, port);
    let fragment = percent_encode_component(name);
    match kind.as_str() {
        "ss" => {
            let cipher = json_string(obj, &["cipher"])?;
            let secret = json_string(obj, &[PASSWORD_KEY])?;
            let cred = encode_base64_standard(format!("{cipher}:{secret}").as_bytes());
            Some(format!("ss://{cred}@{host_port}#{fragment}"))
        }
        "vmess" => {
            let uuid = json_string(obj, &["uuid"])?;
            let mut doc = JsonMap::new();
            doc.insert("v".into(), Value::String("2".into()));
            doc.insert("ps".into(), Value::String(name.to_string()));
            doc.insert("add".into(), Value::String(server));
            doc.insert("port".into(), Value::String(port.to_string()));
            doc.insert("id".into(), Value::String(uuid));
            let aid = obj
                .get("alterId")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .to_string();
            doc.insert("aid".into(), Value::String(aid));
            doc.insert(
                "scy".into(),
                Value::String(json_string(obj, &["cipher"]).unwrap_or_else(|| "auto".into())),
            );
            let network = json_string(obj, &["network"]).unwrap_or_else(|| "tcp".into());
            doc.insert("net".into(), Value::String(network.clone()));
            if json_bool(obj.get("tls")) {
                doc.insert("tls".into(), Value::String("tls".into()));
            }
            if let Some(sni) = json_string(obj, &["servername", "sni"]) {
                doc.insert("sni".into(), Value::String(sni));
            }
            if network == "ws"
                && let Some(ws) = obj.get("ws-opts").and_then(Value::as_object)
            {
                if let Some(path) = json_string(ws, &["path"]) {
                    doc.insert("path".into(), Value::String(path));
                }
                if let Some(host) = ws
                    .get("headers")
                    .and_then(Value::as_object)
                    .and_then(|h| json_string(h, &["Host", "host"]))
                {
                    doc.insert("host".into(), Value::String(host));
                }
            }
            let raw = serde_json::to_vec(&doc).ok()?;
            Some(format!("vmess://{}", encode_base64_standard(&raw)))
        }
        "vless" => {
            let uuid = json_string(obj, &["uuid"])?;
            let mut params: Vec<String> = Vec::new();
            let network = json_string(obj, &["network"]).unwrap_or_else(|| "tcp".into());
            params.push(format!("type={}", percent_encode_component(&network)));
            if let Some(reality) = obj.get("reality-opts").and_then(Value::as_object) {
                params.push("security=reality".into());
                if let Some(pbk) = json_string(reality, &["public-key"]) {
                    params.push(format!("pbk={}", percent_encode_component(&pbk)));
                }
                if let Some(sid) = json_string(reality, &["short-id"]) {
                    params.push(format!("sid={}", percent_encode_component(&sid)));
                }
            } else if json_bool(obj.get("tls")) {
                params.push("security=tls".into());
            } else {
                params.push("security=none".into());
            }
            if let Some(sni) = json_string(obj, &["servername", "sni"]) {
                params.push(format!("sni={}", percent_encode_component(&sni)));
            }
            if let Some(flow) = json_string(obj, &["flow"]) {
                params.push(format!("flow={}", percent_encode_component(&flow)));
            }
            if let Some(fp) = json_string(obj, &["client-fingerprint"]) {
                params.push(format!("fp={}", percent_encode_component(&fp)));
            }
            if json_bool(obj.get("skip-cert-verify")) {
                params.push("allowInsecure=1".into());
            }
            if network == "ws"
                && let Some(ws) = obj.get("ws-opts").and_then(Value::as_object)
            {
                if let Some(path) = json_string(ws, &["path"]) {
                    params.push(format!("path={}", percent_encode_component(&path)));
                }
                if let Some(host) = ws
                    .get("headers")
                    .and_then(Value::as_object)
                    .and_then(|h| json_string(h, &["Host", "host"]))
                {
                    params.push(format!("host={}", percent_encode_component(&host)));
                }
            } else if network == "grpc"
                && let Some(grpc) = obj.get("grpc-opts").and_then(Value::as_object)
                && let Some(service) = json_string(grpc, &["grpc-service-name"])
            {
                params.push(format!("serviceName={}", percent_encode_component(&service)));
            }
            Some(format!(
                "vless://{}@{host_port}?{}#{fragment}",
                percent_encode_component(&uuid),
                params.join("&")
            ))
        }
        "trojan" => {
            let secret = json_string(obj, &[PASSWORD_KEY])?;
            let mut params: Vec<String> = Vec::new();
            if let Some(sni) = json_string(obj, &["sni", "servername"]) {
                params.push(format!("sni={}", percent_encode_component(&sni)));
            }
            if json_bool(obj.get("skip-cert-verify")) {
                params.push("allowInsecure=1".into());
            }
            if let Some(network) = json_string(obj, &["network"]) {
                params.push(format!("type={}", percent_encode_component(&network)));
            }
            let query = if params.is_empty() {
                String::new()
            } else {
                format!("?{}", params.join("&"))
            };
            Some(format!(
                "trojan://{}@{host_port}{query}#{fragment}",
                percent_encode_component(&secret)
            ))
        }
        "hysteria2" | "hy2" => {
            let secret = json_string(obj, &[PASSWORD_KEY])?;
            let mut params: Vec<String> = Vec::new();
            if let Some(sni) = json_string(obj, &["sni", "servername"]) {
                params.push(format!("sni={}", percent_encode_component(&sni)));
            }
            if json_bool(obj.get("skip-cert-verify")) {
                params.push("insecure=1".into());
            }
            if let Some(obfs) = json_string(obj, &["obfs"]) {
                params.push(format!("obfs={}", percent_encode_component(&obfs)));
            }
            if let Some(obfs_pw) = json_string(obj, &[OBFS_PASSWORD_KEY]) {
                params.push(format!(
                    "{OBFS_PASSWORD_KEY}={}",
                    percent_encode_component(&obfs_pw)
                ));
            }
            let query = if params.is_empty() {
                String::new()
            } else {
                format!("?{}", params.join("&"))
            };
            Some(format!(
                "hysteria2://{}@{host_port}{query}#{fragment}",
                percent_encode_component(&secret)
            ))
        }
        "tuic" => {
            let uuid = json_string(obj, &["uuid"])?;
            let secret = json_string(obj, &[PASSWORD_KEY]).unwrap_or_default();
            let auth = if secret.is_empty() {
                percent_encode_component(&uuid)
            } else {
                format!(
                    "{}:{}",
                    percent_encode_component(&uuid),
                    percent_encode_component(&secret)
                )
            };
            let mut params: Vec<String> = Vec::new();
            if let Some(sni) = json_string(obj, &["sni", "servername"]) {
                params.push(format!("sni={}", percent_encode_component(&sni)));
            }
            if json_bool(obj.get("skip-cert-verify")) {
                params.push("allow_insecure=1".into());
            }
            if let Some(cc) = json_string(obj, &["congestion-controller"]) {
                params.push(format!("congestion_controller={}", percent_encode_component(&cc)));
            }
            let query = if params.is_empty() {
                String::new()
            } else {
                format!("?{}", params.join("&"))
            };
            Some(format!("tuic://{auth}@{host_port}{query}#{fragment}"))
        }
        "anytls" => {
            let secret = json_string(obj, &[PASSWORD_KEY])?;
            let mut params: Vec<String> = Vec::new();
            if let Some(sni) = json_string(obj, &["sni", "servername"]) {
                params.push(format!("sni={}", percent_encode_component(&sni)));
            }
            if json_bool(obj.get("skip-cert-verify")) {
                params.push("insecure=1".into());
            }
            let query = if params.is_empty() {
                String::new()
            } else {
                format!("?{}", params.join("&"))
            };
            Some(format!(
                "anytls://{}@{host_port}{query}#{fragment}",
                percent_encode_component(&secret)
            ))
        }
        "socks5" | "http" => {
            let scheme = if kind == "http" && json_bool(obj.get("tls")) {
                "https"
            } else {
                kind.as_str()
            };
            let user = json_string(obj, &["username"]);
            let secret = json_string(obj, &[PASSWORD_KEY]);
            let auth = match (user, secret) {
                (Some(u), Some(p)) => {
                    format!(
                        "{}:{}@{host_port}",
                        percent_encode_component(&u),
                        percent_encode_component(&p)
                    )
                }
                (Some(u), None) => format!("{}@{host_port}", percent_encode_component(&u)),
                _ => host_port.clone(),
            };
            Some(format!("{scheme}://{auth}#{fragment}"))
        }
        _ => None,
    }
}

fn build_uri_lines(built: &BuiltProfile) -> String {
    built
        .proxies
        .iter()
        .zip(built.meta.iter())
        .filter_map(|((name, proxy), meta)| proxy_to_uri(name, proxy, meta.raw_uri.as_deref()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn aggregate_userinfo_header<'a>(
    sources: impl IntoIterator<Item = &'a AggSourceRow>,
) -> Option<String> {
    let mut upload = 0i64;
    let mut download = 0i64;
    let mut total = 0i64;
    let mut expire: Option<i64> = None;
    let mut has_traffic = false;
    for source in sources {
        if !source.enabled {
            continue;
        }
        if let Some(t) = source.total
            && t > 0
        {
            has_traffic = true;
            total = total.saturating_add(t);
            upload = upload.saturating_add(source.upload.unwrap_or(0).max(0));
            download = download.saturating_add(source.download.unwrap_or(0).max(0));
        }
        if let Some(e) = source.expire_at
            && e > 0
        {
            expire = Some(match expire {
                Some(current) => current.min(e),
                None => e,
            });
        }
    }
    if !has_traffic && expire.is_none() {
        return None;
    }
    let mut parts = Vec::new();
    if has_traffic {
        parts.push(format!("upload={upload}"));
        parts.push(format!("download={download}"));
        parts.push(format!("total={total}"));
    }
    if let Some(e) = expire {
        parts.push(format!("expire={e}"));
    }
    Some(parts.join("; "))
}

fn aggregate_update_interval_hours<'a>(
    sources: impl IntoIterator<Item = &'a AggSourceRow>,
    default_minutes: i64,
) -> i64 {
    let min_minutes = sources
        .into_iter()
        .filter(|s| s.enabled)
        .map(|s| effective_source_refresh_minutes(s, default_minutes))
        .min()
        .unwrap_or(default_minutes.max(60));
    (min_minutes.max(60) + 59) / 60
}

fn clash_proxy_to_singbox_outbound(name: &str, proxy: &Value) -> Option<Value> {
    let obj = proxy.as_object()?;
    let kind = obj.get("type").and_then(Value::as_str)?.to_ascii_lowercase();
    let server = json_string(obj, &["server"])?;
    let port = json_port(obj, &["port"])?;
    let mut out = JsonMap::new();
    out.insert("tag".into(), Value::String(name.to_string()));
    out.insert("server".into(), Value::String(server));
    out.insert("server_port".into(), Value::Number(port.into()));

    let apply_tls = |out: &mut JsonMap<String, Value>, force: bool| {
        let enabled = force || json_bool(obj.get("tls"));
        if !enabled {
            return;
        }
        let mut tls = JsonMap::new();
        tls.insert("enabled".into(), Value::Bool(true));
        if let Some(sni) = json_string(obj, &["servername", "sni"]) {
            tls.insert("server_name".into(), Value::String(sni));
        }
        if json_bool(obj.get("skip-cert-verify")) {
            tls.insert("insecure".into(), Value::Bool(true));
        }
        if let Some(alpn) = obj.get("alpn").and_then(Value::as_array) {
            let items: Vec<Value> = alpn.to_vec();
            if !items.is_empty() {
                tls.insert("alpn".into(), Value::Array(items));
            }
        }
        if let Some(fp) = json_string(obj, &["client-fingerprint"]) {
            tls.insert(
                "utls".into(),
                json!({ "enabled": true, "fingerprint": fp }),
            );
        }
        if let Some(reality) = obj.get("reality-opts").and_then(Value::as_object)
            && let Some(pbk) = json_string(reality, &["public-key"])
        {
            let mut r = JsonMap::new();
            r.insert("enabled".into(), Value::Bool(true));
            r.insert("public_key".into(), Value::String(pbk));
            if let Some(sid) = json_string(reality, &["short-id"]) {
                r.insert("short_id".into(), Value::String(sid));
            }
            tls.insert("reality".into(), Value::Object(r));
        }
        out.insert("tls".into(), Value::Object(tls));
    };

    let apply_transport = |out: &mut JsonMap<String, Value>| {
        let network = json_string(obj, &["network"])
            .unwrap_or_default()
            .to_ascii_lowercase();
        match network.as_str() {
            "ws" => {
                let mut tr = JsonMap::new();
                tr.insert("type".into(), Value::String("ws".into()));
                if let Some(ws) = obj.get("ws-opts").and_then(Value::as_object) {
                    if let Some(path) = json_string(ws, &["path"]) {
                        tr.insert("path".into(), Value::String(path));
                    }
                    if let Some(headers) = ws.get("headers").and_then(Value::as_object) {
                        tr.insert("headers".into(), Value::Object(headers.clone()));
                    }
                }
                out.insert("transport".into(), Value::Object(tr));
            }
            "grpc" => {
                let mut tr = JsonMap::new();
                tr.insert("type".into(), Value::String("grpc".into()));
                if let Some(grpc) = obj.get("grpc-opts").and_then(Value::as_object)
                    && let Some(service) = json_string(grpc, &["grpc-service-name"])
                {
                    tr.insert("service_name".into(), Value::String(service));
                }
                out.insert("transport".into(), Value::Object(tr));
            }
            "h2" | "http" => {
                let mut tr = JsonMap::new();
                tr.insert("type".into(), Value::String("http".into()));
                if let Some(h2) = obj.get("h2-opts").and_then(Value::as_object) {
                    if let Some(path) = json_string(h2, &["path"]) {
                        tr.insert("path".into(), Value::String(path));
                    }
                    if let Some(hosts) = h2.get("host") {
                        tr.insert("host".into(), hosts.clone());
                    }
                }
                out.insert("transport".into(), Value::Object(tr));
            }
            _ => {}
        }
    };

    match kind.as_str() {
        "ss" => {
            out.insert("type".into(), Value::String("shadowsocks".into()));
            out.insert("method".into(), Value::String(json_string(obj, &["cipher"])?));
            out.insert(
                PASSWORD_KEY.into(),
                Value::String(json_string(obj, &[PASSWORD_KEY])?),
            );
        }
        "vmess" => {
            out.insert("type".into(), Value::String("vmess".into()));
            out.insert("uuid".into(), Value::String(json_string(obj, &["uuid"])?));
            let cipher = json_string(obj, &["cipher"]).unwrap_or_else(|| "auto".into());
            out.insert("security".into(), Value::String(cipher));
            let aid = obj.get("alterId").and_then(Value::as_i64).unwrap_or(0).max(0);
            out.insert("alter_id".into(), Value::Number(aid.into()));
            apply_tls(&mut out, false);
            apply_transport(&mut out);
        }
        "vless" => {
            out.insert("type".into(), Value::String("vless".into()));
            out.insert("uuid".into(), Value::String(json_string(obj, &["uuid"])?));
            if let Some(flow) = json_string(obj, &["flow"]) {
                out.insert("flow".into(), Value::String(flow));
            }
            apply_tls(&mut out, false);
            apply_transport(&mut out);
        }
        "trojan" => {
            out.insert("type".into(), Value::String("trojan".into()));
            out.insert(
                PASSWORD_KEY.into(),
                Value::String(json_string(obj, &[PASSWORD_KEY])?),
            );
            apply_tls(&mut out, true);
            apply_transport(&mut out);
        }
        "hysteria2" | "hy2" => {
            out.insert("type".into(), Value::String("hysteria2".into()));
            out.insert(
                PASSWORD_KEY.into(),
                Value::String(json_string(obj, &[PASSWORD_KEY])?),
            );
            if let Some(obfs) = json_string(obj, &["obfs"]) {
                let mut o = JsonMap::new();
                o.insert("type".into(), Value::String(obfs));
                if let Some(pw) = json_string(obj, &[OBFS_PASSWORD_KEY]) {
                    o.insert(PASSWORD_KEY.into(), Value::String(pw));
                }
                out.insert("obfs".into(), Value::Object(o));
            }
            apply_tls(&mut out, true);
        }
        "tuic" => {
            out.insert("type".into(), Value::String("tuic".into()));
            out.insert("uuid".into(), Value::String(json_string(obj, &["uuid"])?));
            if let Some(pw) = json_string(obj, &[PASSWORD_KEY]) {
                out.insert(PASSWORD_KEY.into(), Value::String(pw));
            }
            if let Some(cc) = json_string(obj, &["congestion-controller"]) {
                out.insert("congestion_control".into(), Value::String(cc));
            }
            if let Some(mode) = json_string(obj, &["udp-relay-mode"]) {
                out.insert("udp_relay_mode".into(), Value::String(mode));
            }
            apply_tls(&mut out, true);
        }
        "anytls" => {
            out.insert("type".into(), Value::String("anytls".into()));
            out.insert(
                PASSWORD_KEY.into(),
                Value::String(json_string(obj, &[PASSWORD_KEY])?),
            );
            apply_tls(&mut out, true);
        }
        "socks5" | "socks" => {
            out.insert("type".into(), Value::String("socks".into()));
            if let Some(user) = json_string(obj, &["username"]) {
                out.insert("username".into(), Value::String(user));
            }
            if let Some(pw) = json_string(obj, &[PASSWORD_KEY]) {
                out.insert(PASSWORD_KEY.into(), Value::String(pw));
            }
        }
        "http" => {
            out.insert("type".into(), Value::String("http".into()));
            if let Some(user) = json_string(obj, &["username"]) {
                out.insert("username".into(), Value::String(user));
            }
            if let Some(pw) = json_string(obj, &[PASSWORD_KEY]) {
                out.insert(PASSWORD_KEY.into(), Value::String(pw));
            }
            apply_tls(&mut out, false);
        }
        _ => return None,
    }
    Some(Value::Object(out))
}

fn build_singbox_json(profile: &AggProfileRow, built: &BuiltProfile) -> String {
    let node_outbounds: Vec<Value> = built
        .proxies
        .iter()
        .filter_map(|(name, proxy)| clash_proxy_to_singbox_outbound(name, proxy))
        .collect();
    let node_tags: Vec<Value> = node_outbounds
        .iter()
        .filter_map(|item| item.get("tag").cloned())
        .collect();
    let tag_set: HashSet<String> = node_tags
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();

    let mut outbounds: Vec<Value> = Vec::new();
    let final_tag = if !node_tags.is_empty() {
        let select_tag = "🚀 节点选择";
        let auto_tag = "⚡ 自动选择";
        let mut select_members: Vec<Value> = vec![Value::String(auto_tag.into())];
        if profile.region_groups {
            for (region, names) in &built.region_groups {
                let members: Vec<Value> = names
                    .iter()
                    .filter(|n| tag_set.contains(*n))
                    .map(|n| Value::String(n.clone()))
                    .collect();
                if !members.is_empty() {
                    select_members.push(Value::String(region.clone()));
                }
            }
        } else {
            select_members.extend(node_tags.iter().cloned());
        }
        select_members.push(Value::String("direct".into()));
        outbounds.push(json!({
            "type": "selector",
            "tag": select_tag,
            "outbounds": select_members,
        }));
        outbounds.push(json!({
            "type": "urltest",
            "tag": auto_tag,
            "outbounds": node_tags,
            "url": "http://www.gstatic.com/generate_204",
            "interval": "5m",
            "tolerance": 50,
        }));
        if profile.region_groups {
            for (region, names) in &built.region_groups {
                let members: Vec<Value> = names
                    .iter()
                    .filter(|n| tag_set.contains(*n))
                    .map(|n| Value::String(n.clone()))
                    .collect();
                if !members.is_empty() {
                    outbounds.push(json!({
                        "type": "selector",
                        "tag": region,
                        "outbounds": members,
                    }));
                }
            }
        }
        select_tag
    } else {
        "direct"
    };
    outbounds.extend(node_outbounds);
    outbounds.push(json!({ "type": "direct", "tag": "direct" }));
    let doc = json!({
        "log": { "level": "info" },
        "outbounds": outbounds,
        "route": {
            "final": final_tag,
            "auto_detect_interface": true,
        },
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into())
}

fn build_clash_yaml(profile: &AggProfileRow, built: &BuiltProfile) -> String {
    fn insert_json(root: &mut serde_yaml::Mapping, key: &str, value: Value) {
        if let Ok(yaml_value) = serde_yaml::to_value(value) {
            root.insert(serde_yaml::Value::String(key.to_string()), yaml_value);
        }
    }
    let mut root = serde_yaml::Mapping::new();
    insert_json(&mut root, "mixed-port", json!(7890));
    insert_json(&mut root, "allow-lan", json!(false));
    insert_json(&mut root, "mode", json!("rule"));
    insert_json(&mut root, "log-level", json!("info"));
    let proxies: Vec<serde_yaml::Value> = built
        .proxies
        .iter()
        .filter_map(|(_, proxy)| serde_yaml::to_value(proxy).ok())
        .collect();
    root.insert(
        serde_yaml::Value::String("proxies".into()),
        serde_yaml::Value::Sequence(proxies),
    );
    let node_names: Vec<Value> = built
        .proxies
        .iter()
        .map(|(name, _)| Value::String(name.clone()))
        .collect();
    let mut groups: Vec<Value> = Vec::new();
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
    insert_json(&mut root, "proxy-groups", Value::Array(groups));
    let rules = if built.proxies.is_empty() {
        json!(["GEOIP,CN,DIRECT", "MATCH,DIRECT"])
    } else {
        json!(["GEOIP,CN,DIRECT", "MATCH,🚀 节点选择"])
    };
    insert_json(&mut root, "rules", rules);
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
        "pauseRefresh": row.pause_refresh,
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
        "refreshIntervalMinutes": row.refresh_interval_minutes,
    })
}

fn profile_summary_from_built(built: &BuiltProfile) -> ProfileSummary {
    ProfileSummary {
        node_count: built.proxies.len(),
        groups: built
            .region_groups
            .iter()
            .map(|(name, names)| (name.clone(), names.len()))
            .collect(),
    }
}

fn profile_source_count(profile: &AggProfileRow, sources_meta: &[AggSourceRow]) -> usize {
    profile
        .source_ids
        .iter()
        .filter(|id| {
            sources_meta
                .iter()
                .any(|source| source.id == **id && source.enabled)
        })
        .count()
}

fn profile_short_link_counts(db: &GuardDatabase, profile_id: i64, now: i64) -> (i64, i64) {
    db.list_short_links_by_agg_profile(profile_id)
        .map(|links| {
            let total = links.len() as i64;
            let active = links
                .iter()
                .filter(|link| link.enabled && link.expires_at > now)
                .count() as i64;
            (active, total)
        })
        .unwrap_or((0, 0))
}

fn profile_view(
    profile: &AggProfileRow,
    sources_meta: &[AggSourceRow],
    summary: &ProfileSummary,
    short_counts: (i64, i64),
) -> Value {
    let source_count = profile_source_count(profile, sources_meta);
    let (active_short_links, total_short_links) = short_counts;
    let issued_link_count = i64::from(profile.enabled) + active_short_links;
    let groups: Vec<Value> = if profile.region_groups {
        summary
            .groups
            .iter()
            .map(|(name, count)| json!({"name": name, "count": count}))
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
        "prefixSourceName": profile.prefix_source_name,
        "dedupNodes": profile.dedup_nodes,
        "renameNodes": profile.rename_nodes,
        "keepNodeTraits": profile.keep_node_traits,
        "nodeSort": profile.node_sort,
        "ruleConfigUrl": profile.rule_config_url,
        "nodeCount": summary.node_count,
        "groups": groups,
        "shortLinkCount": total_short_links,
        "activeShortLinkCount": active_short_links,
        "issuedLinkCount": issued_link_count,
        "lastAccessAt": profile.last_access_at,
        "accessCount": profile.access_count,
        "createdAt": profile.created_at,
        "updatedAt": profile.updated_at,
    })
}

fn cached_profile_summary(
    db: &GuardDatabase,
    profile: &AggProfileRow,
    sources_meta: &[AggSourceRow],
) -> ProfileSummary {
    let key = (db.instance_id(), profile.id);
    let fingerprint = profile_fingerprint(profile, sources_meta);
    if let Ok(mut cache) = profile_cache().lock() {
        sync_cache_generation(&mut cache);
        if let Some(entry) = cache.entries.get(&key)
            && entry.fingerprint == fingerprint
            && let Some(summary) = &entry.summary
        {
            return summary.clone();
        }
    }
    let generation = current_mutation_gen();
    let loaded = load_sources_with_cached_nodes(db, sources_meta, &profile.source_ids);
    let built = build_profile_from_sources(
        profile,
        loaded
            .iter()
            .map(|(source, nodes)| (source, nodes.as_slice())),
    );
    let summary = profile_summary_from_built(&built);
    if current_mutation_gen() == generation
        && let Ok(mut cache) = profile_cache().lock()
    {
        sync_cache_generation(&mut cache);
        let entry = cache.entries.entry(key).or_default();
        entry.fingerprint = fingerprint;
        entry.summary = Some(summary.clone());
        prune_profile_cache(&mut cache);
    }
    summary
}

fn batch_profile_summaries(
    db: &GuardDatabase,
    profiles: &[AggProfileRow],
    sources_meta: &[AggSourceRow],
) -> Vec<ProfileSummary> {
    let db_id = db.instance_id();
    let mut results: Vec<Option<ProfileSummary>> = vec![None; profiles.len()];
    let mut fingerprints: Vec<u64> = Vec::with_capacity(profiles.len());
    for (index, profile) in profiles.iter().enumerate() {
        let fingerprint = profile_fingerprint(profile, sources_meta);
        fingerprints.push(fingerprint);
        if let Ok(mut cache) = profile_cache().lock() {
            sync_cache_generation(&mut cache);
            if let Some(entry) = cache.entries.get(&(db_id, profile.id))
                && entry.fingerprint == fingerprint
                && let Some(summary) = &entry.summary
            {
                results[index] = Some(summary.clone());
            }
        }
    }
    if results.iter().any(Option::is_none) {
        let generation = current_mutation_gen();
        let mut needed_ids: Vec<i64> = Vec::new();
        for (index, profile) in profiles.iter().enumerate() {
            if results[index].is_some() {
                continue;
            }
            for id in &profile.source_ids {
                if !needed_ids.contains(id) {
                    needed_ids.push(*id);
                }
            }
        }
        let loaded = load_sources_with_cached_nodes(db, sources_meta, &needed_ids);
        let mut built_summaries: Vec<(usize, ProfileSummary)> = Vec::new();
        for (index, profile) in profiles.iter().enumerate() {
            if results[index].is_some() {
                continue;
            }
            let built = build_profile_from_sources(
                profile,
                loaded
                    .iter()
                    .map(|(source, nodes)| (source, nodes.as_slice())),
            );
            let summary = profile_summary_from_built(&built);
            results[index] = Some(summary.clone());
            built_summaries.push((index, summary));
        }
        if current_mutation_gen() == generation
            && let Ok(mut cache) = profile_cache().lock()
        {
            sync_cache_generation(&mut cache);
            for (index, summary) in built_summaries {
                let profile = &profiles[index];
                let entry = cache
                    .entries
                    .entry((db_id, profile.id))
                    .or_default();
                entry.fingerprint = fingerprints[index];
                entry.summary = Some(summary);
            }
            prune_profile_cache(&mut cache);
        }
    }
    results
        .into_iter()
        .map(|summary| summary.unwrap_or_default())
        .collect()
}

fn profile_filename(name: &str, fallback: &str, format: OutputFormat) -> String {
    crate::naming::profile_filename(name, fallback, format.ext())
}

fn cached_profile_output(
    db: &GuardDatabase,
    profile: &AggProfileRow,
    sources_meta: &[AggSourceRow],
    format: OutputFormat,
    default_refresh_minutes: i64,
) -> Result<PublicProfileOutput, String> {
    let key = (db.instance_id(), profile.id);
    let fingerprint = profile_fingerprint(profile, sources_meta);
    let cached = {
        let mut cache = profile_cache()
            .lock()
            .map_err(|_| "聚合缓存锁异常".to_string())?;
        sync_cache_generation(&mut cache);
        cache
            .entries
            .get(&key)
            .filter(|entry| entry.fingerprint == fingerprint)
            .and_then(|entry| entry.outputs.get(&format).cloned())
    };
    if let Some(output) = cached {
        return Ok(PublicProfileOutput {
            node_count: output.node_count,
            body: output.body.clone(),
            filename: output.filename.clone(),
            content_type: format.content_type(),
            userinfo: output.userinfo.clone(),
            update_interval_hours: output.update_interval_hours,
        });
    }
    let generation = current_mutation_gen();
    let loaded = load_sources_with_cached_nodes(db, sources_meta, &profile.source_ids);
    let built = build_profile_from_sources(
        profile,
        loaded
            .iter()
            .map(|(source, nodes)| (source, nodes.as_slice())),
    );
    let body = match format {
        OutputFormat::Clash => build_clash_yaml(profile, &built),
        OutputFormat::SingBox => build_singbox_json(profile, &built),
        OutputFormat::Uri => build_uri_lines(&built),
        OutputFormat::Base64 => encode_base64_standard(build_uri_lines(&built).as_bytes()),
    };
    let summary = profile_summary_from_built(&built);
    let node_count = summary.node_count;
    let filename = profile_filename(&profile.name, "", format);
    let active_sources: Vec<&AggSourceRow> = profile
        .source_ids
        .iter()
        .filter_map(|id| loaded.iter().find(|(s, _)| s.id == *id).map(|(s, _)| s))
        .collect();
    let userinfo = aggregate_userinfo_header(active_sources.iter().copied());
    let update_interval_hours =
        aggregate_update_interval_hours(active_sources.iter().copied(), default_refresh_minutes);
    if current_mutation_gen() == generation {
        let fresh_fingerprint = profile_fingerprint(
            profile,
            &loaded.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>(),
        );
        let mut cache = profile_cache()
            .lock()
            .map_err(|_| "聚合缓存锁异常".to_string())?;
        sync_cache_generation(&mut cache);
        let entry = cache.entries.entry(key).or_default();
        entry.fingerprint = fresh_fingerprint;
        entry.summary = Some(summary);
        if body.len() <= MAX_SINGLE_CACHED_YAML_BYTES {
            entry.outputs.insert(
                format,
                Arc::new(CachedOutput {
                    body: body.clone(),
                    filename: filename.clone(),
                    userinfo: userinfo.clone(),
                    update_interval_hours,
                    node_count,
                }),
            );
        }
        prune_profile_cache(&mut cache);
    }
    Ok(PublicProfileOutput {
        node_count,
        body,
        filename,
        content_type: format.content_type(),
        userinfo,
        update_interval_hours,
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
    #[serde(default)]
    pub pause_refresh: Option<bool>,
    pub refresh_interval_minutes: Option<i64>,
    #[serde(default)]
    pub skip_fetch: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RefreshAllInput {
    pub source_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderInput {
    pub ids: Vec<i64>,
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
    pub prefix_source_name: Option<bool>,
    pub dedup_nodes: Option<bool>,
    #[serde(default)]
    pub rename_nodes: Option<bool>,
    #[serde(default)]
    pub keep_node_traits: Option<bool>,
    pub node_sort: Option<String>,
    pub rule_config_url: Option<String>,
    pub enabled: Option<bool>,
}

fn build_facet_counts(nodes: &[Value]) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let mut proto_counts: HashMap<String, usize> = HashMap::new();
    let mut region_counts: HashMap<(String, String), usize> = HashMap::new();
    let mut source_counts: HashMap<(i64, String), usize> = HashMap::new();
    for node in nodes {
        let proto = node["protocol"].as_str().unwrap_or("unknown").to_string();
        *proto_counts.entry(proto).or_default() += 1;
        let region = node["region"].as_str().unwrap_or("🌐 其他节点").to_string();
        let code = node["regionCode"].as_str().unwrap_or("OTHER").to_string();
        *region_counts.entry((region, code)).or_default() += 1;
        let sid = node["sourceId"].as_i64().unwrap_or(0);
        let sname = node["sourceName"].as_str().unwrap_or("").to_string();
        if sid > 0 {
            *source_counts.entry((sid, sname)).or_default() += 1;
        }
    }
    let mut protocols: Vec<(String, usize)> = proto_counts.into_iter().collect();
    protocols.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let protocols: Vec<Value> = protocols
        .into_iter()
        .map(|(name, count)| json!({ "name": name, "count": count }))
        .collect();

    let mut regions: Vec<((String, String), usize)> = region_counts.into_iter().collect();
    regions.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.0.cmp(&b.0.0)));
    let regions: Vec<Value> = regions
        .into_iter()
        .map(|((name, code), count)| json!({ "name": name, "code": code, "count": count }))
        .collect();

    let mut sources: Vec<((i64, String), usize)> = source_counts.into_iter().collect();
    sources.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.0.cmp(&b.0.0)));
    let sources: Vec<Value> = sources
        .into_iter()
        .map(|((id, name), count)| json!({ "id": id, "name": name, "count": count }))
        .collect();
    (protocols, regions, sources)
}

fn built_profile_nodes_json(built: &BuiltProfile, limit: Option<usize>) -> (Vec<Value>, bool) {
    let total = built.meta.len();
    let take = limit.unwrap_or(total).min(total);
    let nodes: Vec<Value> = built
        .meta
        .iter()
        .take(take)
        .enumerate()
        .map(|(index, item)| {
            json!({
                "index": index + 1,
                "name": item.name,
                "protocol": item.protocol,
                "server": item.server,
                "port": item.port,
                "region": item.region,
                "regionCode": item.region_code,
                "network": item.network,
                "tls": item.tls,
                "isInfoNode": false,
                "clashSupported": true,
                "sourceId": item.source_id,
                "sourceName": item.source_name,
            })
        })
        .collect();
    (nodes, total > take)
}

fn mask_source_if_needed(row: &mut AggSourceRow, masked: bool) {
    if masked {
        row.url = crate::secure_store::mask_url(&row.url);
    }
}

pub async fn list_sources_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let default_refresh = state
        .get_settings()
        .agg_default_refresh_minutes
        .clamp(MIN_AGG_REFRESH_MINUTES, MAX_AGG_REFRESH_MINUTES);
    // 聚合源地址已在数据库层通过 db.key 加密存储；此处按脱敏开关与 Star 状态控制接口返回值。
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    match list_sources_meta(&state.db) {
        Ok(mut items) => {
            for item in &mut items {
                mask_source_if_needed(item, masked);
            }
            Json(json!({
                "items": items.iter().map(source_view).collect::<Vec<_>>(),
                "defaultRefreshIntervalMinutes": default_refresh,
            }))
            .into_response()
        }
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
        None => return api_error(StatusCode::BAD_REQUEST, "请填写订阅链接"),
    };
    let url = match validate_source_url(&raw_url, state.outbound.policy()) {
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
    let pause_refresh = input.pause_refresh.unwrap_or(false);
    let refresh_interval_minutes =
        match normalize_source_refresh_minutes(input.refresh_interval_minutes, 0) {
            Ok(value) => value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        };
    let now = now_ms();
    let inserted = match state.db.with_conn(|conn| {
        insert_source_conn(
            conn,
            &name,
            &url,
            &user_agent,
            &note,
            enabled,
            pause_refresh,
            refresh_interval_minutes,
            now,
        )
    }) {
        Ok(row) => row,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("创建订阅源失败：{err}"),
            );
        }
    };
    let skip_fetch = input.skip_fetch.unwrap_or(false);
    let row = if skip_fetch {
        inserted
    } else {
        match refresh_source_inner(&state, &inserted).await {
            Ok(row) => row,
            Err(err) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err);
            }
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
    let mut view_row = row;
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    mask_source_if_needed(&mut view_row, masked);
    (StatusCode::CREATED, Json(source_view(&view_row))).into_response()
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
        let trimmed = raw_url.trim();
        // 脱敏或隐藏状态下提交空串、打码占位值或旧占位地址时保留原订阅源地址，避免覆盖真实链接或误清缓存。
        if !trimmed.is_empty()
            && !crate::secure_store::is_masked_url(trimmed)
            && trimmed != crate::secure_store::HIDDEN_URL
        {
            match validate_source_url(trimmed, state.outbound.policy()) {
                Ok(value) => {
                    url_changed = value != current.url;
                    next.url = value;
                }
                Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
            }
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
    match normalize_source_refresh_minutes(
        input.refresh_interval_minutes,
        current.refresh_interval_minutes,
    ) {
        Ok(value) => next.refresh_interval_minutes = value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    }
    next.enabled = input.enabled.unwrap_or(current.enabled);
    next.pause_refresh = input.pause_refresh.unwrap_or(current.pause_refresh);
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
    let skip_fetch = input.skip_fetch.unwrap_or(false);
    let row = if (url_changed || ua_changed) && !skip_fetch {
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
    let mut view_row = row;
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    mask_source_if_needed(&mut view_row, masked);
    Json(source_view(&view_row)).into_response()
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
    if source.pause_refresh {
        return api_error(StatusCode::CONFLICT, "该订阅源已暂停更新，请先在编辑中恢复更新");
    }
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
            let mut view_row = row;
            let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
            mask_source_if_needed(&mut view_row, masked);
            Json(json!({
                "ok": view_row.last_status == "ok",
                "error": view_row.last_error,
                "source": source_view(&view_row),
            }))
            .into_response()
        }
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub async fn source_nodes_handler(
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
    let stored_nodes = load_source_nodes_cached(&state.db, source.id, source.updated_at);
    let mut supported_count = 0usize;
    let mut info_count = 0usize;
    let mut nodes = Vec::with_capacity(stored_nodes.len());
    for (index, node) in stored_nodes.iter().enumerate() {
        let is_info = is_info_node_name(&node.name);
        if is_info {
            info_count += 1;
        }
        let parsed_proxy = clash_proxy_from_node(node).map(|(_, p)| p);
        let supported = parsed_proxy.is_some();
        if supported {
            supported_count += 1;
        }
        let (region, region_code, _) = classify_region_full(&node.name);
        let (network, tls) = source_node_network_and_tls(node, parsed_proxy.as_ref());
        let protocol = parsed_proxy
            .as_ref()
            .and_then(|p| p.get("type").and_then(Value::as_str))
            .unwrap_or(&node.protocol)
            .to_ascii_lowercase();
        nodes.push(json!({
            "index": index + 1,
            "name": node.name,
            "protocol": protocol,
            "server": node.server,
            "port": node.port,
            "region": region,
            "regionCode": region_code,
            "network": network,
            "tls": tls,
            "isInfoNode": is_info,
            "clashSupported": supported,
            "sourceId": source.id,
            "sourceName": source.name,
        }));
    }
    let (protocols, regions, _) = build_facet_counts(&nodes);
    Json(json!({
        "sourceId": source.id,
        "sourceName": source.name,
        "format": source.format,
        "lastFetchAt": source.last_fetch_at,
        "total": nodes.len(),
        "supportedCount": supported_count,
        "infoCount": info_count,
        "protocols": protocols,
        "regions": regions,
        "nodes": nodes,
    }))
    .into_response()
}

pub async fn refresh_all_sources_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let filter_ids: Option<HashSet<i64>> = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<RefreshAllInput>(&body)
            .ok()
            .and_then(|input| input.source_ids)
            .filter(|ids| !ids.is_empty())
            .map(|ids| ids.into_iter().collect())
    };
    let sources = match list_sources_meta(&state.db) {
        Ok(items) => items,
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let mut skipped = 0usize;
    let targets: Vec<AggSourceRow> = sources
        .into_iter()
        .filter(|source| {
            let in_scope = filter_ids
                .as_ref()
                .map(|ids| ids.contains(&source.id))
                .unwrap_or(true);
            if !in_scope || !source.enabled {
                return false;
            }
            if source.pause_refresh {
                skipped += 1;
                return false;
            }
            true
        })
        .collect();
    let sem = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_REFRESHES));
    let mut set = tokio::task::JoinSet::new();
    for source in targets {
        let state = state.clone();
        let permit_sem = Arc::clone(&sem);
        set.spawn(async move {
            let _permit = permit_sem.acquire_owned().await.ok();
            refresh_source_inner(&state, &source).await
        });
    }
    let mut refreshed = 0usize;
    let mut failed = 0usize;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Ok(row)) => {
                if row.last_status == "ok" {
                    refreshed += 1;
                } else {
                    failed += 1;
                }
            }
            _ => failed += 1,
        }
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "aggregation.source.refresh_all",
        if filter_ids.is_some() { "subset" } else { "all" },
        &format!("refreshed={refreshed} failed={failed}"),
    );
    let mut items = list_sources_meta(&state.db).unwrap_or_default();
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);
    for item in &mut items {
        mask_source_if_needed(item, masked);
    }
    Json(json!({
        "ok": true,
        "refreshed": refreshed,
        "failed": failed,
        "skipped": skipped,
        "items": items.iter().map(source_view).collect::<Vec<_>>(),
    }))
    .into_response()
}

pub async fn reorder_sources_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ReorderInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let ids = match sanitize_source_ids(&input.ids) {
        Ok(ids) => ids,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    if let Err(err) = state
        .db
        .with_conn(|conn| reorder_table_conn(conn, "agg_sources", &ids))
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string());
    }
    Json(json!({ "ok": true })).into_response()
}

pub async fn reorder_profiles_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ReorderInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let ids = match sanitize_source_ids(&input.ids) {
        Ok(ids) => ids,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    if let Err(err) = state
        .db
        .with_conn(|conn| reorder_table_conn(conn, "agg_profiles", &ids))
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string());
    }
    Json(json!({ "ok": true })).into_response()
}

pub async fn profile_nodes_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let profile = match get_profile(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let sources_meta = list_sources_meta(&state.db).unwrap_or_default();
    let loaded = load_sources_with_cached_nodes(&state.db, &sources_meta, &profile.source_ids);
    let built = build_profile_from_sources(
        &profile,
        loaded
            .iter()
            .map(|(source, nodes)| (source, nodes.as_slice())),
    );
    let (nodes, truncated) = built_profile_nodes_json(&built, None);
    let (protocols, regions, sources) = build_facet_counts(&nodes);
    Json(json!({
        "profileId": profile.id,
        "profileName": profile.name,
        "totalRaw": built.total_raw,
        "total": built.meta.len(),
        "filteredOutCount": built.filtered_out_count,
        "dedupedCount": built.deduped_count,
        "protocols": protocols,
        "regions": regions,
        "sources": sources,
        "nodes": nodes,
        "truncated": truncated,
    }))
    .into_response()
}

pub async fn preview_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ProfileInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let include_keywords = match sanitize_keywords(input.include_keywords.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let exclude_keywords = match sanitize_keywords(input.exclude_keywords.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let sources_meta = list_sources_meta(&state.db).unwrap_or_default();
    let source_ids = match input.source_ids {
        Some(ids) => match sanitize_source_ids(&ids) {
            Ok(ids) => ids,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        },
        None => Vec::new(),
    };
    let draft = AggProfileRow {
        id: 0,
        name: input.name.unwrap_or_default(),
        description: String::new(),
        token: String::new(),
        enabled: true,
        sort_order: 0,
        source_ids: source_ids.clone(),
        include_keywords,
        exclude_keywords,
        region_groups: input.region_groups.unwrap_or(true),
        prefix_source_name: input.prefix_source_name.unwrap_or(false),
        dedup_nodes: input.dedup_nodes.unwrap_or(false),
        rename_nodes: input.rename_nodes.unwrap_or(false),
        keep_node_traits: input.keep_node_traits.unwrap_or(true),
        node_sort: normalize_node_sort(input.node_sort.as_deref().unwrap_or("default")).to_string(),
        rule_config_url: String::new(),
        last_access_at: None,
        access_count: 0,
        created_at: 0,
        updated_at: 0,
    };
    let loaded = load_sources_with_cached_nodes(&state.db, &sources_meta, &source_ids);
    let built = build_profile_from_sources(
        &draft,
        loaded
            .iter()
            .map(|(source, nodes)| (source, nodes.as_slice())),
    );
    let (all_nodes, _) = built_profile_nodes_json(&built, None);
    let (protocols, regions, sources) = build_facet_counts(&all_nodes);
    let truncated = all_nodes.len() > MAX_PREVIEW_NODES;
    let preview_nodes = if truncated {
        all_nodes.into_iter().take(MAX_PREVIEW_NODES).collect()
    } else {
        all_nodes
    };
    Json(json!({
        "totalRaw": built.total_raw,
        "total": built.meta.len(),
        "filteredOutCount": built.filtered_out_count,
        "dedupedCount": built.deduped_count,
        "protocols": protocols,
        "regions": regions,
        "sources": sources,
        "nodes": preview_nodes,
        "truncated": truncated,
    }))
    .into_response()
}

pub async fn list_profiles_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let db: &GuardDatabase = &state.db;
    let sources = list_sources_meta(db).unwrap_or_default();
    let short_counts = db.count_short_links_by_agg_profiles(now_ms()).unwrap_or_default();
    match list_profiles(db) {
        Ok(profiles) => {
            let summaries = batch_profile_summaries(db, &profiles, &sources);
            let items: Vec<Value> = profiles
                .iter()
                .zip(summaries.iter())
                .map(|(profile, summary)| {
                    let counts = short_counts.get(&profile.id).copied().unwrap_or((0, 0));
                    profile_view(profile, &sources, summary, counts)
                })
                .collect();
            Json(json!({ "items": items })).into_response()
        }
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
    let sources = list_sources_meta(&state.db).unwrap_or_default();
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
    let prefix_source_name = input.prefix_source_name.unwrap_or(false);
    let dedup_nodes = input.dedup_nodes.unwrap_or(false);
    let rename_nodes = input.rename_nodes.unwrap_or(false);
    let keep_node_traits = input.keep_node_traits.unwrap_or(true);
    let node_sort = normalize_node_sort(input.node_sort.as_deref().unwrap_or("default"));
    let rule_config_url = match sanitize_rule_config_url(input.rule_config_url.as_deref()) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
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
            prefix_source_name,
            dedup_nodes,
            rename_nodes,
            keep_node_traits,
            node_sort,
            &rule_config_url,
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
            let summary = cached_profile_summary(&state.db, &profile, &sources);
            let counts = profile_short_link_counts(&state.db, profile.id, now);
            (StatusCode::CREATED, Json(profile_view(&profile, &sources, &summary, counts))).into_response()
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
    if let Some(prefix_source_name) = input.prefix_source_name {
        next.prefix_source_name = prefix_source_name;
    }
    if let Some(dedup_nodes) = input.dedup_nodes {
        next.dedup_nodes = dedup_nodes;
    }
    if let Some(rename_nodes) = input.rename_nodes {
        next.rename_nodes = rename_nodes;
    }
    if let Some(keep_node_traits) = input.keep_node_traits {
        next.keep_node_traits = keep_node_traits;
    }
    if let Some(node_sort) = input.node_sort.as_deref() {
        next.node_sort = normalize_node_sort(node_sort).to_string();
    }
    if let Some(rule_url) = input.rule_config_url.as_deref() {
        match sanitize_rule_config_url(Some(rule_url)) {
            Ok(value) => next.rule_config_url = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(enabled) = input.enabled {
        next.enabled = enabled;
    }
    let now = now_ms();
    match state.db.with_conn(|conn| update_profile_conn(conn, &next, now)) {
        Ok(profile) => {
            let sources = list_sources_meta(&state.db).unwrap_or_default();
            let summary = cached_profile_summary(&state.db, &profile, &sources);
            let counts = profile_short_link_counts(&state.db, profile.id, now);
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.update",
                &format!("#{} {}", profile.id, profile.name),
                &format!("sources={} enabled={}", profile.source_ids.len(), profile.enabled),
            );
            Json(profile_view(&profile, &sources, &summary, counts)).into_response()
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
            let sources = list_sources_meta(&state.db).unwrap_or_default();
            let summary = cached_profile_summary(&state.db, &profile, &sources);
            let counts = profile_short_link_counts(&state.db, profile.id, now);
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.reset_token",
                &format!("#{} {}", profile.id, profile.name),
                "token reset",
            );
            Json(profile_view(&profile, &sources, &summary, counts)).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub struct AggAccessLogInput<'a> {
    pub client_ip: &'a str,
    pub user_agent: &'a str,
    pub format: &'a str,
    pub via: &'a str,
    pub short_code: &'a str,
    pub rule_url: &'a str,
    pub node_count: usize,
    pub status: u16,
    pub ts: i64,
}

const MAX_AGG_ACCESS_LOGS_PER_PROFILE: i64 = 500;

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    raw.trim().chars().take(max_chars).collect()
}

fn insert_agg_access_log_conn(
    conn: &Connection,
    profile_id: i64,
    log: &AggAccessLogInput<'_>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO agg_access_logs (profile_id, ts, client_ip, user_agent, format, via, short_code, rule_url, node_count, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            profile_id,
            log.ts,
            truncate_chars(log.client_ip, 96),
            truncate_chars(log.user_agent, 320),
            truncate_chars(log.format, 32),
            truncate_chars(log.via, 24),
            truncate_chars(log.short_code, 48),
            truncate_chars(log.rule_url, 512),
            log.node_count as i64,
            log.status as i64,
        ],
    )?;
    let _ = conn.execute(
        "DELETE FROM agg_access_logs
         WHERE profile_id = ?1
           AND id NOT IN (
             SELECT id FROM agg_access_logs
             WHERE profile_id = ?1
             ORDER BY ts DESC, id DESC
             LIMIT ?2
           )",
        params![profile_id, MAX_AGG_ACCESS_LOGS_PER_PROFILE],
    );
    Ok(())
}

pub fn record_profile_access_by_token(
    db: &GuardDatabase,
    token: &str,
    log: AggAccessLogInput<'_>,
) {
    let normalized = token.trim().to_ascii_lowercase();
    if !valid_token(&normalized) {
        return;
    }
    let _ = db.with_conn(|conn| {
        let profile_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM agg_profiles WHERE token = ?1",
                [&normalized],
                |row| row.get(0),
            )
            .ok();
        let Some(profile_id) = profile_id else {
            return Ok(());
        };
        conn.execute(
            "UPDATE agg_profiles
             SET last_access_at = MAX(COALESCE(last_access_at, 0), ?1),
                 access_count = access_count + 1
             WHERE id = ?2",
            params![log.ts, profile_id],
        )?;
        insert_agg_access_log_conn(conn, profile_id, &log)
    });
}

pub struct PreparedAggProfile {
    pub profile_id: i64,
    pub output: PublicProfileOutput,
}

pub fn lookup_enabled_profile_meta_by_token(
    db: &GuardDatabase,
    token: &str,
) -> Result<Option<(i64, String)>, String> {
    let normalized = token.trim().to_ascii_lowercase();
    if !valid_token(&normalized) {
        return Ok(None);
    }
    db.with_conn(|conn| {
        let profile = get_profile_by_token_conn(conn, &normalized)?;
        Ok(profile
            .filter(|p| p.enabled)
            .map(|p| (p.id, p.rule_config_url)))
    })
    .map_err(|err| err.to_string())
}

pub fn prepare_profile_by_token(
    db: &GuardDatabase,
    token: &str,
    format: OutputFormat,
    default_refresh_minutes: i64,
    default_name: &str,
) -> Result<Option<PreparedAggProfile>, String> {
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
            let sources_meta = list_sources_for_ids_conn(conn, &profile.source_ids, false)?;
            Ok(Some((profile, sources_meta)))
        })
        .map_err(|err| err.to_string())?;
    let Some((profile, sources_meta)) = loaded else {
        return Ok(None);
    };
    let mut output = cached_profile_output(db, &profile, &sources_meta, format, default_refresh_minutes)?;
    output.filename = profile_filename(&profile.name, default_name, format);
    Ok(Some(PreparedAggProfile {
        profile_id: profile.id,
        output,
    }))
}

pub fn record_profile_access_by_id(
    db: &GuardDatabase,
    profile_id: i64,
    log: AggAccessLogInput<'_>,
) -> Result<(), String> {
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE agg_profiles
             SET last_access_at = MAX(COALESCE(last_access_at, 0), ?1),
                 access_count = access_count + 1
             WHERE id = ?2",
            params![log.ts, profile_id],
        )?;
        insert_agg_access_log_conn(conn, profile_id, &log)
    })
    .map_err(|err| err.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn serve_profile_by_token_logged(
    db: &GuardDatabase,
    token: &str,
    format: OutputFormat,
    default_refresh_minutes: i64,
    default_name: &str,
    now: i64,
    client_ip: &str,
    user_agent: &str,
    via: &str,
    short_code: &str,
    rule_url: &str,
) -> Result<Option<PublicProfileOutput>, String> {
    let Some(prepared) =
        prepare_profile_by_token(db, token, format, default_refresh_minutes, default_name)?
    else {
        return Ok(None);
    };
    let log = AggAccessLogInput {
        client_ip,
        user_agent,
        format: format.as_str(),
        via,
        short_code,
        rule_url,
        node_count: prepared.output.node_count,
        status: 200,
        ts: now,
    };
    record_profile_access_by_id(db, prepared.profile_id, log)?;
    Ok(Some(prepared.output))
}

#[cfg(test)]
pub fn serve_profile_by_token(
    db: &GuardDatabase,
    token: &str,
    now: i64,
) -> Result<Option<PublicProfileOutput>, String> {
    serve_profile_by_token_logged(
        db,
        token,
        OutputFormat::Clash,
        360,
        "Subgate-2026.12.26-21.30.45",
        now,
        "",
        "",
        "direct",
        "",
        "",
    )
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLogsQuery {
    pub page: Option<i64>,
    pub page_size: Option<i64>,
    pub via: Option<String>,
    pub query: Option<String>,
}

/// Howard Hinnant's civil_from_days: converts Unix seconds to (YYYY, MM, DD).
fn ymd_from_unix_secs(unix_secs: i64) -> (i64, u32, u32) {
    let z = unix_secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

fn day_key_shanghai(ts_ms: i64) -> String {
    let secs = ts_ms.div_euclid(1000) + 8 * 3600;
    let (y, m, d) = ymd_from_unix_secs(secs);
    format!("{y:04}-{m:02}-{d:02}")
}

pub async fn profile_stats_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let profile = match get_profile(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let now = now_ms();
    let day_ms = 86_400_000_i64;
    let since_24h = now - day_ms;
    let since_7d = now - 7 * day_ms;
    let masked = crate::star_gate::subscription_urls_masked(&state, &headers);

    let mut short_links = state
        .db
        .list_short_links_by_agg_profile(id)
        .unwrap_or_default();
    let total_short_links = short_links.len() as i64;
    let active_short_links = short_links
        .iter()
        .filter(|link| link.enabled && link.expires_at > now)
        .count() as i64;
    if masked {
        for link in &mut short_links {
            link.target_path = crate::secure_store::mask_url(&link.target_path);
        }
    }
    let issued_link_count = i64::from(profile.enabled) + active_short_links;

    let stats_result = state.db.with_conn(|conn| {
        let access_24h: i64 = conn.query_row(
            "SELECT COUNT(*) FROM agg_access_logs WHERE profile_id = ?1 AND ts >= ?2",
            params![id, since_24h],
            |row| row.get(0),
        )?;
        let access_7d: i64 = conn.query_row(
            "SELECT COUNT(*) FROM agg_access_logs WHERE profile_id = ?1 AND ts >= ?2",
            params![id, since_7d],
            |row| row.get(0),
        )?;
        let unique_ips_7d: i64 = conn.query_row(
            "SELECT COUNT(DISTINCT client_ip) FROM agg_access_logs WHERE profile_id = ?1 AND ts >= ?2 AND client_ip != ''",
            params![id, since_7d],
            |row| row.get(0),
        )?;
        let unique_ips_total: i64 = conn.query_row(
            "SELECT COUNT(DISTINCT client_ip) FROM agg_access_logs WHERE profile_id = ?1 AND client_ip != ''",
            [id],
            |row| row.get(0),
        )?;
        let mut by_format = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT CASE WHEN format = '' THEN 'auto' ELSE format END AS k, COUNT(*) AS c
                 FROM agg_access_logs
                 WHERE profile_id = ?1
                 GROUP BY k
                 ORDER BY c DESC, k ASC",
            )?;
            let rows = stmt.query_map([id], |row| {
                Ok(json!({ "name": row.get::<_, String>(0)?, "count": row.get::<_, i64>(1)? }))
            })?;
            for row in rows {
                by_format.push(row?);
            }
        }
        let mut by_via = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT CASE WHEN via = '' THEN 'direct' ELSE via END AS k, COUNT(*) AS c
                 FROM agg_access_logs
                 WHERE profile_id = ?1
                 GROUP BY k
                 ORDER BY c DESC, k ASC",
            )?;
            let rows = stmt.query_map([id], |row| {
                Ok(json!({ "name": row.get::<_, String>(0)?, "count": row.get::<_, i64>(1)? }))
            })?;
            for row in rows {
                by_via.push(row?);
            }
        }
        let mut day_counts: HashMap<String, i64> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT ts FROM agg_access_logs WHERE profile_id = ?1 AND ts >= ?2",
            )?;
            let rows = stmt.query_map(params![id, since_7d], |row| row.get::<_, i64>(0))?;
            for row in rows {
                let ts = row?;
                *day_counts.entry(day_key_shanghai(ts)).or_default() += 1;
            }
        }
        let mut daily_trend = Vec::with_capacity(7);
        for offset in (0..7).rev() {
            let key = day_key_shanghai(now - offset * day_ms);
            let count = day_counts.get(&key).copied().unwrap_or(0);
            daily_trend.push(json!({ "date": key, "count": count }));
        }
        Ok((
            access_24h,
            access_7d,
            unique_ips_7d,
            unique_ips_total,
            by_format,
            by_via,
            daily_trend,
        ))
    });

    match stats_result {
        Ok((access_24h, access_7d, unique_ips_7d, unique_ips_total, by_format, by_via, daily_trend)) => {
            Json(json!({
                "profileId": profile.id,
                "profileName": profile.name,
                "directLink": format!("/agg/{}", profile.token),
                "directLinkEnabled": profile.enabled,
                "issuedLinkCount": issued_link_count,
                "activeShortLinkCount": active_short_links,
                "totalShortLinkCount": total_short_links,
                "totalAccessCount": profile.access_count,
                "lastAccessAt": profile.last_access_at,
                "access24h": access_24h,
                "access7d": access_7d,
                "uniqueIps7d": unique_ips_7d,
                "uniqueIpsTotal": unique_ips_total,
                "byFormat": by_format,
                "byVia": by_via,
                "dailyTrend": daily_trend,
                "shortLinks": short_links,
            }))
            .into_response()
        }
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn profile_logs_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<ProfileLogsQuery>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match get_profile(&state.db, id) {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(30).clamp(1, 100);
    let offset = (page - 1) * page_size;
    let via_filter = q.via.unwrap_or_default().trim().to_ascii_lowercase();
    let keyword = q.query.unwrap_or_default().trim().to_ascii_lowercase();
    let like_pattern = format!("%{keyword}%");

    let result = state.db.with_conn(|conn| {
        let mut where_sql = String::from("profile_id = ?1");
        let mut args: Vec<rusqlite::types::Value> = vec![id.into()];
        if matches!(via_filter.as_str(), "direct" | "short_link" | "convert") {
            args.push(via_filter.clone().into());
            where_sql.push_str(&format!(" AND via = ?{}", args.len()));
        }
        if !keyword.is_empty() {
            let idx = args.len() + 1;
            args.push(like_pattern.clone().into());
            where_sql.push_str(&format!(
                " AND (LOWER(client_ip) LIKE ?{idx} OR LOWER(user_agent) LIKE ?{idx} OR LOWER(short_code) LIKE ?{idx} OR LOWER(format) LIKE ?{idx})"
            ));
        }
        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM agg_access_logs WHERE {where_sql}"),
            rusqlite::params_from_iter(args.iter().cloned()),
            |row| row.get(0),
        )?;
        let mut query_args = args;
        let limit_idx = query_args.len() + 1;
        let offset_idx = query_args.len() + 2;
        query_args.push(page_size.into());
        query_args.push(offset.into());
        let mut stmt = conn.prepare(&format!(
            "SELECT id, profile_id, ts, client_ip, user_agent, format, via, short_code, rule_url, node_count, status
             FROM agg_access_logs
             WHERE {where_sql}
             ORDER BY ts DESC, id DESC
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(query_args), |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "profileId": row.get::<_, i64>(1)?,
                "ts": row.get::<_, i64>(2)?,
                "clientIp": row.get::<_, String>(3)?,
                "userAgent": row.get::<_, String>(4)?,
                "format": row.get::<_, String>(5)?,
                "via": row.get::<_, String>(6)?,
                "shortCode": row.get::<_, String>(7)?,
                "ruleUrl": row.get::<_, String>(8)?,
                "nodeCount": row.get::<_, i64>(9)?,
                "status": row.get::<_, i64>(10)?,
            }))
        })?;
        let items: rusqlite::Result<Vec<Value>> = rows.collect();
        Ok((items?, total))
    });

    match result {
        Ok((items, total)) => Json(json!({
            "items": items,
            "total": total,
            "page": page,
            "pageSize": page_size,
        }))
        .into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn clear_profile_logs_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let profile = match get_profile(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    match state.db.with_conn(|conn| {
        let deleted = conn.execute("DELETE FROM agg_access_logs WHERE profile_id = ?1", [id])?;
        Ok(deleted as i64)
    }) {
        Ok(deleted) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.clear_logs",
                &format!("#{} {}", profile.id, profile.name),
                &format!("deleted={deleted}"),
            );
            Json(json!({ "ok": true, "deleted": deleted })).into_response()
        }
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn clear_profile_short_links_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let profile = match get_profile(&state.db, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "聚合分组不存在"),
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    match state.db.with_conn(|conn| {
        let deleted = conn.execute("DELETE FROM short_links WHERE agg_profile_id = ?1", [id])?;
        Ok(deleted as i64)
    }) {
        Ok(deleted) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "aggregation.profile.clear_short_links",
                &format!("#{} {}", profile.id, profile.name),
                &format!("deleted={deleted}"),
            );
            Json(json!({ "ok": true, "deleted": deleted })).into_response()
        }
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}



fn normalize_source_refresh_minutes(value: Option<i64>, current: i64) -> Result<i64, String> {
    match value {
        None => Ok(current),
        Some(0) => Ok(0),
        Some(minutes) if (MIN_AGG_REFRESH_MINUTES..=MAX_AGG_REFRESH_MINUTES).contains(&minutes) => {
            Ok(minutes)
        }
        Some(_) => Err("刷新间隔需为 1–525600 分钟的整数".into()),
    }
}

fn effective_source_refresh_minutes(source: &AggSourceRow, default_minutes: i64) -> i64 {
    let configured = if source.refresh_interval_minutes >= MIN_AGG_REFRESH_MINUTES {
        source.refresh_interval_minutes
    } else {
        default_minutes
    };
    configured.clamp(MIN_AGG_REFRESH_MINUTES, MAX_AGG_REFRESH_MINUTES)
}

fn source_refresh_due(source: &AggSourceRow, default_minutes: i64, now: i64) -> bool {
    if !source.enabled {
        return false;
    }
    let interval_ms =
        effective_source_refresh_minutes(source, default_minutes).saturating_mul(60_000);
    let last_activity = source.last_fetch_at.unwrap_or(0).max(source.updated_at);
    now.saturating_sub(last_activity) >= interval_ms
}

pub fn spawn_refresh_task(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(REFRESH_SCAN_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let default_minutes = state
                .get_settings()
                .agg_default_refresh_minutes
                .clamp(MIN_AGG_REFRESH_MINUTES, MAX_AGG_REFRESH_MINUTES);
            let now = now_ms();
            let sources = match list_sources_meta(&state.db) {
                Ok(items) => items,
                Err(_) => continue,
            };
            let due_sources: Vec<AggSourceRow> = sources
                .into_iter()
                .filter(|source| {
                    source.enabled
                        && !source.pause_refresh
                        && source_refresh_due(source, default_minutes, now)
                })
                .collect();
            if due_sources.is_empty() {
                continue;
            }
            let sem = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_BG_REFRESHES));
            let mut set = tokio::task::JoinSet::new();
            for source in due_sources {
                let state = state.clone();
                let permit_sem = Arc::clone(&sem);
                set.spawn(async move {
                    let _permit = permit_sem.acquire_owned().await.ok();
                    let _ = refresh_source_inner(&state, &source).await;
                });
            }
            while set.join_next().await.is_some() {}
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
            pause_refresh: false,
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
            refresh_interval_minutes: 0,
        }
    }

    #[test]
    fn source_refresh_interval_and_due_time_respect_override_and_default() {
        let mut source = source_with_nodes(1, "测试", vec![]);
        assert_eq!(effective_source_refresh_minutes(&source, 360), 360);
        source.refresh_interval_minutes = 1;
        assert_eq!(effective_source_refresh_minutes(&source, 360), 1);
        source.refresh_interval_minutes = 0;
        assert_eq!(effective_source_refresh_minutes(&source, 90), 90);

        let base = 1_000_000_000_i64;
        source.last_fetch_at = Some(base);
        source.updated_at = base;
        source.refresh_interval_minutes = 0;
        assert!(!source_refresh_due(&source, 360, base + 359 * 60_000));
        assert!(source_refresh_due(&source, 360, base + 360 * 60_000));

        source.refresh_interval_minutes = 1;
        assert!(!source_refresh_due(&source, 360, base + 59_999));
        assert!(source_refresh_due(&source, 360, base + 60_000));

        // 最近一次失败刷新也会重置间隔，避免失败后每个扫描周期都重试。
        source.updated_at = base + 50_000;
        assert!(!source_refresh_due(&source, 360, base + 109_999));
        assert!(source_refresh_due(&source, 360, base + 110_000));

        source.enabled = false;
        assert!(!source_refresh_due(&source, 1, base + 10_000_000));
    }

    #[test]
    fn source_refresh_interval_input_validates_minimum() {
        assert_eq!(normalize_source_refresh_minutes(None, 360).unwrap(), 360);
        assert_eq!(normalize_source_refresh_minutes(Some(0), 360).unwrap(), 0);
        assert_eq!(normalize_source_refresh_minutes(Some(1), 0).unwrap(), 1);
        assert_eq!(
            normalize_source_refresh_minutes(Some(MAX_AGG_REFRESH_MINUTES), 0).unwrap(),
            MAX_AGG_REFRESH_MINUTES
        );
        assert!(normalize_source_refresh_minutes(Some(-1), 0).is_err());
        assert!(normalize_source_refresh_minutes(Some(MAX_AGG_REFRESH_MINUTES + 1), 0).is_err());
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
            prefix_source_name: false,
            dedup_nodes: false,
            rename_nodes: false,
            keep_node_traits: true,
            node_sort: "default".into(),
            rule_config_url: String::new(),
            last_access_at: None,
            access_count: 0,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn cached_profile_output_invalidates_after_source_and_profile_changes() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let source = db
            .with_conn(|conn| {
                insert_source_conn(conn, "机场A", "https://example.com/sub", "", "", true, false, 0, 1)
            })
            .unwrap();
        let nodes = vec![clash_node("香港 01"), clash_node("日本 01")];
        db.with_conn(|conn| {
            save_source_success_conn(conn, source.id, 2, "clash", &nodes, None)
        })
        .unwrap();
        let profile = db
            .with_conn(|conn| {
                insert_profile_conn(conn, "分组", "", &[source.id], "", "", true, false, false, false, true, "default", "", true, 3)
            })
            .unwrap();
        let first = serve_profile_by_token(&db, &profile.token, 10).unwrap().unwrap();
        assert!(first.body.contains("香港 01"));
        assert!(first.body.contains("日本 01"));
        assert_eq!(first.filename, "Subgate-2026.12.26-21.30.45.yaml");

        // 源刷新后输出必须更新（即使发生在同一毫秒内）。
        let refreshed = vec![
            clash_node("香港 01"),
            clash_node("日本 01"),
            clash_node("美国 01"),
        ];
        db.with_conn(|conn| {
            save_source_success_conn(conn, source.id, 4, "clash", &refreshed, None)
        })
        .unwrap();
        let second = serve_profile_by_token(&db, &profile.token, 20).unwrap().unwrap();
        assert!(second.body.contains("美国 01"));

        // 分组排除关键词更新后输出必须按新规则重建。
        let updated = db
            .with_conn(|conn| {
                let mut current = get_profile_conn(conn, profile.id)?.unwrap();
                current.exclude_keywords = "日本".into();
                update_profile_conn(conn, &current, 30)
            })
            .unwrap();
        let third = serve_profile_by_token(&db, &updated.token, 30).unwrap().unwrap();
        assert!(!third.body.contains("日本 01"));
        assert!(third.body.contains("美国 01"));

        // 禁用分组后不再返回内容。
        let disabled = db
            .with_conn(|conn| {
                let mut current = get_profile_conn(conn, profile.id)?.unwrap();
                current.enabled = false;
                update_profile_conn(conn, &current, 40)
            })
            .unwrap();
        assert!(serve_profile_by_token(&db, &disabled.token, 40).unwrap().is_none());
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
        let built = build_profile(&profile, std::slice::from_ref(&source));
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
        let outbound = OutboundClient::new(OutboundPolicy::AllowPrivate, None).unwrap();
        let fetched = fetch_source_remote(&source, &outbound).await.unwrap();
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
            .with_conn(|conn| insert_source_conn(conn, "机场A", "https://example.com/sub", "", "", true, false, 0, 1))
            .unwrap();
        let profile = db
            .with_conn(|conn| insert_profile_conn(conn, "分组", "", &[source.id], "", "", true, false, false, false, true, "default", "", true, 1))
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

    #[test]
    fn pipeline_supports_prefix_dedup_sort_and_multi_format() {
        let src_a = source_with_nodes(
            1,
            "A",
            vec![
                clash_node("美国 01"),
                clash_node("香港 01"),
            ],
        );
        let mut dup = clash_node("香港 备份");
        dup.detail["server"] = json!("example.com");
        dup.detail["port"] = json!(8388);
        let src_b = source_with_nodes(2, "B", vec![dup]);

        let mut profile = profile_for(vec![1, 2]);
        profile.prefix_source_name = true;
        profile.dedup_nodes = true;
        profile.node_sort = "region".into();

        let built = build_profile(&profile, &[src_a, src_b]);
        assert_eq!(built.total_raw, 3);
        assert_eq!(built.deduped_count, 2);
        assert_eq!(built.proxies.len(), 1);
        assert_eq!(built.proxies[0].0, "[A] 美国 01");

        // Verify URI and Base64 output format without leaking anything invalid
        let uri_lines = build_uri_lines(&built);
        assert!(uri_lines.starts_with("ss://"));
        assert!(uri_lines.contains("example.com:8388"));
        let b64 = encode_base64_standard(uri_lines.as_bytes());
        let decoded = decode_base64_loose(&b64).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), uri_lines);

        // Verify node list JSON never exposes secrets
        let (nodes_json, _) = built_profile_nodes_json(&built, None);
        let serialized = serde_json::to_string(&nodes_json).unwrap();
        assert!(!serialized.contains("secret"));
        assert!(!serialized.contains(PASSWORD_KEY));

        // Verify aggregated userinfo header
        let mut s1 = source_with_nodes(1, "A", vec![]);
        s1.upload = Some(10);
        s1.download = Some(20);
        s1.total = Some(100);
        s1.expire_at = Some(2000);
        let mut s2 = source_with_nodes(2, "B", vec![]);
        s2.upload = Some(5);
        s2.download = Some(15);
        s2.total = Some(200);
        s2.expire_at = Some(1500);
        assert_eq!(
            aggregate_userinfo_header([&s1, &s2]).as_deref(),
            Some("upload=15; download=35; total=300; expire=1500")
        );
    }

    #[test]
    fn region_classification_covers_global_regions_and_sort() {
        let mut hk = clash_node("香港 01");
        hk.detail["server"] = json!("hk.example.com");
        let mut us = clash_node("美国 01");
        us.detail["server"] = json!("us.example.com");
        let mut au = clash_node("澳大利亚 01");
        au.detail["server"] = json!("au.example.com");
        let s = source_with_nodes(1, "Global", vec![au, us, hk]);
        let mut profile = profile_for(vec![1]);
        profile.node_sort = "region".into();
        let built = build_profile(&profile, &[s]);
        assert_eq!(built.proxies[0].0, "香港 01");
        assert_eq!(built.proxies[1].0, "美国 01");
        assert_eq!(built.proxies[2].0, "澳大利亚 01");
        assert!(built.region_groups.iter().any(|(g, _)| g.contains("澳大利亚")));
    }

    #[test]
    fn resolves_output_format_from_explicit_param_and_user_agent() {
        assert_eq!(resolve_output_format(None, None), OutputFormat::Clash);
        assert_eq!(resolve_output_format(Some("auto"), Some("clash-verge/v2.6.0")), OutputFormat::Clash);
        assert_eq!(resolve_output_format(Some("auto"), Some("sing-box/1.11.0")), OutputFormat::SingBox);
        assert_eq!(resolve_output_format(None, Some("HiddifyNext/2.5")), OutputFormat::SingBox);
        assert_eq!(resolve_output_format(None, Some("Shadowrocket/2100 CFNetwork")), OutputFormat::Base64);
        assert_eq!(resolve_output_format(None, Some("v2rayN/6.5")), OutputFormat::Base64);
        assert_eq!(resolve_output_format(Some("singbox"), Some("Shadowrocket/2100")), OutputFormat::SingBox);
        assert_eq!(resolve_output_format(Some("clash"), Some("sing-box/1.11.0")), OutputFormat::Clash);
        assert_eq!(resolve_output_format(Some("uri"), None), OutputFormat::Uri);
    }

    #[test]
    fn builds_valid_singbox_json_with_region_groups() {
        let mut hk = clash_node("香港 01");
        hk.detail["server"] = json!("hk.example.com");
        let mut jp = clash_node("日本 01");
        jp.detail["server"] = json!("jp.example.com");
        let s = source_with_nodes(1, "Global", vec![hk, jp]);
        let profile = profile_for(vec![1]);
        let built = build_profile(&profile, &[s]);
        let raw = build_singbox_json(&profile, &built);
        let doc: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc["route"]["final"], "🚀 节点选择");
        let outbounds = doc["outbounds"].as_array().unwrap();
        assert!(outbounds.iter().any(|o| o["type"] == "shadowsocks" && o["tag"] == "香港 01"));
        assert!(outbounds.iter().any(|o| o["type"] == "selector" && o["tag"] == "🇭🇰 香港"));
        assert!(outbounds.iter().any(|o| o["type"] == "urltest" && o["tag"] == "⚡ 自动选择"));
        assert!(outbounds.iter().any(|o| o["type"] == "direct" && o["tag"] == "direct"));
    }

    #[test]
    fn auto_rename_uses_region_index_and_traits() {
        let mut geo_node = clash_node("匿名节点");
        geo_node.detail["sgRegion"] = json!("JP");
        let source = source_with_nodes(
            1,
            "机场A",
            vec![
                clash_node("🇭🇰 HK-01 家宽 0.5x 某某机场"),
                clash_node("🇭🇰 香港 IEPL 高速 02"),
                clash_node("无法识别 region 节点"),
                geo_node,
            ],
        );
        let mut profile = profile_for(vec![1]);
        profile.rename_nodes = true;
        profile.keep_node_traits = true;
        let built = build_profile(&profile, &[source]);
        let names: Vec<&str> = built.proxies.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names.len(), 4);
        assert!(names.iter().any(|name| name.contains("日本")));
        let unique: std::collections::HashSet<&&str> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
        assert!(names.iter().any(|name| name.contains("香港 01")));
        assert!(names.iter().any(|name| name.contains("香港 02")));
        assert!(names.iter().any(|name| name.contains("日本 01")));
        assert!(names.iter().any(|name| name.contains("家宽")));
        assert!(names.iter().any(|name| name.contains("专线") && name.contains("高速")));
        assert!(names.iter().all(|name| !name.contains("机场") && !name.contains("0.5x")));

        assert_eq!(node_traits("家宽 高速 优选"), vec!["家宽", "高速"]);
        assert!(node_traits("普通线路").is_empty());
    }

    #[test]
    fn cached_profile_output_invalidates_checks_updated_filename() {
        let mut profile = profile_for(vec![1]);
        profile.name = "My-Sub".into();
        assert_eq!(profile_filename(&profile.name, "Subgate-2026.12.26-21.30.45", OutputFormat::Clash), "My-Sub.yaml");
        assert_eq!(profile_filename(&profile.name, "Subgate-2026.12.26-21.30.45", OutputFormat::SingBox), "My-Sub.json");
        assert_eq!(profile_filename(&profile.name, "Subgate-2026.12.26-21.30.45", OutputFormat::Base64), "My-Sub.txt");
        assert_eq!(profile_filename(&profile.name, "Subgate-2026.12.26-21.30.45", OutputFormat::Uri), "My-Sub.txt");
    }
}
