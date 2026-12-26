use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::{Local, TimeZone};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row, ToSql};

use crate::models::{
    AuditLogRecord, BackendRecord, BlacklistEntry, BlacklistInput,
    BlacklistPatch, BlacklistType, DashboardStats, IpGeoInfo, LogStorageStats, NewRequestLog,
    MAX_AGG_REFRESH_MINUTES, MIN_AGG_REFRESH_MINUTES, PaginatedResponse, RequestAction,
    RequestLogRecord, RoutingSettings, RuntimeSettings, ShortLinkRecord, StorageTableStat,
    SubscriptionInsight, SubscriptionUserInfo, TimeBucket, TopItem,
};

#[derive(Debug, Default)]
pub struct LogQueryFilter {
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
    pub page: i64,
    pub page_size: i64,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Debug, Clone, Default)]
pub struct DatabaseUsage {
    pub logical_bytes: i64,
    pub free_bytes: i64,
    pub db_file_bytes: i64,
    pub wal_bytes: i64,
    pub shm_bytes: i64,
    pub disk_bytes: i64,
    pub in_memory: bool,
}

const STORAGE_TABLES: [&str; 8] = [
    "request_logs",
    "admin_audit",
    "ip_geo",
    "blacklist",
    "backends",
    "settings",
    "admin_remember_tokens",
    "short_links",
];

fn like_pattern(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub struct ConfigImportBackend {
    pub name: String,
    pub url: String,
    pub token: Option<String>,
    pub weight: u32,
    pub enabled: bool,
    pub drain: bool,
    pub timeout_ms: Option<u64>,
    pub tags: String,
    pub adapter: String,
}

pub struct ConfigImportPlan {
    pub backends: Option<Vec<ConfigImportBackend>>,
    pub routing: Option<RoutingSettings>,
    pub settings: Option<RuntimeSettings>,
    pub blacklist: Option<Vec<BlacklistInput>>,
    pub alerts_json: Option<String>,
}

fn settings_pairs(settings: &RuntimeSettings) -> Vec<(&'static str, String)> {
    vec![
        ("rateLimitEnabled", serde_json::to_string(&settings.rate_limit_enabled).unwrap()),
        ("rateLimitMax", serde_json::to_string(&settings.rate_limit_max).unwrap()),
        ("rateLimitWindowSec", serde_json::to_string(&settings.rate_limit_window_sec).unwrap()),
        ("autoBanEnabled", serde_json::to_string(&settings.auto_ban_enabled).unwrap()),
        ("autoBanThreshold", serde_json::to_string(&settings.auto_ban_threshold).unwrap()),
        ("autoBanDurationMin", serde_json::to_string(&settings.auto_ban_duration_min).unwrap()),
        ("logRetentionDays", serde_json::to_string(&settings.log_retention_days).unwrap()),
        ("logMaxRows", serde_json::to_string(&settings.log_max_rows).unwrap()),
        (
            "subIdRateLimitEnabled",
            serde_json::to_string(&settings.sub_id_rate_limit_enabled).unwrap(),
        ),
        (
            "subIdRateLimitMax",
            serde_json::to_string(&settings.sub_id_rate_limit_max).unwrap(),
        ),
        (
            "subIdRateLimitWindowSec",
            serde_json::to_string(&settings.sub_id_rate_limit_window_sec).unwrap(),
        ),
        ("trustProxy", serde_json::to_string(&settings.trust_proxy).unwrap()),
        ("trustedProxies", serde_json::to_string(&settings.trusted_proxies).unwrap()),
        ("versionProvider", serde_json::to_string(&settings.version_provider).unwrap()),
        ("brandName", serde_json::to_string(&settings.brand_name).unwrap()),
        ("brandIcon", serde_json::to_string(&settings.brand_icon).unwrap()),
        (
            "defaultSubscriptionName",
            serde_json::to_string(&settings.default_subscription_name).unwrap(),
        ),
        ("geoMode", serde_json::to_string(&settings.geo_mode).unwrap()),
        (
            "geoLocalDbPath",
            serde_json::to_string(&settings.geo_local_db_path).unwrap(),
        ),
        (
            "publicBaseUrl",
            serde_json::to_string(&settings.public_base_url).unwrap(),
        ),
        (
            "builtinRulesEnabled",
            serde_json::to_string(&settings.builtin_rules_enabled).unwrap(),
        ),
        (
            "builtinFetchMode",
            serde_json::to_string(&settings.builtin_fetch_mode).unwrap(),
        ),
        (
            "regionPolicyGeoFallback",
            serde_json::to_string(&settings.region_policy_geo_fallback).unwrap(),
        ),
        (
            "regionPolicyConflict",
            serde_json::to_string(&settings.region_policy_conflict).unwrap(),
        ),
        (
            "regionPriority",
            serde_json::to_string(&settings.region_priority).unwrap(),
        ),
        (
            "rulePostprocess",
            serde_json::to_string(&settings.rule_postprocess).unwrap(),
        ),
        (
            "dynamicRules",
            serde_json::to_string(&settings.dynamic_rules).unwrap(),
        ),
        (
            "shortLinkEnabled",
            serde_json::to_string(&settings.short_link_enabled).unwrap(),
        ),
        (
            "shortLinkDefaultTtlDays",
            serde_json::to_string(&settings.short_link_default_ttl_days).unwrap(),
        ),
        (
            "shortLinkSlidingRenewal",
            serde_json::to_string(&settings.short_link_sliding_renewal).unwrap(),
        ),
        (
            "shortLinkPublicBaseUrl",
            serde_json::to_string(&settings.short_link_public_base_url).unwrap(),
        ),
        (
            "shortLinkCreatePerMinute",
            serde_json::to_string(&settings.short_link_create_per_minute).unwrap(),
        ),
        (
            "publicPageEnabled",
            serde_json::to_string(&settings.public_page_enabled).unwrap(),
        ),
        (
            "publicConvertEnabled",
            serde_json::to_string(&settings.public_convert_enabled).unwrap(),
        ),
        (
            "publicAggregationEnabled",
            serde_json::to_string(&settings.public_aggregation_enabled).unwrap(),
        ),
        (
            "remoteConfigs",
            serde_json::to_string(&settings.remote_configs).unwrap(),
        ),
        (
            "remoteConfigTagPalette",
            serde_json::to_string(&settings.remote_config_tag_palette).unwrap(),
        ),
        (
            "announcements",
            serde_json::to_string(&settings.announcements).unwrap(),
        ),
        (
            "nodeMaskEnabled",
            serde_json::to_string(&settings.node_mask_enabled).unwrap(),
        ),
        (
            "nodeMaskPublicBaseUrl",
            serde_json::to_string(&settings.node_mask_public_base_url).unwrap(),
        ),
        (
            "aggDefaultRefreshMinutes",
            serde_json::to_string(&settings.agg_default_refresh_minutes).unwrap(),
        ),
        (
            "proxyMode",
            serde_json::to_string(&settings.proxy_mode).unwrap(),
        ),
        (
            "proxyUrl",
            serde_json::to_string(&settings.proxy_url).unwrap(),
        ),
        (
            "proxyBypass",
            serde_json::to_string(&settings.proxy_bypass).unwrap(),
        ),
        (
            "maskSubscriptionUrls",
            serde_json::to_string(&settings.mask_subscription_urls).unwrap(),
        ),
        (
            "starGate",
            serde_json::to_string(&settings.star_gate).unwrap(),
        ),
    ]
}

fn upsert_blacklist_on(
    conn: &Connection,
    input: &BlacklistInput,
    created_by: &str,
    now: i64,
) -> rusqlite::Result<BlacklistEntry> {
    let pattern = if input.rule_type == BlacklistType::Domain {
        input.pattern.trim().to_lowercase()
    } else {
        input.pattern.trim().to_string()
    };
    let reason = truncate_chars(input.reason.as_deref().unwrap_or("").trim(), 300);
    let enabled = if input.enabled == Some(false) { 0_i64 } else { 1_i64 };
    let expires_at = input.expires_at.or_else(|| {
        input
            .expires_in_minutes
            .filter(|m| *m > 0)
            .map(|m| now + m * 60_000)
    });
    conn.execute(
        "INSERT INTO blacklist (type, pattern, reason, enabled, expires_at, created_by, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(type, pattern) DO UPDATE SET
           reason = excluded.reason,
           enabled = excluded.enabled,
           expires_at = excluded.expires_at,
           created_by = excluded.created_by",
        params![
            input.rule_type.as_str(),
            pattern,
            reason,
            enabled,
            expires_at,
            created_by,
            now
        ],
    )?;
    conn.query_row(
        "SELECT * FROM blacklist WHERE type = ?1 AND pattern = ?2",
        params![input.rule_type.as_str(), pattern],
        map_blacklist_row,
    )
}

fn append_path_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut raw = path.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

fn file_size_bytes(path: &Path) -> i64 {
    fs::metadata(path)
        .map(|meta| meta.len() as i64)
        .unwrap_or(0)
}

fn parse_string_vec(raw: String) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Vec::new();
    }
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.len() <= max_chars || s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

/// 仅在超出字符上限时返回截断后的新字符串，避免日志写入热路径的重复分配。
fn truncate_opt(s: &str, max_chars: usize) -> Option<String> {
    if s.len() <= max_chars || s.chars().count() <= max_chars {
        None
    } else {
        Some(s.chars().take(max_chars).collect())
    }
}

fn parse_userinfo(raw: Option<String>) -> Option<SubscriptionUserInfo> {
    raw.and_then(|s| serde_json::from_str::<SubscriptionUserInfo>(&s).ok())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    ddl: &str,
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|name| name == column);
    if !exists {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {ddl}"
        ))?;
    }
    Ok(())
}

fn map_backend_row(row: &Row<'_>) -> rusqlite::Result<BackendRecord> {
    Ok(BackendRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        url: row.get("url")?,
        token: row.get("token")?,
        weight: row.get::<_, i64>("weight")?.max(1) as u32,
        enabled: row.get::<_, i64>("enabled")? == 1,
        drain: row.get::<_, i64>("drain")? == 1,
        timeout_ms: row.get::<_, Option<i64>>("timeout_ms")?.map(|v| v.max(0) as u64),
        tags: row.get("tags")?,
        source: row
            .get::<_, Option<String>>("source")
            .unwrap_or(None)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "manual".into()),
        adapter: row
            .get::<_, Option<String>>("adapter")
            .unwrap_or(None)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "subconverter".into()),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_audit_row(row: &Row<'_>) -> rusqlite::Result<AuditLogRecord> {
    Ok(AuditLogRecord {
        id: row.get("id")?,
        ts: row.get("ts")?,
        actor: row.get("actor")?,
        ip: row.get("ip")?,
        action: row.get("action")?,
        target: row.get("target")?,
        detail: row.get("detail")?,
    })
}

fn map_log_row(
    row: &Row<'_>,
    store: &crate::secure_store::SecureStore,
) -> rusqlite::Result<RequestLogRecord> {
    let action_str: String = row.get("action")?;
    let matched_type_str: Option<String> = row.get("matched_rule_type")?;
    let sub_urls_json: String = row.get("sub_urls_json")?;
    let sub_domains_json: String = row.get("sub_domains_json")?;
    let sub_ids_json: String = row.get("sub_ids_json")?;
    let userinfo_json: Option<String> = row.get("userinfo_json").unwrap_or(None);
    let status_code: i64 = row.get("status_code")?;
    let upstream_status: Option<i64> = row.get("upstream_status")?;
    let latency_ms: i64 = row.get("latency_ms")?;
    let response_bytes: i64 = row.get("response_bytes")?;
    let attempts_json: Option<String> = row.get("attempts_json").unwrap_or(None);
    let node_count: Option<i64> = row.get("node_count").unwrap_or(None);

    Ok(RequestLogRecord {
        id: row.get("id")?,
        ts: row.get("ts")?,
        client_ip: row.get("client_ip")?,
        user_agent: row.get("user_agent")?,
        method: row.get("method")?,
        path: row.get("path")?,
        query_raw: store.decrypt(&row.get::<_, String>("query_raw")?),
        request_url: store.decrypt(&row.get::<_, String>("request_url").unwrap_or_default()),
        target: row.get("target")?,
        config_url: store.decrypt(&row.get::<_, String>("config_url")?),
        sub_urls: store.decrypt_list_json(&sub_urls_json),
        sub_domains: parse_string_vec(sub_domains_json),
        sub_ids: parse_string_vec(sub_ids_json),
        status_code: status_code.clamp(0, u16::MAX as i64) as u16,
        upstream_status: upstream_status.map(|v| v.clamp(0, u16::MAX as i64) as u16),
        latency_ms: latency_ms.max(0) as u64,
        response_bytes: response_bytes.max(0) as u64,
        action: RequestAction::parse(&action_str),
        matched_rule_id: row.get("matched_rule_id")?,
        matched_rule_type: matched_type_str.as_deref().and_then(BlacklistType::parse),
        matched_rule_value: row.get("matched_rule_value")?,
        error_message: row.get("error_message")?,
        userinfo: parse_userinfo(userinfo_json),
        response_kind: row.get("response_kind").unwrap_or(None),
        node_count: node_count.and_then(|v| u32::try_from(v).ok()),
        backend_id: row.get("backend_id").unwrap_or(None),
        backend_name: row.get("backend_name").unwrap_or(None),
        attempt_count: row.get::<_, Option<i64>>("attempt_count").unwrap_or(None).unwrap_or(1),
        failover: row.get::<_, Option<i64>>("failover").unwrap_or(None).unwrap_or(0) == 1,
        attempts: attempts_json
            .and_then(|s| {
                if s.trim() == "[]" {
                    None
                } else {
                    serde_json::from_str(&s).ok()
                }
            })
            .unwrap_or_default(),
        cache_status: row.get("cache_status").unwrap_or(None),
        short_code: row.get("short_code").unwrap_or(None),
        resolved_url: row
            .get::<_, Option<String>>("resolved_url")
            .unwrap_or(None)
            .map(|value| store.decrypt(&value)),
    })
}

fn map_short_link_row(
    row: &Row<'_>,
    store: &crate::secure_store::SecureStore,
) -> rusqlite::Result<ShortLinkRecord> {
    let enabled: i64 = row.get("enabled")?;
    Ok(ShortLinkRecord {
        id: row.get("id")?,
        code: row.get("code")?,
        target_path: store.decrypt(&row.get::<_, String>("target_path")?),
        note: row.get("note")?,
        ttl_days: row.get("ttl_days")?,
        enabled: enabled == 1,
        expires_at: row.get("expires_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        last_accessed_at: row.get("last_accessed_at")?,
        access_count: row.get("access_count")?,
    })
}

fn map_blacklist_row(row: &Row<'_>) -> rusqlite::Result<BlacklistEntry> {
    let rule_type_str: String = row.get("type")?;
    let enabled: i64 = row.get("enabled")?;
    Ok(BlacklistEntry {
        id: row.get("id")?,
        rule_type: BlacklistType::parse(&rule_type_str).unwrap_or(BlacklistType::Ip),
        pattern: row.get("pattern")?,
        reason: row.get("reason")?,
        enabled: enabled == 1,
        hit_count: row.get("hit_count")?,
        last_hit_at: row.get("last_hit_at")?,
        expires_at: row.get("expires_at")?,
        created_by: row.get("created_by")?,
        created_at: row.get("created_at")?,
    })
}

fn format_hour_label(ts_ms: i64, window_hours: i64) -> String {
    Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .map(|dt| {
            if window_hours > 24 {
                dt.format("%m-%d %H:00").to_string()
            } else {
                dt.format("%H:00").to_string()
            }
        })
        .unwrap_or_else(|| "--:00".to_string())
}

fn start_of_today_ms() -> i64 {
    let now = Local::now();
    now.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| Local.from_local_datetime(&naive).single())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| now_ms() - 86_400_000)
}

/// 后台执行订阅地址加密迁移：使用独立连接分批处理，服务启动不受日志量影响。
fn spawn_encryption_migration(
    path: Option<String>,
    store: crate::secure_store::SecureStore,
) {
    let Some(path) = path else {
        // 内存库没有历史数据需要迁移。
        return;
    };
    std::thread::spawn(move || {
        let Ok(conn) = Connection::open(&path) else {
            eprintln!("[secure-store] 无法打开数据库连接执行加密迁移");
            return;
        };
        // 与主连接并发写入时等待锁，而不是直接失败。
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        if let Err(err) = migrate_subscription_encryption(&conn, &store) {
            eprintln!("[secure-store] 加密迁移失败：{err}");
        }
    });
}

/// 把历史明文订阅地址迁移为密文，并补齐精确匹配哈希；分批执行、可重复运行。
fn migrate_subscription_encryption(
    conn: &Connection,
    store: &crate::secure_store::SecureStore,
) -> rusqlite::Result<()> {
    let short_links: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, target_path FROM short_links
             WHERE target_path != '' AND target_path NOT LIKE 'enc:v1:%'",
        )?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, target) in &short_links {
        conn.execute(
            "UPDATE short_links SET target_path = ?1, target_hash = ?2 WHERE id = ?3",
            params![
                store.encrypt(target),
                crate::secure_store::match_hash(target),
                id
            ],
        )?;
    }
    if !short_links.is_empty() {
        eprintln!(
            "[secure-store] 已加密 {} 条短链目标",
            short_links.len()
        );
    }

    let sources: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, url FROM agg_sources WHERE url != '' AND url NOT LIKE 'enc:v1:%'",
        )?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, url) in &sources {
        conn.execute(
            "UPDATE agg_sources SET url = ?1 WHERE id = ?2",
            params![store.encrypt(url), id],
        )?;
    }
    if !sources.is_empty() {
        eprintln!("[secure-store] 已加密 {} 条聚合源地址", sources.len());
    }

    // 日志表可能很大，按批处理避免一次性长时间持锁。
    let mut migrated = 0usize;
    let mut last_id = 0i64;
    loop {
        let batch: Vec<(i64, String, String, String, String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, request_url, query_raw, config_url, sub_urls_json, COALESCE(resolved_url, '')
                 FROM request_logs
                 WHERE id > ?1
                   AND ((request_url != '' AND request_url NOT LIKE 'enc:v1:%')
                     OR (query_raw != '' AND query_raw NOT LIKE 'enc:v1:%')
                     OR (config_url != '' AND config_url NOT LIKE 'enc:v1:%')
                     OR (length(sub_urls_json) > 2 AND sub_urls_json NOT LIKE '%enc:v1:%')
                     OR (COALESCE(resolved_url, '') != '' AND resolved_url NOT LIKE 'enc:v1:%'))
                 ORDER BY id ASC
                 LIMIT 500",
            )?;
            stmt.query_map([last_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if batch.is_empty() {
            break;
        }
        let tx = conn.unchecked_transaction()?;
        for (id, request_url, query_raw, config_url, sub_urls_json, resolved_url) in batch {
            last_id = id;
            let plain_request_url = store.decrypt(&request_url);
            let plain_query_raw = store.decrypt(&query_raw);
            let plain_config_url = store.decrypt(&config_url);
            let plain_resolved_url = if resolved_url.is_empty() {
                String::new()
            } else {
                store.decrypt(&resolved_url)
            };
            let sub_urls: Vec<String> = store
                .decrypt_list_json(&sub_urls_json)
                .into_iter()
                .filter(|u| !u.is_empty())
                .collect();
            let hashes = serde_json::to_string(
                &sub_urls
                    .iter()
                    .map(|url| crate::secure_store::match_hash(url))
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_else(|_| "[]".into());
            tx.execute(
                "UPDATE request_logs
                 SET request_url = ?1, query_raw = ?2, config_url = ?3, sub_urls_json = ?4,
                     resolved_url = NULLIF(?5, ''), request_url_hash = ?6, sub_urls_hash_json = ?7
                 WHERE id = ?8",
                params![
                    store.encrypt(&plain_request_url),
                    store.encrypt(&plain_query_raw),
                    store.encrypt(&plain_config_url),
                    if sub_urls.is_empty() {
                        "[]".to_string()
                    } else {
                        store.encrypt_list_json(&sub_urls)
                    },
                    if plain_resolved_url.is_empty() {
                        String::new()
                    } else {
                        store.encrypt(&plain_resolved_url)
                    },
                    crate::secure_store::match_hash(&plain_request_url),
                    hashes,
                    id
                ],
            )?;
            migrated += 1;
        }
        tx.commit()?;
        if migrated.is_multiple_of(5000) {
            eprintln!("[secure-store] 已加密 {migrated} 条请求日志…");
        }
    }
    if migrated > 0 {
        eprintln!("[secure-store] 请求日志加密迁移完成：{migrated} 条");
    }
    Ok(())
}

static NEXT_DB_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Star 验证会话记录（`github_token` 已在读取时解密）。
pub struct StarSessionRecord {
    pub login: String,
    pub avatar_url: String,
    pub starred: bool,
    pub owner_exempt: bool,
    pub verified_at: i64,
    pub expires_at: i64,
    pub github_token: String,
}

pub struct GuardDatabase {
    conn: Mutex<Connection>,
    path: Option<String>,
    instance_id: u64,
    /// 订阅地址类字段的落库加密器（密钥来自数据库同目录的 `db.key`）。
    store: crate::secure_store::SecureStore,
}

impl GuardDatabase {
    /// 进程内唯一实例标识，用于将内存缓存与具体数据库实例隔离。
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// 写入或更新 Star 验证会话（令牌加密存储）。
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_star_session(
        &self,
        token: &str,
        login: &str,
        avatar_url: &str,
        starred: bool,
        owner_exempt: bool,
        verified_at: i64,
        expires_at: i64,
        github_token_enc: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT INTO star_sessions (token, login, avatar_url, starred, owner_exempt, verified_at, expires_at, github_token_enc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(token) DO UPDATE SET
               login = excluded.login,
               avatar_url = excluded.avatar_url,
               starred = excluded.starred,
               owner_exempt = excluded.owner_exempt,
               verified_at = excluded.verified_at,
               expires_at = excluded.expires_at,
               github_token_enc = excluded.github_token_enc",
            rusqlite::params![
                token,
                login,
                avatar_url,
                starred as i64,
                owner_exempt as i64,
                verified_at,
                expires_at,
                github_token_enc
            ],
        )?;
        Ok(())
    }

    /// 仅更新 Star 验证状态字段与时间戳，不读取或重加密 GitHub 访问令牌。
    #[allow(clippy::too_many_arguments)]
    pub fn update_star_session_status(
        &self,
        token: &str,
        login: &str,
        avatar_url: &str,
        starred: bool,
        owner_exempt: bool,
        verified_at: i64,
        expires_at: i64,
    ) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let changed = conn.execute(
            "UPDATE star_sessions
             SET login = ?2, avatar_url = ?3, starred = ?4, owner_exempt = ?5,
                 verified_at = ?6, expires_at = ?7
             WHERE token = ?1",
            rusqlite::params![
                token,
                login,
                avatar_url,
                starred as i64,
                owner_exempt as i64,
                verified_at,
                expires_at
            ],
        )?;
        Ok(changed > 0)
    }

    /// 读取 Star 验证会话；返回解密后的 GitHub 令牌。
    pub fn star_session(&self, token: &str) -> rusqlite::Result<Option<StarSessionRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let row = conn
            .query_row(
                "SELECT login, avatar_url, starred, owner_exempt, verified_at, expires_at, github_token_enc
                 FROM star_sessions WHERE token = ?1",
                [token],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(login, avatar_url, starred, owner_exempt, verified_at, expires_at, enc)| {
            StarSessionRecord {
                login,
                avatar_url,
                starred: starred != 0,
                owner_exempt: owner_exempt != 0,
                verified_at,
                expires_at,
                github_token: self.store.decrypt(&enc),
            }
        }))
    }

    /// 删除 Star 验证会话。
    pub fn delete_star_session(&self, token: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM star_sessions WHERE token = ?1", [token])?;
        Ok(())
    }

    /// 只保留指定的 Star 验证会话，清掉其余旧记录（一次验证只对应一个当前状态）。
    pub fn delete_other_star_sessions(&self, keep: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM star_sessions WHERE token <> ?1", [keep])?;
        Ok(())
    }

    /// 最近一次未过期的 Star 验证会话标识（旧数据与 Cookie 丢失后的恢复来源）。
    pub fn latest_star_session_id(&self) -> rusqlite::Result<Option<String>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT token FROM star_sessions WHERE expires_at > ?1 ORDER BY verified_at DESC LIMIT 1",
            [now_ms()],
            |row| row.get::<_, String>(0),
        )
        .optional()
    }

    /// 清空所有 Star 验证会话（解除验证时使用）。
    pub fn delete_all_star_sessions(&self) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM star_sessions", [])?;
        Ok(())
    }

    /// 订阅地址加密器（供既有直连 SQL 的模块与本模块测试复用）。
    #[allow(dead_code)] // 供 aggregation 的直连 SQL 在接入加密时复用
    pub fn secure_store(&self) -> crate::secure_store::SecureStore {
        self.store.clone()
    }
}

/// One-time migration: merge the built-in rule-config entry into existing
/// saved settings while preserving the user's current order and default item.
fn migrate_builtin_remote_configs(conn: &Connection) -> rusqlite::Result<()> {
    const FLAG_KEY: &str = "builtinRuleRemoteConfigMigrationV1";
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [FLAG_KEY],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    if let Ok(raw) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'remoteConfigs'",
        [],
        |row| row.get::<_, String>(0),
    ) && let Ok(mut items) = serde_json::from_str::<Vec<crate::models::RemoteConfigItem>>(&raw)
    {
        let has_builtin = items.iter().any(|item| {
            item.builtin_id.as_deref()
                == Some(crate::builtin_rules::SUBGATE_ONLINE_FULL_CF_ID)
        });
        if !has_builtin
            && let Some(rule) =
                crate::builtin_rules::rule_by_id(crate::builtin_rules::SUBGATE_ONLINE_FULL_CF_ID)
        {
            let item = crate::builtin_rules::builtin_remote_config_item(rule);
            let insert_at = if items.is_empty() { 0 } else { 1.min(items.len()) };
            items.insert(insert_at, item);
            if let Ok(updated) = serde_json::to_string(&items) {
                conn.execute(
                    "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                    rusqlite::params![updated, now],
                )?;
            }
        }
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![FLAG_KEY, now],
    )?;
    Ok(())
}

/// One-time migration: seed the project's default rule as a normal dynamic
/// rule in the rule library and convert the legacy built-in public-config entry
/// into a regular dynamic-rule entry. Once this migration has run, deleting the
/// default rule stays deleted across restarts.
fn migrate_default_dynamic_rule(conn: &Connection) -> rusqlite::Result<()> {
    const FLAG_KEY: &str = "defaultDynamicRuleMigrationV1";
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [FLAG_KEY],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    let rules_raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'dynamicRules'",
            [],
            |row| row.get(0),
        )
        .ok();
    let mut rules: Vec<crate::rule_center::DynamicRule> = rules_raw
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    if !rules
        .iter()
        .any(|rule| rule.id == crate::rule_center::DEFAULT_RULE_ID)
    {
        rules.insert(0, crate::rule_center::default_dynamic_rule());
        if let Ok(updated) = serde_json::to_string(&rules) {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    if let Ok(raw) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'remoteConfigs'",
        [],
        |row| row.get::<_, String>(0),
    ) && let Ok(mut items) =
        serde_json::from_str::<Vec<crate::models::RemoteConfigItem>>(&raw)
    {
        let mut changed = false;
        for item in &mut items {
            if item.builtin_id.is_some() {
                item.builtin_id = None;
                item.dynamic_rule_id = Some(crate::rule_center::DEFAULT_RULE_ID.to_string());
                item.url = crate::rule_center::dynamic_rule_route_path(
                    crate::rule_center::DEFAULT_RULE_ID,
                );
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&items)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![FLAG_KEY, now],
    )?;
    Ok(())
}

const MIGRATE_DEFAULT_RULE_NAME_FLAG: &str = "migration.default_rule_name.v3";

/// One-time migration: rename the seeded default rule from the historical
/// "Subgate 通用规则" / "CM 动态增强规则" to the current display name.
/// User-customized names and descriptions are kept.
fn migrate_default_rule_display_name(conn: &Connection) -> rusqlite::Result<()> {
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [MIGRATE_DEFAULT_RULE_NAME_FLAG],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    let legacy_names = crate::rule_center::LEGACY_DEFAULT_RULE_NAMES;
    let legacy_descriptions = crate::rule_center::LEGACY_DEFAULT_RULE_DESCRIPTIONS;
    let is_legacy_name = |value: &str| legacy_names.contains(&value);
    let next_name = crate::rule_center::DEFAULT_RULE_NAME;
    let next_description = crate::rule_center::DEFAULT_RULE_DESCRIPTION;

    let rules_raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'dynamicRules'",
            [],
            |row| row.get(0),
        )
        .ok();
    if let Some(raw) = rules_raw
        && let Ok(mut rules) = serde_json::from_str::<Vec<crate::rule_center::DynamicRule>>(&raw)
    {
        let mut changed = false;
        for rule in &mut rules {
            if rule.id != crate::rule_center::DEFAULT_RULE_ID {
                continue;
            }
            if is_legacy_name(&rule.name) {
                rule.name = next_name.to_string();
                changed = true;
            }
            if legacy_descriptions.contains(&rule.description.as_str()) {
                rule.description = next_description.to_string();
                changed = true;
            }
            if rule.source.kind == "default" && is_legacy_name(&rule.source.label) {
                rule.source.label = next_name.to_string();
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&rules)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }

    let configs_raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'remoteConfigs'",
            [],
            |row| row.get(0),
        )
        .ok();
    if let Some(raw) = configs_raw
        && let Ok(mut items) =
            serde_json::from_str::<Vec<crate::models::RemoteConfigItem>>(&raw)
    {
        let mut changed = false;
        for item in &mut items {
            if item.dynamic_rule_id.as_deref() != Some(crate::rule_center::DEFAULT_RULE_ID) {
                continue;
            }
            if is_legacy_name(&item.label) || item.label.trim().is_empty() {
                item.label = next_name.to_string();
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&items)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }

    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![MIGRATE_DEFAULT_RULE_NAME_FLAG, now],
    )?;
    Ok(())
}

const MIGRATE_DROP_DIRECT_ONLY_FLAG: &str = "migration.drop_direct_only_groups.v1";

/// One-time migration: 「移除仅含 DIRECT 的策略组」由默认关闭改为默认开启。
/// 已存的动态规则统一翻开该开关；迁移完成后用户仍可在「动态策略」中关闭，
/// 后续启动不会再次覆盖。
fn migrate_drop_direct_only_groups(conn: &Connection) -> rusqlite::Result<()> {
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [MIGRATE_DROP_DIRECT_ONLY_FLAG],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    let rules_raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'dynamicRules'",
            [],
            |row| row.get(0),
        )
        .ok();
    if let Some(raw) = rules_raw
        && let Ok(mut rules) = serde_json::from_str::<Vec<crate::rule_center::DynamicRule>>(&raw)
    {
        let mut changed = false;
        for rule in &mut rules {
            if !rule.profile.drop_direct_only_groups {
                rule.profile.drop_direct_only_groups = true;
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&rules)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![MIGRATE_DROP_DIRECT_ONLY_FLAG, now],
    )?;
    Ok(())
}

/// One-time migration: rename the default built-in rule-config group to the current
/// 内置规则 label and pin the built-in rule config as the public default. Adding new
/// items to the group later does not move the pinned default.
fn migrate_builtin_remote_config_group(conn: &Connection) -> rusqlite::Result<()> {
    const FLAG_KEY: &str = "builtin:remote-config-group-default:v1";
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [FLAG_KEY],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    if let Ok(raw) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'remoteConfigs'",
        [],
        |row| row.get::<_, String>(0),
    ) && let Ok(mut items) =
        serde_json::from_str::<Vec<crate::models::RemoteConfigItem>>(&raw)
    {
        let mut changed = false;
        for item in &mut items {
            if item.group == "Subgate 规则" {
                item.group = crate::rule_center::DEFAULT_RULE_GROUP.to_string();
                changed = true;
            }
        }
        let builtin_index = items.iter().position(|item| {
            item.dynamic_rule_id.as_deref() == Some(crate::rule_center::DEFAULT_RULE_ID)
                || item.builtin_id.as_deref()
                    == Some(crate::builtin_rules::SUBGATE_ONLINE_FULL_CF_ID)
        });
        if let Some(index) = builtin_index {
            for (item_index, item) in items.iter_mut().enumerate() {
                let should_default = item_index == index;
                if item.is_default != should_default {
                    item.is_default = should_default;
                    changed = true;
                }
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&items)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![FLAG_KEY, now],
    )?;
    Ok(())
}

/// One-time migration: the built-in rule-config group was previously labelled
/// "内置配置". Move stored public configs and rule sources to the current name.
fn migrate_builtin_group_label(conn: &Connection) -> rusqlite::Result<()> {
    const FLAG_KEY: &str = "builtin:rule-config-group-name:v2";
    const LEGACY_GROUP: &str = "内置配置";
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [FLAG_KEY],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    let next_group = crate::rule_center::DEFAULT_RULE_GROUP;
    if let Ok(raw) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'remoteConfigs'",
        [],
        |row| row.get::<_, String>(0),
    ) && let Ok(mut items) =
        serde_json::from_str::<Vec<crate::models::RemoteConfigItem>>(&raw)
    {
        let mut changed = false;
        for item in &mut items {
            if item.group == LEGACY_GROUP {
                item.group = next_group.to_string();
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&items)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    if let Ok(raw) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'dynamicRules'",
        [],
        |row| row.get::<_, String>(0),
    ) && let Ok(mut rules) =
        serde_json::from_str::<Vec<crate::rule_center::DynamicRule>>(&raw)
    {
        let mut changed = false;
        for rule in &mut rules {
            if rule.source.group == LEGACY_GROUP {
                rule.source.group = next_group.to_string();
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&rules)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![FLAG_KEY, now],
    )?;
    Ok(())
}

/// One-time migration: rename the legacy built-in group used as a rule source.
/// Kept separate from the public-config migration so environments that already
/// ran that step still pick up the source-group rename.
fn migrate_rule_source_group(conn: &Connection) -> rusqlite::Result<()> {
    const FLAG_KEY: &str = "builtin:rule-source-group:v1";
    let done: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [FLAG_KEY],
            |row| row.get(0),
        )
        .ok();
    if done.as_deref() == Some("true") {
        return Ok(());
    }
    let now = now_ms();
    if let Ok(raw) = conn.query_row(
        "SELECT value FROM settings WHERE key = 'dynamicRules'",
        [],
        |row| row.get::<_, String>(0),
    ) && let Ok(mut rules) =
        serde_json::from_str::<Vec<crate::rule_center::DynamicRule>>(&raw)
    {
        let mut changed = false;
        for rule in &mut rules {
            if rule.source.group == "Subgate 规则" {
                rule.source.group = crate::rule_center::DEFAULT_RULE_GROUP.to_string();
                changed = true;
            }
        }
        if changed
            && let Ok(updated) = serde_json::to_string(&rules)
        {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![updated, now],
            )?;
        }
    }
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        rusqlite::params![FLAG_KEY, now],
    )?;
    Ok(())
}

impl GuardDatabase {
    pub fn open(db_path: &str) -> rusqlite::Result<Self> {
        let stored_path = if db_path == ":memory:" {
            None
        } else {
            Some(db_path.to_string())
        };
        let conn = if db_path == ":memory:" {
            Connection::open_in_memory()?
        } else {
            if let Some(parent) = Path::new(db_path).parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = fs::create_dir_all(parent);
            }
            Connection::open(db_path)?
        };
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        // 订阅地址加密器：密钥与数据库同目录（db.key），内存库使用一次性密钥；密钥损坏或不可读写时直接失败。
        let store = crate::secure_store::SecureStore::load_for_db(db_path).map_err(|msg| {
            rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(msg)))
        })?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS request_logs (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              ts INTEGER NOT NULL,
              client_ip TEXT NOT NULL,
              user_agent TEXT NOT NULL DEFAULT '',
              method TEXT NOT NULL,
              path TEXT NOT NULL,
              query_raw TEXT NOT NULL DEFAULT '',
              request_url TEXT NOT NULL DEFAULT '',
              target TEXT NOT NULL DEFAULT '',
              config_url TEXT NOT NULL DEFAULT '',
              sub_urls_json TEXT NOT NULL DEFAULT '[]',
              sub_domains_json TEXT NOT NULL DEFAULT '[]',
              sub_ids_json TEXT NOT NULL DEFAULT '[]',
              status_code INTEGER NOT NULL,
              upstream_status INTEGER,
              latency_ms INTEGER NOT NULL DEFAULT 0,
              response_bytes INTEGER NOT NULL DEFAULT 0,
              action TEXT NOT NULL,
              matched_rule_id INTEGER,
              matched_rule_type TEXT,
              matched_rule_value TEXT,
              error_message TEXT,
              userinfo_json TEXT,
              response_kind TEXT,
              node_count INTEGER
            );

            CREATE INDEX IF NOT EXISTS idx_logs_ts ON request_logs (ts DESC);
            CREATE INDEX IF NOT EXISTS idx_logs_ts_id ON request_logs (ts DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_logs_client_ip ON request_logs (client_ip);
            CREATE INDEX IF NOT EXISTS idx_logs_action ON request_logs (action);
            CREATE INDEX IF NOT EXISTS idx_logs_target ON request_logs (target);

            CREATE TABLE IF NOT EXISTS blacklist (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              type TEXT NOT NULL,
              pattern TEXT NOT NULL,
              reason TEXT NOT NULL DEFAULT '',
              enabled INTEGER NOT NULL DEFAULT 1,
              hit_count INTEGER NOT NULL DEFAULT 0,
              last_hit_at INTEGER,
              expires_at INTEGER,
              created_by TEXT NOT NULL DEFAULT 'manual',
              created_at INTEGER NOT NULL,
              UNIQUE(type, pattern)
            );

            CREATE INDEX IF NOT EXISTS idx_blacklist_type_enabled ON blacklist (type, enabled);

            CREATE TABLE IF NOT EXISTS settings (
              key TEXT PRIMARY KEY,
              value TEXT NOT NULL,
              updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS backends (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              name TEXT NOT NULL,
              url TEXT NOT NULL UNIQUE,
              token TEXT NOT NULL DEFAULT '',
              weight INTEGER NOT NULL DEFAULT 1,
              enabled INTEGER NOT NULL DEFAULT 1,
              drain INTEGER NOT NULL DEFAULT 0,
              timeout_ms INTEGER,
              tags TEXT NOT NULL DEFAULT '',
              source TEXT NOT NULL DEFAULT 'manual',
              adapter TEXT NOT NULL DEFAULT 'subconverter',
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS converter_instances (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              name TEXT NOT NULL UNIQUE,
              engine TEXT NOT NULL,
              driver TEXT NOT NULL DEFAULT 'docker',
              status TEXT NOT NULL DEFAULT 'stopped',
              container_id TEXT NOT NULL DEFAULT '',
              container_name TEXT NOT NULL DEFAULT '',
              image TEXT NOT NULL DEFAULT '',
              image_id TEXT NOT NULL DEFAULT '',
              current_digest TEXT NOT NULL DEFAULT '',
              previous_image TEXT NOT NULL DEFAULT '',
              previous_digest TEXT NOT NULL DEFAULT '',
              previous_image_id TEXT NOT NULL DEFAULT '',
              port INTEGER NOT NULL DEFAULT 0,
              command TEXT NOT NULL DEFAULT '',
              args_json TEXT NOT NULL DEFAULT '[]',
              env_json TEXT NOT NULL DEFAULT '{}',
              docker_config_json TEXT NOT NULL DEFAULT '{}',
              binary_url TEXT NOT NULL DEFAULT '',
              binary_sha256 TEXT NOT NULL DEFAULT '',
              binary_path TEXT NOT NULL DEFAULT '',
              previous_command TEXT NOT NULL DEFAULT '',
              previous_binary_path TEXT NOT NULL DEFAULT '',
              health_url TEXT NOT NULL DEFAULT '',
              backend_id INTEGER,
              auto_update INTEGER NOT NULL DEFAULT 0,
              update_interval_sec INTEGER NOT NULL DEFAULT 3600,
              last_checked_at INTEGER,
              last_update_at INTEGER,
              last_error TEXT NOT NULL DEFAULT '',
              message TEXT NOT NULL DEFAULT '',
              token TEXT NOT NULL DEFAULT '',
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS admin_audit (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              ts INTEGER NOT NULL,
              actor TEXT NOT NULL DEFAULT 'admin',
              ip TEXT NOT NULL DEFAULT '',
              action TEXT NOT NULL,
              target TEXT NOT NULL DEFAULT '',
              detail TEXT NOT NULL DEFAULT ''
            );

            CREATE INDEX IF NOT EXISTS idx_audit_ts ON admin_audit (ts DESC);

            CREATE TABLE IF NOT EXISTS admin_remember_tokens (
              token_hash TEXT PRIMARY KEY,
              created_at INTEGER NOT NULL,
              last_used_at INTEGER NOT NULL,
              expires_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_remember_expires ON admin_remember_tokens (expires_at);

            CREATE TABLE IF NOT EXISTS ip_geo (
              ip TEXT PRIMARY KEY,
              country TEXT,
              country_code TEXT,
              region TEXT,
              city TEXT,
              isp TEXT,
              organization TEXT,
              asn INTEGER,
              timezone TEXT,
              postal_code TEXT,
              special TEXT,
              source TEXT,
              updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS short_links (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              code TEXT NOT NULL UNIQUE,
              target_path TEXT NOT NULL,
              note TEXT NOT NULL DEFAULT '',
              ttl_days INTEGER NOT NULL,
              enabled INTEGER NOT NULL DEFAULT 1,
              expires_at INTEGER NOT NULL,
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL,
              last_accessed_at INTEGER,
              access_count INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_short_links_expires ON short_links (expires_at);
            CREATE INDEX IF NOT EXISTS idx_short_links_created ON short_links (created_at DESC);

            CREATE TABLE IF NOT EXISTS agg_sources (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              name TEXT NOT NULL,
              url TEXT NOT NULL,
              user_agent TEXT NOT NULL DEFAULT '',
              note TEXT NOT NULL DEFAULT '',
              enabled INTEGER NOT NULL DEFAULT 1,
              pause_refresh INTEGER NOT NULL DEFAULT 0,
              sort_order INTEGER NOT NULL DEFAULT 0,
              refresh_interval_minutes INTEGER NOT NULL DEFAULT 0,
              last_fetch_at INTEGER,
              last_status TEXT NOT NULL DEFAULT '',
              last_error TEXT NOT NULL DEFAULT '',
              format TEXT NOT NULL DEFAULT '',
              node_count INTEGER NOT NULL DEFAULT 0,
              upload INTEGER,
              download INTEGER,
              total INTEGER,
              expire_at INTEGER,
              nodes_json TEXT NOT NULL DEFAULT '[]',
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_agg_sources_order ON agg_sources (sort_order, id);

            CREATE TABLE IF NOT EXISTS agg_profiles (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              name TEXT NOT NULL,
              description TEXT NOT NULL DEFAULT '',
              token TEXT NOT NULL UNIQUE,
              enabled INTEGER NOT NULL DEFAULT 1,
              sort_order INTEGER NOT NULL DEFAULT 0,
              source_ids_json TEXT NOT NULL DEFAULT '[]',
              include_keywords TEXT NOT NULL DEFAULT '',
              exclude_keywords TEXT NOT NULL DEFAULT '',
              region_groups INTEGER NOT NULL DEFAULT 1,
              prefix_source_name INTEGER NOT NULL DEFAULT 0,
              dedup_nodes INTEGER NOT NULL DEFAULT 0,
              rename_nodes INTEGER NOT NULL DEFAULT 0,
              keep_node_traits INTEGER NOT NULL DEFAULT 1,
              node_sort TEXT NOT NULL DEFAULT 'default',
              rule_config_url TEXT NOT NULL DEFAULT '',
              last_access_at INTEGER,
              access_count INTEGER NOT NULL DEFAULT 0,
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_agg_profiles_order ON agg_profiles (sort_order, id);

            CREATE TABLE IF NOT EXISTS agg_access_logs (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              profile_id INTEGER NOT NULL,
              ts INTEGER NOT NULL,
              client_ip TEXT NOT NULL DEFAULT '',
              user_agent TEXT NOT NULL DEFAULT '',
              format TEXT NOT NULL DEFAULT '',
              via TEXT NOT NULL DEFAULT 'direct',
              short_code TEXT NOT NULL DEFAULT '',
              rule_url TEXT NOT NULL DEFAULT '',
              node_count INTEGER NOT NULL DEFAULT 0,
              status INTEGER NOT NULL DEFAULT 200
            );

            CREATE INDEX IF NOT EXISTS idx_agg_access_logs_profile_ts
              ON agg_access_logs (profile_id, ts DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_agg_access_logs_ts
              ON agg_access_logs (ts DESC);

            DROP TABLE IF EXISTS rule_profiles;
            ",
        )?;

        // Online migrations for databases created by older versions.
        ensure_column(
            &conn,
            "request_logs",
            "request_url",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column(&conn, "request_logs", "backend_id", "INTEGER")?;
        ensure_column(&conn, "request_logs", "backend_name", "TEXT")?;
        ensure_column(
            &conn,
            "request_logs",
            "attempt_count",
            "INTEGER NOT NULL DEFAULT 1",
        )?;
        ensure_column(
            &conn,
            "request_logs",
            "failover",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            &conn,
            "request_logs",
            "attempts_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        ensure_column(&conn, "request_logs", "cache_status", "TEXT")?;
        ensure_column(&conn, "request_logs", "userinfo_json", "TEXT")?;
        ensure_column(&conn, "request_logs", "response_kind", "TEXT")?;
        ensure_column(&conn, "request_logs", "node_count", "INTEGER")?;
        ensure_column(&conn, "request_logs", "short_code", "TEXT")?;
        ensure_column(&conn, "request_logs", "resolved_url", "TEXT")?;
        ensure_column(
            &conn,
            "request_logs",
            "request_url_hash",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column(
            &conn,
            "request_logs",
            "sub_urls_hash_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        ensure_column(
            &conn,
            "short_links",
            "target_hash",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_logs_request_url_hash ON request_logs (request_url_hash);
             CREATE INDEX IF NOT EXISTS idx_short_links_target_hash ON short_links (target_hash, enabled, expires_at);",
        )?;
        ensure_column(
            &conn,
            "backends",
            "source",
            "TEXT NOT NULL DEFAULT 'manual'",
        )?;
        ensure_column(
            &conn,
            "backends",
            "adapter",
            "TEXT NOT NULL DEFAULT 'subconverter'",
        )?;
        ensure_column(
            &conn,
            "converter_instances",
            "docker_config_json",
            "TEXT NOT NULL DEFAULT '{}'",
        )?;
        ensure_column(
            &conn,
            "agg_profiles",
            "rename_nodes",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            &conn,
            "agg_profiles",
            "keep_node_traits",
            "INTEGER NOT NULL DEFAULT 1",
        )?;
        ensure_column(
            &conn,
            "agg_sources",
            "pause_refresh",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            &conn,
            "agg_sources",
            "refresh_interval_minutes",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            &conn,
            "agg_profiles",
            "prefix_source_name",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            &conn,
            "agg_profiles",
            "dedup_nodes",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            &conn,
            "agg_profiles",
            "node_sort",
            "TEXT NOT NULL DEFAULT 'default'",
        )?;
        ensure_column(
            &conn,
            "agg_profiles",
            "rule_config_url",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column(&conn, "short_links", "agg_profile_id", "INTEGER")?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_short_links_agg_profile
                 ON short_links (agg_profile_id, created_at DESC);
             CREATE INDEX IF NOT EXISTS idx_logs_backend ON request_logs (backend_id);
             CREATE INDEX IF NOT EXISTS idx_logs_subscription_ts
                 ON request_logs (ts DESC, id DESC)
                 WHERE response_kind = 'subscription';",
        )?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS star_sessions (
              token TEXT PRIMARY KEY,
              login TEXT NOT NULL,
              avatar_url TEXT NOT NULL DEFAULT '',
              starred INTEGER NOT NULL DEFAULT 0,
              owner_exempt INTEGER NOT NULL DEFAULT 0,
              verified_at INTEGER NOT NULL,
              expires_at INTEGER NOT NULL,
              github_token_enc TEXT NOT NULL DEFAULT ''
            );",
        )?;
        migrate_builtin_remote_configs(&conn)?;
        migrate_default_dynamic_rule(&conn)?;
        migrate_default_rule_display_name(&conn)?;
        migrate_drop_direct_only_groups(&conn)?;
        migrate_builtin_remote_config_group(&conn)?;
        migrate_rule_source_group(&conn)?;
        migrate_builtin_group_label(&conn)?;
        // 大表迁移放在后台执行，避免首次升级时阻塞启动。
        spawn_encryption_migration(stored_path.clone(), store.clone());

        Ok(Self {
            conn: Mutex::new(conn),
            path: stored_path,
            instance_id: NEXT_DB_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            store,
        })
    }

    /// 允许同 crate 内业务模块复用同一把数据库锁执行自定义查询。
    pub fn with_conn<T>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        crate::secure_store::with_current(self.store.clone(), || f(&conn))
    }

    pub fn insert_log(&self, entry: NewRequestLog) -> rusqlite::Result<RequestLogRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let ua_truncated = truncate_opt(&entry.user_agent, 512);
        let query_truncated = truncate_opt(&entry.query_raw, 4096);
        let request_url_truncated = truncate_opt(&entry.request_url, 4096);
        let config_url_truncated = truncate_opt(&entry.config_url, 1024);
        let resolved_truncated = entry
            .resolved_url
            .as_deref()
            .and_then(|value| truncate_opt(value, 8192));
        let sub_domains_json = if entry.sub_domains.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&entry.sub_domains).unwrap_or_else(|_| "[]".into()))
        };
        let sub_ids_json = if entry.sub_ids.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&entry.sub_ids).unwrap_or_else(|_| "[]".into()))
        };
        let userinfo_json = entry
            .userinfo
            .as_ref()
            .and_then(|u| serde_json::to_string(u).ok());
        let attempts_json = if entry.attempts.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&entry.attempts).unwrap_or_else(|_| "[]".into()))
        };

        let ua_param = ua_truncated.as_deref().unwrap_or(entry.user_agent.as_str());
        // 订阅地址类字段一律加密落库；哈希列只用于精确匹配，无法反推原文。
        let query_plain = query_truncated
            .as_deref()
            .unwrap_or(entry.query_raw.as_str());
        let request_url_plain = request_url_truncated
            .as_deref()
            .unwrap_or(entry.request_url.as_str());
        let config_url_plain = config_url_truncated
            .as_deref()
            .unwrap_or(entry.config_url.as_str());
        let resolved_url_plain = resolved_truncated.as_deref().or(entry.resolved_url.as_deref());
        let query_param = self.store.encrypt(query_plain);
        let request_url_param = self.store.encrypt(request_url_plain);
        let config_url_param = self.store.encrypt(config_url_plain);
        let resolved_url_param = resolved_url_plain.map(|value| self.store.encrypt(value));
        let sub_urls_json_param = if entry.sub_urls.is_empty() {
            "[]".to_string()
        } else {
            self.store.encrypt_list_json(&entry.sub_urls)
        };
        let request_url_hash = crate::secure_store::match_hash(request_url_plain);
        let sub_urls_hash_json = serde_json::to_string(
            &entry
                .sub_urls
                .iter()
                .map(|url| crate::secure_store::match_hash(url))
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into());
        let sub_domains_json_param = sub_domains_json.as_deref().unwrap_or("[]");
        let sub_ids_json_param = sub_ids_json.as_deref().unwrap_or("[]");
        let attempts_json_param = attempts_json.as_deref().unwrap_or("[]");

        {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO request_logs (
                    ts, client_ip, user_agent, method, path, query_raw, request_url, target, config_url,
                    sub_urls_json, sub_domains_json, sub_ids_json,
                    status_code, upstream_status, latency_ms, response_bytes, action,
                    matched_rule_id, matched_rule_type, matched_rule_value, error_message, userinfo_json,
                    backend_id, backend_name, attempt_count, failover, attempts_json, cache_status,
                    response_kind, node_count, short_code, resolved_url,
                    request_url_hash, sub_urls_hash_json
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
                    ?10, ?11, ?12,
                    ?13, ?14, ?15, ?16, ?17,
                    ?18, ?19, ?20, ?21, ?22,
                    ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34
                )",
            )?;
            stmt.execute(params![
                entry.ts,
                entry.client_ip.as_str(),
                ua_param,
                entry.method.as_str(),
                entry.path.as_str(),
                query_param.as_str(),
                request_url_param.as_str(),
                entry.target.as_str(),
                config_url_param.as_str(),
                sub_urls_json_param.as_str(),
                sub_domains_json_param,
                sub_ids_json_param,
                entry.status_code as i64,
                entry.upstream_status.map(|s| s as i64),
                entry.latency_ms as i64,
                entry.response_bytes as i64,
                entry.action.as_str(),
                entry.matched_rule_id,
                entry.matched_rule_type.map(|t| t.as_str()),
                entry.matched_rule_value.as_deref(),
                entry.error_message.as_deref(),
                userinfo_json.as_deref(),
                entry.backend_id,
                entry.backend_name.as_deref(),
                entry.attempt_count,
                entry.failover as i64,
                attempts_json_param,
                entry.cache_status.as_deref(),
                entry.response_kind.as_deref(),
                entry.node_count.map(i64::from),
                entry.short_code.as_deref(),
                resolved_url_param.as_deref(),
                request_url_hash.as_str(),
                sub_urls_hash_json.as_str(),
            ])?;
        }
        let id = conn.last_insert_rowid();

        Ok(RequestLogRecord {
            id,
            ts: entry.ts,
            client_ip: entry.client_ip,
            user_agent: ua_truncated.unwrap_or(entry.user_agent),
            method: entry.method,
            path: entry.path,
            query_raw: query_truncated.unwrap_or(entry.query_raw),
            request_url: request_url_truncated.unwrap_or(entry.request_url),
            target: entry.target,
            config_url: config_url_truncated.unwrap_or(entry.config_url),
            sub_urls: entry.sub_urls,
            sub_domains: entry.sub_domains,
            sub_ids: entry.sub_ids,
            status_code: entry.status_code,
            upstream_status: entry.upstream_status,
            latency_ms: entry.latency_ms,
            response_bytes: entry.response_bytes,
            action: entry.action,
            matched_rule_id: entry.matched_rule_id,
            matched_rule_type: entry.matched_rule_type,
            matched_rule_value: entry.matched_rule_value,
            error_message: entry.error_message,
            userinfo: entry.userinfo,
            response_kind: entry.response_kind,
            node_count: entry.node_count,
            backend_id: entry.backend_id,
            backend_name: entry.backend_name,
            attempt_count: entry.attempt_count,
            failover: entry.failover,
            attempts: entry.attempts,
            cache_status: entry.cache_status,
            short_code: entry.short_code,
            resolved_url: resolved_truncated.or(entry.resolved_url),
        })
    }

    pub fn get_log_by_id(&self, id: i64) -> rusqlite::Result<Option<RequestLogRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("SELECT * FROM request_logs WHERE id = ?1", [id], |row| {
            map_log_row(row, &self.store)
        })
            .optional()
    }

    pub fn query_logs(
        &self,
        filter: &LogQueryFilter,
    ) -> rusqlite::Result<PaginatedResponse<RequestLogRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();

        if let Some(ip) = filter.ip.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("client_ip LIKE ? ESCAPE '\\'".into());
            values.push(Box::new(like_pattern(ip)));
        }
        if let Some(sub_id) = filter.sub_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push(
                "EXISTS (SELECT 1 FROM json_each(request_logs.sub_ids_json) WHERE value = ?)".into(),
            );
            values.push(Box::new(sub_id.to_string()));
        }
        if let Some(u) = filter.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            // 订阅地址已加密，只能按哈希精确匹配，无法再做模糊检索。
            clauses.push("(request_url_hash = ? OR sub_urls_hash_json LIKE ? ESCAPE '\\')".into());
            let hash = crate::secure_store::match_hash(u);
            values.push(Box::new(hash.clone()));
            values.push(Box::new(format!("%{hash}%")));
        }
        if let Some(d) = filter.domain.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("sub_domains_json LIKE ? ESCAPE '\\'".into());
            values.push(Box::new(like_pattern(&d.to_lowercase())));
        }
        if let Some(t) = filter.target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("target = ?".into());
            values.push(Box::new(t.to_lowercase()));
        }
        if let Some(a) = filter.action.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("action = ?".into());
            values.push(Box::new(a.to_lowercase()));
        }
        if let Some(backend_id) = filter.backend_id {
            clauses.push("backend_id = ?".into());
            values.push(Box::new(backend_id));
        }
        if let Some(status) = filter.status {
            clauses.push("status_code = ?".into());
            values.push(Box::new(status));
        }
        if let Some(from) = filter.from {
            clauses.push("ts >= ?".into());
            values.push(Box::new(from));
        }
        if let Some(to) = filter.to {
            clauses.push("ts <= ?".into());
            values.push(Box::new(to));
        }
        if let Some(q) = filter.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            // 请求地址、查询串与订阅链接均已加密，关键词只扫描未加密的可见字段。
            clauses.push(
                "(client_ip LIKE ? ESCAPE '\\' OR path LIKE ? ESCAPE '\\' OR sub_ids_json LIKE ? ESCAPE '\\' OR sub_domains_json LIKE ? ESCAPE '\\' OR user_agent LIKE ? ESCAPE '\\' OR backend_name LIKE ? ESCAPE '\\' OR error_message LIKE ? ESCAPE '\\' OR short_code LIKE ? ESCAPE '\\')"
                    .into(),
            );
            let pat = like_pattern(q);
            for _ in 0..8 {
                values.push(Box::new(pat.clone()));
            }
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };

        let count_sql = format!("SELECT COUNT(*) FROM request_logs {where_sql}");
        let mut count_stmt = conn.prepare_cached(&count_sql)?;
        let total: i64 = count_stmt.query_row(
            params_from_iter(values.iter().map(|v| v.as_ref())),
            |r| r.get(0),
        )?;

        let page = filter.page.max(1);
        let page_size = filter.page_size.clamp(1, 200);
        let offset = (page - 1).saturating_mul(page_size);

        let mut list_values: Vec<Box<dyn ToSql>> = values;
        list_values.push(Box::new(page_size));
        list_values.push(Box::new(offset));

        let list_sql = format!(
            "SELECT * FROM request_logs {where_sql} ORDER BY ts DESC, id DESC LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare_cached(&list_sql)?;
        let items = stmt
            .query_map(
                params_from_iter(list_values.iter().map(|v| v.as_ref())),
                |row| map_log_row(row, &self.store),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(PaginatedResponse {
            items,
            total,
            page,
            page_size,
        })
    }

    pub fn prune_logs_older_than_days(&self, days: i64) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let cutoff = now_ms().saturating_sub(days.clamp(0, 36_500).saturating_mul(86_400_000));
        conn.execute("DELETE FROM request_logs WHERE ts < ?1", [cutoff])
    }

    /// Trim the oldest request logs so at most `max_rows` rows remain.
    pub fn prune_logs_over_max_rows(&self, max_rows: i64) -> rusqlite::Result<usize> {
        if max_rows <= 0 {
            return Ok(0);
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM request_logs WHERE id IN (
                 SELECT id FROM request_logs ORDER BY ts DESC, id DESC LIMIT -1 OFFSET ?1
             )",
            [max_rows],
        )
    }

    pub fn get_log_storage(
        &self,
        retention_days: i64,
        max_rows: i64,
        cleanup_interval_sec: u64,
    ) -> rusqlite::Result<LogStorageStats> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let (total_logs, oldest_ts, newest_ts): (i64, Option<i64>, Option<i64>) = conn.query_row(
            "SELECT COUNT(*), MIN(ts), MAX(ts) FROM request_logs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let cutoff = now_ms() - retention_days.max(0) * 86_400_000;
        let expired_logs: i64 = conn.query_row(
            "SELECT COUNT(*) FROM request_logs WHERE ts < ?1",
            [cutoff],
            |r| r.get(0),
        )?;
        let page_count: i64 = conn
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .unwrap_or(0);
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |r| r.get(0))
            .unwrap_or(0);
        Ok(LogStorageStats {
            total_logs,
            oldest_ts,
            newest_ts,
            retention_days,
            max_rows,
            cleanup_interval_sec,
            expired_logs,
            over_limit_logs: (total_logs - max_rows.max(0)).max(0),
            database_bytes: page_count.saturating_mul(page_size),
        })
    }

    pub fn clear_all_logs(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM request_logs", [])
    }

    pub fn list_short_links(
        &self,
        query: &str,
        status: &str,
        page: i64,
        page_size: i64,
        now: i64,
    ) -> rusqlite::Result<PaginatedResponse<ShortLinkRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let page = page.max(1);
        let page_size = page_size.clamp(1, 200);
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();

        let keyword = query.trim();
        if !keyword.is_empty() {
            clauses.push(
                "(code LIKE ? ESCAPE '\\' OR target_hash LIKE ? ESCAPE '\\' OR note LIKE ? ESCAPE '\\')"
                    .into(),
            );
            let pat = like_pattern(keyword);
            for _ in 0..3 {
                values.push(Box::new(pat.clone()));
            }
        }
        match status.trim().to_ascii_lowercase().as_str() {
            "active" => {
                clauses.push("enabled = 1 AND expires_at > ?".into());
                values.push(Box::new(now));
            }
            "expired" => {
                clauses.push("enabled = 1 AND expires_at <= ?".into());
                values.push(Box::new(now));
            }
            "disabled" => {
                clauses.push("enabled = 0".into());
            }
            _ => {}
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM short_links {where_sql}"),
            params_from_iter(values.iter().map(|v| v.as_ref())),
            |r| r.get(0),
        )?;
        let offset = (page - 1).saturating_mul(page_size);
        values.push(Box::new(page_size));
        values.push(Box::new(offset));
        let sql = format!(
            "SELECT * FROM short_links {where_sql} ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map(
                params_from_iter(values.iter().map(|v| v.as_ref())),
                |row| map_short_link_row(row, &self.store),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(PaginatedResponse {
            items,
            total,
            page,
            page_size,
        })
    }

    pub fn get_short_link_by_id(&self, id: i64) -> rusqlite::Result<Option<ShortLinkRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT * FROM short_links WHERE id = ?1",
            [id],
            |row| map_short_link_row(row, &self.store),
        )
        .optional()
    }

    pub fn get_short_link_by_code(&self, code: &str) -> rusqlite::Result<Option<ShortLinkRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT * FROM short_links WHERE code = ?1",
            [code],
            |row| map_short_link_row(row, &self.store),
        )
        .optional()
    }

    #[cfg(test)]
    pub fn insert_short_link(
        &self,
        code: &str,
        target_path: &str,
        note: &str,
        ttl_days: i64,
        expires_at: i64,
        now: i64,
    ) -> rusqlite::Result<ShortLinkRecord> {
        self.insert_short_link_with_profile(code, target_path, note, ttl_days, expires_at, now, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_short_link_with_profile(
        &self,
        code: &str,
        target_path: &str,
        note: &str,
        ttl_days: i64,
        expires_at: i64,
        now: i64,
        agg_profile_id: Option<i64>,
    ) -> rusqlite::Result<ShortLinkRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT INTO short_links (code, target_path, target_hash, note, ttl_days, enabled, expires_at, created_at, updated_at, agg_profile_id)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?7, ?8)",
            params![
                code,
                self.store.encrypt(target_path),
                crate::secure_store::match_hash(target_path),
                note,
                ttl_days,
                expires_at,
                now,
                agg_profile_id
            ],
        )?;
        let id = conn.last_insert_rowid();
        Ok(ShortLinkRecord {
            id,
            code: code.to_string(),
            target_path: target_path.to_string(),
            note: note.to_string(),
            ttl_days,
            enabled: true,
            expires_at,
            created_at: now,
            updated_at: now,
            last_accessed_at: None,
            access_count: 0,
        })
    }

    pub fn list_short_links_by_agg_profile(
        &self,
        profile_id: i64,
    ) -> rusqlite::Result<Vec<ShortLinkRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT * FROM short_links WHERE agg_profile_id = ?1 ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([profile_id], |row| map_short_link_row(row, &self.store))?;
        rows.collect()
    }

    pub fn count_short_links_by_agg_profiles(
        &self,
        now: i64,
    ) -> rusqlite::Result<HashMap<i64, (i64, i64)>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT agg_profile_id,
                    SUM(CASE WHEN enabled = 1 AND expires_at > ?1 THEN 1 ELSE 0 END),
                    COUNT(*)
             FROM short_links
             WHERE agg_profile_id IS NOT NULL
             GROUP BY agg_profile_id",
        )?;
        let mut out = HashMap::new();
        let rows = stmt.query_map([now], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (profile_id, active, total) = row?;
            out.insert(profile_id, (active, total));
        }
        Ok(out)
    }

    pub fn find_agg_profile_id_by_token(&self, token: &str) -> rusqlite::Result<Option<i64>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT id FROM agg_profiles WHERE token = ?1",
            [token.trim().to_ascii_lowercase()],
            |row| row.get(0),
        )
        .optional()
    }

    /// Public short link generation is stable for an unchanged conversion:
    /// reuse the oldest active link for the target when one exists, otherwise
    /// insert a new record with the supplied candidate code. Returns Ok(None)
    /// only when the candidate code already exists (caller retries with a new
    /// random code). The lookup and insert share the DB mutex, so concurrent
    /// requests cannot create duplicate active links for the same target.
    pub fn reuse_or_insert_public_short_link(
        &self,
        code: &str,
        target_path: &str,
        ttl_days: i64,
        expires_at: i64,
        now: i64,
    ) -> rusqlite::Result<Option<(ShortLinkRecord, bool)>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let existing = conn
            .query_row(
                "SELECT * FROM short_links
                 WHERE target_hash = ?1 AND enabled = 1 AND expires_at > ?2
                 ORDER BY created_at ASC, id ASC
                 LIMIT 1",
                params![crate::secure_store::match_hash(target_path), now],
                |row| map_short_link_row(row, &self.store),
            )
            .optional()?;
        if let Some(record) = existing {
            return Ok(Some((record, true)));
        }
        let code_used: i64 = conn.query_row(
            "SELECT COUNT(*) FROM short_links WHERE code = ?1",
            [code],
            |row| row.get(0),
        )?;
        if code_used > 0 {
            return Ok(None);
        }
        conn.execute(
            "INSERT INTO short_links (code, target_path, target_hash, note, ttl_days, enabled, expires_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, '', ?4, 1, ?5, ?6, ?6)",
            params![
                code,
                self.store.encrypt(target_path),
                crate::secure_store::match_hash(target_path),
                ttl_days,
                expires_at,
                now
            ],
        )?;
        let id = conn.last_insert_rowid();
        Ok(Some((
            ShortLinkRecord {
                id,
                code: code.to_string(),
                target_path: target_path.to_string(),
                note: String::new(),
                ttl_days,
                enabled: true,
                expires_at,
                created_at: now,
                updated_at: now,
                last_accessed_at: None,
                access_count: 0,
            },
            false,
        )))
    }

    /// Record a valid public hit and, when sliding renewal is enabled, extend
    /// expiry to now + ttl. Expiry writes are throttled by 60 seconds so busy
    /// short links don't cause an extra write on every single request.
    pub fn touch_short_link_access(
        &self,
        code: &str,
        now: i64,
        renew: bool,
    ) -> rusqlite::Result<Option<ShortLinkRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let Some(mut record) = conn
            .prepare_cached("SELECT * FROM short_links WHERE code = ?1")?
            .query_row([code], |row| map_short_link_row(row, &self.store))
            .optional()?
        else {
            return Ok(None);
        };
        if !record.enabled || record.expires_at <= now {
            return Ok(None);
        }

        let ttl_days = record.ttl_days.clamp(1, 3650);
        let candidate_expiry = now.saturating_add(ttl_days.saturating_mul(86_400_000));
        let persist_expiry =
            renew && candidate_expiry > record.expires_at.saturating_add(60_000);
        let next_expiry = if persist_expiry {
            candidate_expiry
        } else {
            record.expires_at
        };
        let next_updated_at = if persist_expiry {
            now
        } else {
            record.updated_at
        };
        conn.prepare_cached(
            "UPDATE short_links
             SET access_count = access_count + 1,
                 last_accessed_at = ?1,
                 expires_at = ?2,
                 updated_at = ?3
             WHERE id = ?4",
        )?
        .execute(params![now, next_expiry, next_updated_at, record.id])?;
        record.access_count = record.access_count.saturating_add(1);
        record.last_accessed_at = Some(now);
        record.expires_at = next_expiry;
        record.updated_at = next_updated_at;
        Ok(Some(record))
    }

    pub fn update_short_link(
        &self,
        id: i64,
        note: &str,
        enabled: bool,
        ttl_days: i64,
        expires_at: i64,
        now: i64,
    ) -> rusqlite::Result<Option<ShortLinkRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let changed = conn.execute(
            "UPDATE short_links
             SET note = ?1, enabled = ?2, ttl_days = ?3, expires_at = ?4, updated_at = ?5
             WHERE id = ?6",
            params![note, enabled as i64, ttl_days, expires_at, now, id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        conn.query_row(
            "SELECT * FROM short_links WHERE id = ?1",
            [id],
            |row| map_short_link_row(row, &self.store),
        )
        .optional()
    }

    pub fn delete_short_link(&self, id: i64) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn.execute("DELETE FROM short_links WHERE id = ?1", [id])? > 0)
    }

    pub fn clear_audit_logs(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM admin_audit", [])
    }

    pub fn clear_ip_geo_cache(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM ip_geo", [])
    }

    pub fn get_database_usage(&self) -> DatabaseUsage {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let page_count: i64 = conn
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .unwrap_or(0);
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |r| r.get(0))
            .unwrap_or(0);
        let freelist_count: i64 = conn
            .query_row("PRAGMA freelist_count", [], |r| r.get(0))
            .unwrap_or(0);
        let (db_file_bytes, wal_bytes, shm_bytes) = match self.path.as_deref() {
            Some(raw) => {
                let path = Path::new(raw);
                let wal_path = append_path_suffix(path, "-wal");
                let shm_path = append_path_suffix(path, "-shm");
                (
                    file_size_bytes(path),
                    file_size_bytes(&wal_path),
                    file_size_bytes(&shm_path),
                )
            }
            None => (0, 0, 0),
        };
        DatabaseUsage {
            logical_bytes: page_count.saturating_mul(page_size),
            free_bytes: freelist_count.saturating_mul(page_size),
            db_file_bytes,
            wal_bytes,
            shm_bytes,
            disk_bytes: db_file_bytes
                .saturating_add(wal_bytes)
                .saturating_add(shm_bytes),
            in_memory: self.path.is_none(),
        }
    }

    pub fn get_table_stats(&self) -> Vec<StorageTableStat> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut bytes_by_table: HashMap<String, i64> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT m.tbl_name, COALESCE(SUM(d.pgsize), 0)
             FROM dbstat d JOIN sqlite_master m ON m.name = d.name
             GROUP BY m.tbl_name",
        ) && let Ok(rows) =
            stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
        {
            for (table, bytes) in rows.flatten() {
                bytes_by_table.insert(table, bytes);
            }
        }
        STORAGE_TABLES
            .iter()
            .map(|table| {
                let rows = conn
                    .query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |r| {
                        r.get(0)
                    })
                    .unwrap_or(0);
                let bytes = bytes_by_table.get(*table).copied().unwrap_or(0);
                StorageTableStat {
                    key: (*table).to_string(),
                    rows,
                    bytes,
                }
            })
            .collect()
    }

    pub fn reclaim_space_if_needed(&self, min_free_bytes: i64) -> rusqlite::Result<bool> {
        let usage = self.get_database_usage();
        if usage.in_memory || usage.free_bytes <= 0 || usage.free_bytes < min_free_bytes {
            return Ok(false);
        }
        self.vacuum()?;
        Ok(true)
    }

    pub fn vacuum(&self) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute_batch("VACUUM")?;
        if self.path.is_some() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
        }
        Ok(())
    }

    pub fn get_stats(&self, window_hours: i64) -> rusqlite::Result<DashboardStats> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let safe_hours = window_hours.clamp(1, 168);
        let now = now_ms();
        let window_start = now - safe_hours * 3_600_000;
        let today_start = start_of_today_ms();

        type StatsRow = (
            i64,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            i64,
            Option<f64>,
            Option<i64>,
            Option<i64>,
        );
        let (
            total,
            blocked,
            ratelimited,
            errors,
            unique_ips,
            avg_latency,
            failover_requests,
            cache_hits,
        ): StatsRow = {
            let mut stmt = conn.prepare_cached(
                "SELECT
                    COUNT(*),
                    SUM(CASE WHEN action = 'block' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN action = 'ratelimit' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN action = 'error' THEN 1 ELSE 0 END),
                    COUNT(DISTINCT client_ip),
                    AVG(CASE WHEN action = 'allow' THEN latency_ms ELSE NULL END),
                    SUM(CASE WHEN failover = 1 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN action = 'allow' AND cache_status IN ('hit', 'coalesced', 'stale') THEN 1 ELSE 0 END)
                 FROM request_logs WHERE ts >= ?1",
            )?;
            stmt.query_row([window_start], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
        };

        let today_requests: i64 = {
            let mut stmt = conn.prepare_cached(
                "SELECT COUNT(*) FROM request_logs WHERE ts >= ?1",
            )?;
            stmt.query_row([today_start], |r| r.get(0))?
        };

        let active_rules: i64 = {
            let mut stmt = conn.prepare_cached(
                "SELECT COUNT(*) FROM blacklist WHERE enabled = 1 AND (expires_at IS NULL OR expires_at > ?1)",
            )?;
            stmt.query_row([now], |r| r.get(0))?
        };

        let hour_ms = 3_600_000_i64;
        let current_hour = (now / hour_ms) * hour_ms;
        let first_bucket = current_hour - (safe_hours - 1) * hour_ms;

        let mut timeline = Vec::with_capacity(safe_hours as usize);
        for i in 0..safe_hours {
            let bucket_ts = first_bucket + i * hour_ms;
            timeline.push(TimeBucket {
                bucket_ts,
                label: format_hour_label(bucket_ts, safe_hours),
                total: 0,
                blocked: 0,
                errors: 0,
            });
        }

        {
            let mut bucket_stmt = conn.prepare_cached(
                "SELECT
                    CAST(ts / 3600000 AS INTEGER) * 3600000 AS bucket_ts,
                    COUNT(*),
                    SUM(CASE WHEN action IN ('block', 'ratelimit') THEN 1 ELSE 0 END),
                    SUM(CASE WHEN action = 'error' THEN 1 ELSE 0 END)
                 FROM request_logs
                 WHERE ts >= ?1
                 GROUP BY bucket_ts",
            )?;
            let bucket_rows = bucket_stmt.query_map([first_bucket], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })?;
            for row in bucket_rows {
                let (bts, btotal, bblocked, berrors) = row?;
                if bts >= first_bucket {
                    let offset = bts - first_bucket;
                    if offset % hour_ms == 0 {
                        let idx = (offset / hour_ms) as usize;
                        if idx < timeline.len() {
                            timeline[idx].total = btotal;
                            timeline[idx].blocked = bblocked.unwrap_or(0);
                            timeline[idx].errors = berrors.unwrap_or(0);
                        }
                    }
                }
            }
        }

        let top_ips = {
            let mut ip_stmt = conn.prepare_cached(
                "SELECT client_ip, COUNT(*) as cnt FROM request_logs WHERE ts >= ?1 GROUP BY client_ip ORDER BY cnt DESC LIMIT 8",
            )?;
            ip_stmt
                .query_map([window_start], |r| {
                    Ok(TopItem {
                        value: r.get(0)?,
                        count: r.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut domain_stmt = conn.prepare_cached(
            "SELECT j.value, COUNT(*) AS cnt
             FROM (
               SELECT sub_domains_json AS raw FROM request_logs
               WHERE ts >= ?1 AND response_kind = 'subscription'
               ORDER BY ts DESC LIMIT 5000
             ) recent, json_each(recent.raw) j
             GROUP BY j.value
             ORDER BY cnt DESC, j.value ASC
             LIMIT 8",
        )?;
        let top_domains = domain_stmt
            .query_map([window_start], |r| {
                Ok(TopItem {
                    value: r.get(0)?,
                    count: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut id_stmt = conn.prepare_cached(
            "SELECT j.value, COUNT(*) AS cnt
             FROM (
               SELECT sub_ids_json AS raw FROM request_logs
               WHERE ts >= ?1 AND response_kind = 'subscription'
               ORDER BY ts DESC LIMIT 5000
             ) recent, json_each(recent.raw) j
             GROUP BY j.value
             ORDER BY cnt DESC, j.value ASC
             LIMIT 8",
        )?;
        let top_sub_ids = id_stmt
            .query_map([window_start], |r| {
                Ok(TopItem {
                    value: r.get(0)?,
                    count: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(DashboardStats {
            window_hours: safe_hours,
            total_requests: total,
            today_requests,
            blocked_requests: blocked.unwrap_or(0),
            ratelimited_requests: ratelimited.unwrap_or(0),
            error_requests: errors.unwrap_or(0),
            unique_ips,
            active_blacklist_rules: active_rules,
            avg_latency_ms: avg_latency.map(|v| v.round() as i64).unwrap_or(0),
            failover_requests: failover_requests.unwrap_or(0),
            cache_hits: cache_hits.unwrap_or(0),
            timeline,
            top_domains,
            top_sub_ids,
            top_ips,
        })
    }

    pub fn list_blacklist(
        &self,
        rule_type: Option<&str>,
        include_disabled: bool,
    ) -> rusqlite::Result<Vec<BlacklistEntry>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut clauses = Vec::new();
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();

        if let Some(t) = rule_type.map(str::trim).filter(|s| !s.is_empty() && *s != "all") {
            clauses.push("type = ?");
            values.push(Box::new(t.to_string()));
        }
        if !include_disabled {
            clauses.push("enabled = 1");
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };

        let mut stmt = conn.prepare(&format!(
            "SELECT * FROM blacklist {where_sql} ORDER BY created_at DESC, id DESC"
        ))?;
        let items = stmt
            .query_map(
                params_from_iter(values.iter().map(|v| v.as_ref())),
                map_blacklist_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    pub fn get_blacklist_by_id(&self, id: i64) -> rusqlite::Result<Option<BlacklistEntry>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("SELECT * FROM blacklist WHERE id = ?1", [id], map_blacklist_row)
            .optional()
    }

    pub fn upsert_blacklist(
        &self,
        input: &BlacklistInput,
        created_by: &str,
    ) -> rusqlite::Result<BlacklistEntry> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        upsert_blacklist_on(&conn, input, created_by, now_ms())
    }

    pub fn update_blacklist(
        &self,
        id: i64,
        patch: &BlacklistPatch,
    ) -> rusqlite::Result<Option<BlacklistEntry>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let current = conn
            .query_row("SELECT * FROM blacklist WHERE id = ?1", [id], map_blacklist_row)
            .optional()?;
        let Some(cur) = current else {
            return Ok(None);
        };

        let pattern = patch
            .pattern
            .as_deref()
            .map(|p| {
                if cur.rule_type == BlacklistType::Domain {
                    p.trim().to_lowercase()
                } else {
                    p.trim().to_string()
                }
            })
            .unwrap_or(cur.pattern);
        let reason = patch
            .reason
            .as_deref()
            .map(|r| truncate_chars(r.trim(), 300))
            .unwrap_or(cur.reason);
        let enabled = if patch.enabled.unwrap_or(cur.enabled) {
            1_i64
        } else {
            0_i64
        };
        let expires_at = patch.expires_at.unwrap_or(cur.expires_at);

        conn.execute(
            "UPDATE blacklist SET pattern = ?1, reason = ?2, enabled = ?3, expires_at = ?4 WHERE id = ?5",
            params![pattern, reason, enabled, expires_at, id],
        )?;

        conn.query_row("SELECT * FROM blacklist WHERE id = ?1", [id], map_blacklist_row)
            .optional()
    }

    pub fn delete_blacklist(&self, id: i64) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let changes = conn.execute("DELETE FROM blacklist WHERE id = ?1", [id])?;
        Ok(changes > 0)
    }

    pub fn record_blacklist_hit(&self, id: i64) {
        let conn = self.conn.lock().expect("db mutex poisoned");
        if let Ok(mut stmt) = conn.prepare_cached(
            "UPDATE blacklist SET hit_count = hit_count + 1, last_hit_at = ?1 WHERE id = ?2",
        ) {
            let _ = stmt.execute(params![now_ms(), id]);
        }
    }

    pub fn cleanup_expired_blacklist(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM blacklist WHERE expires_at IS NOT NULL AND expires_at <= ?1",
            [now_ms()],
        )
    }

    /// Load the salted administrator password hash changed from the admin console.
    pub fn load_admin_password_hash(&self) -> Option<String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let raw = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'adminPasswordHash'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()?;
        let hash = serde_json::from_str::<String>(&raw).ok()?;
        let valid = if let Some(rest) = hash.strip_prefix("argon2id$") {
            let mut parts = rest.split('$');
            matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(salt), Some(digest), None) if !salt.is_empty() && !digest.is_empty()
            )
        } else {
            matches!(hash.split_once(':'), Some((salt, digest)) if !salt.is_empty() && !digest.is_empty())
        };
        valid.then_some(hash)
    }

    pub fn get_app_setting(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn set_app_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now_ms()],
        )?;
        Ok(())
    }

    pub fn delete_app_setting(&self, key: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn save_admin_password_hash(&self, hash: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let raw = serde_json::to_string(hash).unwrap_or_else(|_| "\"\"".into());
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES ('adminPasswordHash', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![raw, now_ms()],
        )?;
        Ok(())
    }

    /// Persist a hashed remember-me login token (raw token never stored in SQLite).
    pub fn save_remember_token(&self, token_hash: &str, expires_at: i64) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        conn.execute(
            "DELETE FROM admin_remember_tokens WHERE expires_at <= ?1",
            params![now],
        )?;
        conn.execute(
            "INSERT INTO admin_remember_tokens (token_hash, created_at, last_used_at, expires_at)
             VALUES (?1, ?2, ?2, ?3)
             ON CONFLICT(token_hash) DO UPDATE SET
               last_used_at = excluded.last_used_at,
               expires_at = excluded.expires_at",
            params![token_hash, now, expires_at],
        )?;
        Ok(())
    }

    pub fn validate_remember_token(&self, token_hash: &str) -> Option<i64> {
        if token_hash.is_empty() {
            return None;
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        let expires_at = conn
            .query_row(
                "SELECT expires_at FROM admin_remember_tokens WHERE token_hash = ?1",
                [token_hash],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .ok()
            .flatten()?;
        if expires_at > now {
            Some(expires_at)
        } else {
            let _ = conn.execute(
                "DELETE FROM admin_remember_tokens WHERE token_hash = ?1",
                [token_hash],
            );
            None
        }
    }

    /// Sliding renewal: extend a still-valid remember token and record last use.
    pub fn renew_remember_token(
        &self,
        token_hash: &str,
        expires_at: i64,
    ) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        let affected = conn.execute(
            "UPDATE admin_remember_tokens
             SET last_used_at = ?1, expires_at = ?2
             WHERE token_hash = ?3 AND expires_at > ?1",
            params![now, expires_at, token_hash],
        )?;
        Ok(affected > 0)
    }

    pub fn delete_remember_token(&self, token_hash: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM admin_remember_tokens WHERE token_hash = ?1",
            [token_hash],
        )?;
        Ok(())
    }

    pub fn delete_all_remember_tokens(&self) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM admin_remember_tokens", [])?;
        Ok(())
    }

    pub fn cleanup_expired_remember_tokens(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM admin_remember_tokens WHERE expires_at <= ?1",
            params![now_ms()],
        )
    }

    pub fn load_settings(&self, defaults: &RuntimeSettings) -> RuntimeSettings {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let Ok(mut stmt) = conn.prepare("SELECT key, value FROM settings") else {
            return defaults.clone();
        };
        let mut map = HashMap::new();
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                map.insert(row.0, row.1);
            }
        }

        fn parse_field<T: serde::de::DeserializeOwned>(
            map: &HashMap<String, String>,
            key: &str,
            fallback: T,
        ) -> T {
            map.get(key)
                .and_then(|raw| serde_json::from_str::<T>(raw).ok())
                .unwrap_or(fallback)
        }

        /// 兼容旧版全局代理开关：缺少 proxyMode 时按 proxyEnabled true→proxy、false→direct 迁移。
        fn parse_proxy_mode_field(map: &HashMap<String, String>, fallback: String) -> String {
            if let Some(raw) = map.get("proxyMode")
                && let Ok(mode) = serde_json::from_str::<String>(raw)
                && let Ok(mode) = crate::net_proxy::normalize_proxy_mode(&mode)
            {
                return mode;
            }
            if let Some(raw) = map.get("proxyEnabled")
                && let Ok(enabled) = serde_json::from_str::<bool>(raw)
            {
                return if enabled {
                    crate::net_proxy::PROXY_MODE_CUSTOM.into()
                } else {
                    crate::net_proxy::PROXY_MODE_DIRECT.into()
                };
            }
            fallback
        }

        RuntimeSettings {
            rate_limit_enabled: parse_field(&map, "rateLimitEnabled", defaults.rate_limit_enabled),
            rate_limit_max: parse_field(&map, "rateLimitMax", defaults.rate_limit_max),
            rate_limit_window_sec: parse_field(
                &map,
                "rateLimitWindowSec",
                defaults.rate_limit_window_sec,
            ),
            auto_ban_enabled: parse_field(&map, "autoBanEnabled", defaults.auto_ban_enabled),
            auto_ban_threshold: parse_field(&map, "autoBanThreshold", defaults.auto_ban_threshold),
            auto_ban_duration_min: parse_field(
                &map,
                "autoBanDurationMin",
                defaults.auto_ban_duration_min,
            ),
            log_retention_days: parse_field(&map, "logRetentionDays", defaults.log_retention_days),
            log_max_rows: parse_field(&map, "logMaxRows", defaults.log_max_rows),
            sub_id_rate_limit_enabled: parse_field(
                &map,
                "subIdRateLimitEnabled",
                defaults.sub_id_rate_limit_enabled,
            ),
            sub_id_rate_limit_max: parse_field(
                &map,
                "subIdRateLimitMax",
                defaults.sub_id_rate_limit_max,
            ),
            sub_id_rate_limit_window_sec: parse_field(
                &map,
                "subIdRateLimitWindowSec",
                defaults.sub_id_rate_limit_window_sec,
            ),
            trust_proxy: parse_field(&map, "trustProxy", defaults.trust_proxy),
            trusted_proxies: parse_field(&map, "trustedProxies", defaults.trusted_proxies.clone()),
            version_provider: parse_field(&map, "versionProvider", defaults.version_provider.clone()),
            brand_name: parse_field(&map, "brandName", defaults.brand_name.clone()),
            default_subscription_name: parse_field(
                &map,
                "defaultSubscriptionName",
                defaults.default_subscription_name.clone(),
            ),
            brand_icon: parse_field(&map, "brandIcon", defaults.brand_icon.clone()),
            geo_mode: parse_field(&map, "geoMode", defaults.geo_mode.clone()),
            geo_local_db_path: parse_field(
                &map,
                "geoLocalDbPath",
                defaults.geo_local_db_path.clone(),
            ),
            public_base_url: parse_field(
                &map,
                "publicBaseUrl",
                defaults.public_base_url.clone(),
            ),
            builtin_rules_enabled: parse_field(
                &map,
                "builtinRulesEnabled",
                defaults.builtin_rules_enabled,
            ),
            builtin_fetch_mode: parse_field(
                &map,
                "builtinFetchMode",
                defaults.builtin_fetch_mode.clone(),
            ),
            region_policy_geo_fallback: parse_field(
                &map,
                "regionPolicyGeoFallback",
                defaults.region_policy_geo_fallback,
            ),
            region_policy_conflict: parse_field(
                &map,
                "regionPolicyConflict",
                defaults.region_policy_conflict.clone(),
            ),
            region_priority: parse_field(
                &map,
                "regionPriority",
                defaults.region_priority.clone(),
            ),
            rule_postprocess: parse_field(
                &map,
                "rulePostprocess",
                defaults.rule_postprocess.clone(),
            ),
            dynamic_rules: parse_field(
                &map,
                "dynamicRules",
                defaults.dynamic_rules.clone(),
            ),
            short_link_enabled: parse_field(
                &map,
                "shortLinkEnabled",
                defaults.short_link_enabled,
            ),
            short_link_default_ttl_days: parse_field(
                &map,
                "shortLinkDefaultTtlDays",
                defaults.short_link_default_ttl_days,
            ),
            short_link_sliding_renewal: parse_field(
                &map,
                "shortLinkSlidingRenewal",
                defaults.short_link_sliding_renewal,
            ),
            short_link_public_base_url: parse_field(
                &map,
                "shortLinkPublicBaseUrl",
                defaults.short_link_public_base_url.clone(),
            ),
            short_link_create_per_minute: parse_field(
                &map,
                "shortLinkCreatePerMinute",
                defaults.short_link_create_per_minute,
            ),
            public_page_enabled: parse_field(
                &map,
                "publicPageEnabled",
                defaults.public_page_enabled,
            ),
            public_convert_enabled: parse_field(
                &map,
                "publicConvertEnabled",
                defaults.public_convert_enabled,
            ),
            public_aggregation_enabled: parse_field(
                &map,
                "publicAggregationEnabled",
                defaults.public_aggregation_enabled,
            ),
            remote_configs: parse_field(
                &map,
                "remoteConfigs",
                defaults.remote_configs.clone(),
            ),
            remote_config_tag_palette: parse_field(
                &map,
                "remoteConfigTagPalette",
                defaults.remote_config_tag_palette.clone(),
            ),
            announcements: parse_field(&map, "announcements", defaults.announcements.clone()),
            node_mask_enabled: parse_field(&map, "nodeMaskEnabled", defaults.node_mask_enabled),
            node_mask_public_base_url: parse_field(
                &map,
                "nodeMaskPublicBaseUrl",
                defaults.node_mask_public_base_url.clone(),
            ),
            agg_default_refresh_minutes: parse_field(
                &map,
                "aggDefaultRefreshMinutes",
                defaults.agg_default_refresh_minutes,
            )
            .clamp(MIN_AGG_REFRESH_MINUTES, MAX_AGG_REFRESH_MINUTES),
            proxy_mode: parse_proxy_mode_field(&map, defaults.proxy_mode.clone()),
            proxy_url: parse_field(&map, "proxyUrl", defaults.proxy_url.clone()),
            proxy_bypass: parse_field(&map, "proxyBypass", defaults.proxy_bypass.clone()),
            mask_subscription_urls: parse_field(
                &map,
                "maskSubscriptionUrls",
                defaults.mask_subscription_urls,
            ),
            star_gate: parse_field(&map, "starGate", defaults.star_gate.clone()),
        }
    }

    pub fn save_settings(&self, settings: &RuntimeSettings) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        let tx = conn.transaction()?;
        let pairs = settings_pairs(settings);

        tx.execute(
            "DELETE FROM settings WHERE key IN ('subIdParams', 'subIdRegex', 'versionPrefix', 'versionSuffix', 'backupEnabled', 'backupIntervalHours', 'backupKeep')",
            [],
        )?;
        for (k, v) in pairs {
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![k, v, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_routing(&self, defaults: &RoutingSettings) -> RoutingSettings {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let raw = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'routing'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten();
        raw.and_then(|s| serde_json::from_str::<RoutingSettings>(&s).ok())
            .unwrap_or_else(|| defaults.clone())
            .normalized()
    }

    pub fn save_routing(&self, routing: &RoutingSettings) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let raw = serde_json::to_string(routing).unwrap_or_else(|_| "{}".into());
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES ('routing', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![raw, now_ms()],
        )?;
        Ok(())
    }

    pub fn apply_config_import(&self, plan: &ConfigImportPlan) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        let now = now_ms();
        if let Some(backends) = &plan.backends {
            let existing = {
                let mut stmt = tx.prepare("SELECT * FROM backends ORDER BY id ASC")?;
                stmt.query_map([], map_backend_row)?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            let existing_by_url: HashMap<String, BackendRecord> = existing
                .iter()
                .cloned()
                .map(|record| (record.url.clone(), record))
                .collect();
            let incoming_urls: HashSet<&str> =
                backends.iter().map(|item| item.url.as_str()).collect();
            for record in &existing {
                if record.source != "managed" && !incoming_urls.contains(record.url.as_str()) {
                    tx.execute("DELETE FROM backends WHERE id = ?1", [record.id])?;
                }
            }
            for item in backends {
                let token = match &item.token {
                    Some(value) => value.clone(),
                    None => existing_by_url
                        .get(&item.url)
                        .map(|record| record.token.clone())
                        .unwrap_or_default(),
                };
                if let Some(old) = existing_by_url.get(&item.url) {
                    tx.execute(
                        "UPDATE backends SET name = ?1, url = ?2, token = ?3, weight = ?4, enabled = ?5,
                            drain = ?6, timeout_ms = ?7, tags = ?8, adapter = ?9, updated_at = ?10 WHERE id = ?11",
                        params![
                            item.name,
                            item.url,
                            token,
                            item.weight.max(1) as i64,
                            item.enabled as i64,
                            item.drain as i64,
                            item.timeout_ms.map(|value| value as i64),
                            item.tags,
                            item.adapter,
                            now,
                            old.id
                        ],
                    )?;
                } else {
                    tx.execute(
                        "INSERT INTO backends (name, url, token, weight, enabled, drain, timeout_ms, tags, adapter, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                        params![
                            item.name,
                            item.url,
                            token,
                            item.weight.max(1) as i64,
                            item.enabled as i64,
                            item.drain as i64,
                            item.timeout_ms.map(|value| value as i64),
                            item.tags,
                            item.adapter,
                            now
                        ],
                    )?;
                }
            }
        }
        if let Some(routing) = &plan.routing {
            let raw = serde_json::to_string(routing).unwrap_or_else(|_| "{}".into());
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('routing', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![raw, now],
            )?;
        }
        if let Some(settings) = &plan.settings {
            tx.execute(
                "DELETE FROM settings WHERE key IN ('subIdParams', 'subIdRegex', 'versionPrefix', 'versionSuffix', 'backupEnabled', 'backupIntervalHours', 'backupKeep')",
                [],
            )?;
            for (key, value) in settings_pairs(settings) {
                tx.execute(
                    "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                    params![key, value, now],
                )?;
            }
        }
        if let Some(entries) = &plan.blacklist {
            for input in entries {
                upsert_blacklist_on(&tx, input, "import", now)?;
            }
        }
        if let Some(raw) = &plan.alerts_json {
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![crate::alert::ALERT_SETTINGS_KEY, raw, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_backends(&self) -> rusqlite::Result<Vec<BackendRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare("SELECT * FROM backends ORDER BY id ASC")?;
        let items = stmt
            .query_map([], map_backend_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    pub fn get_backend(&self, id: i64) -> rusqlite::Result<Option<BackendRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("SELECT * FROM backends WHERE id = ?1", [id], map_backend_row)
            .optional()
    }

    pub fn backend_count(&self) -> rusqlite::Result<i64> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("SELECT COUNT(*) FROM backends", [], |r| r.get(0))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_backend(
        &self,
        name: &str,
        url: &str,
        token: &str,
        weight: u32,
        enabled: bool,
        drain: bool,
        timeout_ms: Option<u64>,
        tags: &str,
        source: &str,
    ) -> rusqlite::Result<BackendRecord> {
        self.insert_backend_with_adapter(
            name,
            url,
            token,
            weight,
            enabled,
            drain,
            timeout_ms,
            tags,
            source,
            "subconverter",
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_backend_with_adapter(
        &self,
        name: &str,
        url: &str,
        token: &str,
        weight: u32,
        enabled: bool,
        drain: bool,
        timeout_ms: Option<u64>,
        tags: &str,
        source: &str,
        adapter: &str,
    ) -> rusqlite::Result<BackendRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        let source = if source.trim().is_empty() { "manual" } else { source.trim() };
        let adapter = if adapter.trim().is_empty() {
            "subconverter"
        } else {
            adapter.trim()
        };
        conn.execute(
            "INSERT INTO backends (name, url, token, weight, enabled, drain, timeout_ms, tags, source, adapter, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
            params![
                name,
                url,
                token,
                weight.max(1) as i64,
                enabled as i64,
                drain as i64,
                timeout_ms.map(|v| v as i64),
                tags,
                source,
                adapter,
                now
            ],
        )?;
        let id = conn.last_insert_rowid();
        Ok(BackendRecord {
            id,
            name: name.trim().to_string(),
            url: url.trim().to_string(),
            token: token.trim().to_string(),
            weight: weight.max(1),
            enabled,
            drain,
            timeout_ms,
            tags: tags.trim().to_string(),
            source: source.to_string(),
            adapter: adapter.to_string(),
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update_backend(&self, record: &BackendRecord) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let adapter = if record.adapter.trim().is_empty() {
            "subconverter"
        } else {
            record.adapter.trim()
        };
        conn.execute(
            "UPDATE backends SET name = ?1, url = ?2, token = ?3, weight = ?4, enabled = ?5,
                drain = ?6, timeout_ms = ?7, tags = ?8, source = ?9, adapter = ?10,
                updated_at = ?11 WHERE id = ?12",
            params![
                record.name,
                record.url,
                record.token,
                record.weight.max(1) as i64,
                record.enabled as i64,
                record.drain as i64,
                record.timeout_ms.map(|v| v as i64),
                record.tags,
                record.source,
                adapter,
                now_ms(),
                record.id
            ],
        )?;
        Ok(())
    }

    pub fn delete_backend(&self, id: i64) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let affected = conn.execute("DELETE FROM backends WHERE id = ?1", [id])?;
        Ok(affected > 0)
    }

    pub fn insert_audit(
        &self,
        actor: &str,
        ip: &str,
        action: &str,
        target: &str,
        detail: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT INTO admin_audit (ts, actor, ip, action, target, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                now_ms(),
                truncate_chars(actor, 64),
                truncate_chars(ip, 64),
                truncate_chars(action, 80),
                truncate_chars(target, 160),
                truncate_chars(detail, 2000)
            ],
        )?;
        Ok(())
    }

    pub fn list_audit(
        &self,
        page: i64,
        page_size: i64,
    ) -> rusqlite::Result<PaginatedResponse<AuditLogRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let page = page.max(1);
        let page_size = page_size.clamp(1, 200);
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM admin_audit", [], |r| r.get(0))?;
        let offset = (page - 1).saturating_mul(page_size);
        let mut stmt = conn.prepare(
            "SELECT * FROM admin_audit ORDER BY ts DESC, id DESC LIMIT ?1 OFFSET ?2",
        )?;
        let items = stmt
            .query_map(params![page_size, offset], map_audit_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(PaginatedResponse {
            items,
            total,
            page,
            page_size,
        })
    }

    pub fn prune_audit(&self, keep: i64) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM admin_audit WHERE id NOT IN (
                SELECT id FROM admin_audit ORDER BY ts DESC, id DESC LIMIT ?1
             )",
            [keep.max(100)],
        )
    }

    pub fn get_ip_geo(&self, ip: &str, min_updated_at: i64) -> Option<IpGeoInfo> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT country, country_code, region, city, isp, organization, asn, timezone, postal_code, special, source
             FROM ip_geo WHERE ip = ?1 AND updated_at >= ?2",
            params![ip, min_updated_at],
            |row| {
                Ok(IpGeoInfo {
                    ip: ip.to_string(),
                    country: row.get(0)?,
                    country_code: row.get(1)?,
                    region: row.get(2)?,
                    city: row.get(3)?,
                    isp: row.get(4)?,
                    organization: row.get(5)?,
                    asn: row.get::<_, Option<i64>>(6)?.and_then(|v| u32::try_from(v).ok()),
                    timezone: row.get(7)?,
                    postal_code: row.get(8)?,
                    special: row.get(9)?,
                    source: row.get(10)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn save_ip_geo(&self, ip: &str, info: &IpGeoInfo, now: i64) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.prepare_cached(
            "INSERT INTO ip_geo (
                ip, country, country_code, region, city, isp, organization,
                asn, timezone, postal_code, special, source, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(ip) DO UPDATE SET
                country = excluded.country,
                country_code = excluded.country_code,
                region = excluded.region,
                city = excluded.city,
                isp = excluded.isp,
                organization = excluded.organization,
                asn = excluded.asn,
                timezone = excluded.timezone,
                postal_code = excluded.postal_code,
                special = excluded.special,
                source = excluded.source,
                updated_at = excluded.updated_at",
        )?
        .execute(params![
            ip,
            info.country.as_deref(),
            info.country_code.as_deref(),
            info.region.as_deref(),
            info.city.as_deref(),
            info.isp.as_deref(),
            info.organization.as_deref(),
            info.asn.map(i64::from),
            info.timezone.as_deref(),
            info.postal_code.as_deref(),
            info.special.as_deref(),
            info.source.as_deref(),
            now,
        ])?;
        Ok(())
    }

    pub fn list_subscriptions(
        &self,
        hours: i64,
        limit: i64,
    ) -> rusqlite::Result<Vec<SubscriptionInsight>> {
        struct Acc {
            key: String,
            sub_id: String,
            requests: i64,
            node_count: Option<u32>,
            latest_log_id: i64,
            first_seen: i64,
            last_seen: i64,
            upload: Option<u64>,
            download: Option<u64>,
            total: Option<u64>,
            expire: Option<u64>,
            domains: Vec<String>,
            urls: Vec<String>,
            seen_userinfo: bool,
        }
        type RawSubRow = (i64, i64, String, String, Option<String>, String, Option<i64>);
        let raw_rows: Vec<RawSubRow> = {
            let conn = self.conn.lock().expect("db mutex poisoned");
            let cutoff = now_ms() - hours.clamp(1, 24 * 365) * 3_600_000;
            let mut stmt = conn.prepare_cached(
                "SELECT id, ts, sub_ids_json, sub_domains_json, userinfo_json, sub_urls_json, node_count FROM request_logs
                 WHERE ts >= ?1
                   AND response_kind = 'subscription'
                   AND (sub_ids_json != '[]' OR sub_urls_json != '[]' OR sub_domains_json != '[]')
                 ORDER BY ts DESC, id DESC",
            )?;
            let rows = stmt.query_map([cutoff], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut map: HashMap<String, Acc> = HashMap::new();
        let mut keys: Vec<String> = Vec::new();
        for (log_id, ts, ids_raw, domains_raw, userinfo_raw, urls_raw, node_count_raw) in raw_rows {
            let domains = parse_string_vec(domains_raw);
            let urls = self.store.decrypt_list_json(&urls_raw);
            let ids = parse_string_vec(ids_raw);
            let userinfo = parse_userinfo(userinfo_raw);
            let node_count = node_count_raw.and_then(|v| u32::try_from(v).ok());
            let mut targets: Vec<(String, String)> = Vec::new();
            for id in ids {
                let id = id.trim().to_string();
                if !id.is_empty() {
                    targets.push((format!("id:{id}"), id));
                }
            }
            if targets.is_empty() {
                let label = urls
                    .iter()
                    .map(|value| value.trim())
                    .find(|value| !value.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        domains
                            .iter()
                            .map(|value| value.trim())
                            .find(|value| !value.is_empty())
                            .map(str::to_string)
                    });
                if let Some(label) = label {
                    targets.push((format!("addr:{label}"), String::new()));
                }
            }
            for (key, sub_id) in targets {
                if !map.contains_key(&key) {
                    keys.push(key.clone());
                    map.insert(
                        key.clone(),
                        Acc {
                            key: key.clone(),
                            sub_id,
                            requests: 0,
                            node_count: None,
                            latest_log_id: log_id,
                            first_seen: ts,
                            last_seen: ts,
                            upload: None,
                            download: None,
                            total: None,
                            expire: None,
                            domains: Vec::new(),
                            urls: Vec::new(),
                            seen_userinfo: false,
                        },
                    );
                }
                let Some(entry) = map.get_mut(&key) else {
                    continue;
                };
                entry.requests += 1;
                entry.first_seen = entry.first_seen.min(ts);
                entry.last_seen = entry.last_seen.max(ts);
                if log_id > entry.latest_log_id {
                    entry.latest_log_id = log_id;
                }
                if entry.node_count.is_none() && let Some(count) = node_count {
                    entry.node_count = Some(count);
                }
                if !entry.seen_userinfo
                    && let Some(u) = &userinfo
                {
                    entry.upload = u.upload;
                    entry.download = u.download;
                    entry.total = u.total;
                    entry.expire = u.expire;
                    entry.seen_userinfo = true;
                }
                for d in &domains {
                    if entry.domains.len() < 5 && !entry.domains.contains(d) {
                        entry.domains.push(d.clone());
                    }
                }
                for u in &urls {
                    if entry.urls.len() < 20 && !entry.urls.contains(u) {
                        entry.urls.push(u.clone());
                    }
                }
            }
        }
        let mut list: Vec<SubscriptionInsight> = keys
            .into_iter()
            .filter_map(|key| map.remove(&key))
            .map(|a| SubscriptionInsight {
                key: a.key,
                sub_id: a.sub_id,
                sub_urls: a.urls,
                requests: a.requests,
                node_count: a.node_count,
                latest_log_id: a.latest_log_id,
                first_seen: a.first_seen,
                last_seen: a.last_seen,
                upload: a.upload,
                download: a.download,
                total: a.total,
                expire: a.expire,
                domains: a.domains,
            })
            .collect();
        list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then_with(|| b.requests.cmp(&a.requests)));
        list.truncate(limit.clamp(1, 500) as usize);
        Ok(list)
    }

}


impl GuardDatabase {
    fn map_converter_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<crate::converters::ConverterRecord> {
        Ok(crate::converters::ConverterRecord {
            id: row.get(0)?,
            name: row.get(1)?,
            engine: row.get(2)?,
            driver: row.get(3)?,
            status: row.get(4)?,
            container_id: row.get(5)?,
            container_name: row.get(6)?,
            image: row.get(7)?,
            image_id: row.get(8)?,
            current_digest: row.get(9)?,
            previous_image: row.get(10)?,
            previous_digest: row.get(11)?,
            previous_image_id: row.get(12)?,
            port: row.get::<_, i64>(13)? as u16,
            command: row.get(14)?,
            args_json: row.get(15)?,
            env_json: row.get(16)?,
            binary_url: row.get(17)?,
            binary_sha256: row.get(18)?,
            binary_path: row.get(19)?,
            previous_command: row.get(20)?,
            previous_binary_path: row.get(21)?,
            health_url: row.get(22)?,
            backend_id: row.get(23)?,
            auto_update: row.get::<_, i64>(24)? != 0,
            update_interval_sec: row.get::<_, i64>(25)? as u64,
            last_checked_at: row.get(26)?,
            last_update_at: row.get(27)?,
            last_error: row.get(28)?,
            message: row.get(29)?,
            token: row.get(30)?,
            created_at: row.get(31)?,
            updated_at: row.get(32)?,
            docker_config_json: row.get(33)?,
        })
    }

    const CONVERTER_COLS: &'static str = "id, name, engine, driver, status, container_id, container_name, image, image_id, current_digest, previous_image, previous_digest, previous_image_id, port, command, args_json, env_json, binary_url, binary_sha256, binary_path, previous_command, previous_binary_path, health_url, backend_id, auto_update, update_interval_sec, last_checked_at, last_update_at, last_error, message, token, created_at, updated_at, docker_config_json";

    pub fn list_converters(&self) -> rusqlite::Result<Vec<crate::converters::ConverterRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let sql = format!("SELECT {} FROM converter_instances ORDER BY id ASC", Self::CONVERTER_COLS);
        let mut stmt = conn.prepare(&sql)?;
        let items = stmt
            .query_map([], Self::map_converter_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    pub fn get_converter(&self, id: i64) -> rusqlite::Result<Option<crate::converters::ConverterRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let sql = format!("SELECT {} FROM converter_instances WHERE id = ?1", Self::CONVERTER_COLS);
        conn.query_row(&sql, [id], Self::map_converter_row).optional()
    }

    pub fn get_converter_by_name(&self, name: &str) -> rusqlite::Result<Option<crate::converters::ConverterRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let sql = format!("SELECT {} FROM converter_instances WHERE name = ?1", Self::CONVERTER_COLS);
        conn.query_row(&sql, [name], Self::map_converter_row).optional()
    }

    pub fn insert_converter(&self, record: &crate::converters::ConverterRecord) -> rusqlite::Result<crate::converters::ConverterRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        let created = if record.created_at > 0 { record.created_at } else { now };
        let updated = if record.updated_at > 0 { record.updated_at } else { now };
        conn.execute(
            "INSERT INTO converter_instances (
                name, engine, driver, status, container_id, container_name, image, image_id,
                current_digest, previous_image, previous_digest, previous_image_id, port, command,
                args_json, env_json, docker_config_json, binary_url, binary_sha256, binary_path, previous_command,
                previous_binary_path, health_url, backend_id, auto_update, update_interval_sec,
                last_checked_at, last_update_at, last_error, message, token,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33)",
            params![
                record.name,
                record.engine,
                record.driver,
                record.status,
                record.container_id,
                record.container_name,
                record.image,
                record.image_id,
                record.current_digest,
                record.previous_image,
                record.previous_digest,
                record.previous_image_id,
                record.port as i64,
                record.command,
                record.args_json,
                record.env_json,
                record.docker_config_json,
                record.binary_url,
                record.binary_sha256,
                record.binary_path,
                record.previous_command,
                record.previous_binary_path,
                record.health_url,
                record.backend_id,
                record.auto_update as i64,
                record.update_interval_sec as i64,
                record.last_checked_at,
                record.last_update_at,
                record.last_error,
                record.message,
                record.token,
                created,
                updated,
            ],
        )?;
        let id = conn.last_insert_rowid();
        let mut out = record.clone();
        out.id = id;
        out.created_at = created;
        out.updated_at = updated;
        Ok(out)
    }

    pub fn update_converter(&self, record: &crate::converters::ConverterRecord) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "UPDATE converter_instances SET name = ?1, engine = ?2, driver = ?3, status = ?4,
                container_id = ?5, container_name = ?6, image = ?7, image_id = ?8,
                current_digest = ?9, previous_image = ?10, previous_digest = ?11,
                previous_image_id = ?12, port = ?13, command = ?14, args_json = ?15,
                env_json = ?16, docker_config_json = ?17, binary_url = ?18, binary_sha256 = ?19, binary_path = ?20,
                previous_command = ?21, previous_binary_path = ?22, health_url = ?23,
                backend_id = ?24, auto_update = ?25, update_interval_sec = ?26,
                last_checked_at = ?27, last_update_at = ?28, last_error = ?29, message = ?30,
                token = ?31, updated_at = ?32
             WHERE id = ?33",
            params![
                record.name,
                record.engine,
                record.driver,
                record.status,
                record.container_id,
                record.container_name,
                record.image,
                record.image_id,
                record.current_digest,
                record.previous_image,
                record.previous_digest,
                record.previous_image_id,
                record.port as i64,
                record.command,
                record.args_json,
                record.env_json,
                record.docker_config_json,
                record.binary_url,
                record.binary_sha256,
                record.binary_path,
                record.previous_command,
                record.previous_binary_path,
                record.health_url,
                record.backend_id,
                record.auto_update as i64,
                record.update_interval_sec as i64,
                record.last_checked_at,
                record.last_update_at,
                record.last_error,
                record.message,
                record.token,
                now_ms(),
                record.id,
            ],
        )?;
        Ok(())
    }

    pub fn delete_converter(&self, id: i64) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let affected = conn.execute("DELETE FROM converter_instances WHERE id = ?1", [id])?;
        Ok(affected > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_log(ts: i64) -> NewRequestLog {
        NewRequestLog {
            ts,
            client_ip: "127.0.0.1".into(),
            user_agent: "test".into(),
            method: "GET".into(),
            path: "/sub".into(),
            query_raw: String::new(),
            request_url: "http://127.0.0.1/sub".into(),
            target: "clash".into(),
            config_url: String::new(),
            sub_urls: Vec::new(),
            sub_domains: Vec::new(),
            sub_ids: Vec::new(),
            status_code: 200,
            upstream_status: Some(200),
            latency_ms: 1,
            response_bytes: 2,
            action: RequestAction::Allow,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            error_message: None,
            userinfo: None,
            response_kind: None,
            node_count: None,
            backend_id: None,
            backend_name: None,
            attempt_count: 1,
            failover: false,
            attempts: Vec::new(),
            cache_status: None,
            short_code: None,
            resolved_url: None,
        }
    }

    #[test]
    fn log_storage_stats_and_retention_caps() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        for i in 0..5 {
            // Logs older than one day so the retention-day pruning assertion is deterministic.
            db.insert_log(sample_log(now - 10 * 86_400_000 - i * 1000)).unwrap();
        }
        let stats = db.get_log_storage(30, 1_000, 3_600).unwrap();
        assert_eq!(stats.total_logs, 5);
        assert!(stats.oldest_ts.is_some() && stats.newest_ts.is_some());
        assert_eq!(stats.expired_logs, 0);
        assert_eq!(stats.over_limit_logs, 0);
        assert!(stats.database_bytes > 0);

        assert_eq!(db.prune_logs_over_max_rows(3).unwrap(), 2);
        let stats = db.get_log_storage(30, 3, 3_600).unwrap();
        assert_eq!(stats.total_logs, 3);
        assert_eq!(stats.over_limit_logs, 0);

        assert!(db.prune_logs_older_than_days(0).unwrap() >= 3);
        assert_eq!(db.get_log_storage(30, 3, 3_600).unwrap().total_logs, 0);
    }

    #[test]
    fn extreme_pagination_and_retention_do_not_overflow() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        db.insert_log(sample_log(now)).unwrap();
        let page = db
            .query_logs(&LogQueryFilter {
                page: i64::MAX,
                page_size: 200,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert!(page.items.is_empty());

        db.insert_audit("admin", "127.0.0.1", "demo.action", "target", "detail")
            .unwrap();
        let audit = db.list_audit(i64::MAX, 200).unwrap();
        assert_eq!(audit.total, 1);
        assert!(audit.items.is_empty());

        assert_eq!(db.prune_logs_older_than_days(i64::MAX).unwrap(), 0);
        assert_eq!(db.query_logs(&LogQueryFilter::default()).unwrap().total, 1);
    }

    #[test]
    fn subscription_encryption_migration_rewrites_legacy_plaintext() {
        let db = GuardDatabase::open(":memory:").unwrap();
        // 模拟旧版本写入的明文行（新版本写入时已自动加密）。
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO short_links (code, target_path, note, ttl_days, enabled, expires_at, created_at, updated_at)
                 VALUES ('legacy', 'https://legacy.example.com/sub?token=1', '', 30, 1, 9999999999999, 1, 1)",
                [],
            )?;
            conn.execute(
                "INSERT INTO request_logs (ts, client_ip, user_agent, method, path, query_raw, request_url, target, config_url, sub_urls_json, sub_domains_json, sub_ids_json, status_code, action)
                 VALUES (1, '127.0.0.1', '', 'GET', '/sub', 'token=1', 'https://legacy.example.com/sub?token=1', 'clash', '', '[]', '[]', '[]', 200, 'allow')",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        let store = db.secure_store();
        db.with_conn(|conn| migrate_subscription_encryption(conn, &store))
            .unwrap();

        let raw_target: String = db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT target_path FROM short_links WHERE code = 'legacy'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert!(crate::secure_store::is_encrypted(&raw_target));
        let link = db.get_short_link_by_code("legacy").unwrap().unwrap();
        assert_eq!(link.target_path, "https://legacy.example.com/sub?token=1");

        let raw_url: String = db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT request_url FROM request_logs WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert!(crate::secure_store::is_encrypted(&raw_url));
        let log = db.get_log_by_id(1).unwrap().unwrap();
        assert_eq!(log.request_url, "https://legacy.example.com/sub?token=1");

    }

    #[test]
    fn settings_roundtrip_includes_version_branding() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let settings = RuntimeSettings {
            version_provider: "my-provider".into(),
            brand_name: "我的面板".into(),
            brand_icon: "data:image/png;base64,AAAA".into(),
            rate_limit_max: 42,
            trust_proxy: true,
            trusted_proxies: "127.0.0.1,10.0.0.0/8".into(),
            node_mask_enabled: true,
            node_mask_public_base_url: "https://sub.example.com".into(),
            agg_default_refresh_minutes: 120,
            announcements: vec![crate::models::AnnouncementItem {
                id: "notice".into(),
                title: "维护通知".into(),
                content: "今晚维护".into(),
                ..crate::models::AnnouncementItem::default()
            }],
            proxy_mode: "proxy".into(),
            proxy_url: "http://127.0.0.1:7890/".into(),
            proxy_bypass: "example.com".into(),
            mask_subscription_urls: false,
            star_gate: crate::star_gate::StarGateSettings {
                client_id: "Iv1.abc123".into(),
                repo: "geekMus/subgate".into(),
            },
            ..Default::default()
        };
        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.version_provider, "my-provider");
        assert_eq!(loaded.brand_name, "我的面板");
        assert_eq!(loaded.brand_icon, "data:image/png;base64,AAAA");
        assert_eq!(loaded.rate_limit_max, 42);
        assert!(loaded.trust_proxy);
        assert_eq!(loaded.trusted_proxies, "127.0.0.1,10.0.0.0/8");
        assert!(loaded.node_mask_enabled);
        assert_eq!(loaded.node_mask_public_base_url, "https://sub.example.com");
        assert_eq!(loaded.agg_default_refresh_minutes, 120);
        assert_eq!(loaded.announcements.len(), 1);
        assert_eq!(loaded.announcements[0].title, "维护通知");
        assert_eq!(loaded.proxy_mode, "proxy");
        assert_eq!(loaded.proxy_url, "http://127.0.0.1:7890/");
        assert_eq!(loaded.proxy_bypass, "example.com");
        assert!(!loaded.mask_subscription_urls);
        assert_eq!(loaded.star_gate.client_id, "Iv1.abc123");
        assert_eq!(loaded.star_gate.repo, "geekMus/subgate");
    }

    #[test]
    fn update_star_session_status_keeps_token_ciphertext_intact() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let original_enc = db.secure_store().encrypt("gh-token-secret");
        db.upsert_star_session("sess-1", "alice", "", false, false, 100, 200, &original_enc)
            .unwrap();
        let updated = db
            .update_star_session_status("sess-1", "alice", "https://avatar", true, false, 300, 400)
            .unwrap();
        assert!(updated);
        let raw_enc: String = db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT github_token_enc FROM star_sessions WHERE token = 'sess-1'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(raw_enc, original_enc, "状态更新不应重新加密令牌");
        let rec = db.star_session("sess-1").unwrap().unwrap();
        assert!(rec.starred);
        assert_eq!(rec.avatar_url, "https://avatar");
        assert_eq!(rec.verified_at, 300);
        assert_eq!(rec.expires_at, 400);
        assert_eq!(rec.github_token, "gh-token-secret");
    }

    #[test]
    fn legacy_proxy_enabled_switch_migrates_to_proxy_mode() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let write = |key: &str, value: &str| {
            let conn = db.conn.lock().expect("db mutex poisoned");
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)\r\n                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![key, value, 1_i64],
            )
            .unwrap();
        };
        let clear = |key: &str| {
            let conn = db.conn.lock().expect("db mutex poisoned");
            conn.execute("DELETE FROM settings WHERE key = ?1", params![key])
                .unwrap();
        };

        write("proxyEnabled", "true");
        write("proxyUrl", "\"http://127.0.0.1:7890/\"");
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.proxy_mode, crate::net_proxy::PROXY_MODE_CUSTOM);
        assert_eq!(loaded.proxy_url, "http://127.0.0.1:7890/");

        write("proxyEnabled", "false");
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.proxy_mode, crate::net_proxy::PROXY_MODE_DIRECT);

        // proxyMode 存在时优先于旧开关
        write("proxyMode", "\"system\"");
        write("proxyEnabled", "true");
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.proxy_mode, crate::net_proxy::PROXY_MODE_SYSTEM);

        // 非法模式回落到默认值
        write("proxyMode", "\"toggle\"");
        clear("proxyEnabled");
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.proxy_mode, crate::net_proxy::PROXY_MODE_DIRECT);
    }

    #[test]
    fn remember_tokens_validate_renew_and_revoke() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let future = now_ms() + 86_400_000;
        db.save_remember_token("hash-a", future).unwrap();
        assert_eq!(db.validate_remember_token("hash-a"), Some(future));
        let renewed = future + 86_400_000;
        assert!(db.renew_remember_token("hash-a", renewed).unwrap());
        assert_eq!(db.validate_remember_token("hash-a"), Some(renewed));
        assert!(!db.renew_remember_token("missing", renewed).unwrap());

        db.save_remember_token("hash-b", future).unwrap();
        db.delete_remember_token("hash-a").unwrap();
        assert!(db.validate_remember_token("hash-a").is_none());
        assert_eq!(db.validate_remember_token("hash-b"), Some(future));

        db.save_remember_token("expired", now_ms() - 1).unwrap();
        assert!(db.validate_remember_token("expired").is_none());
        db.save_remember_token("hash-c", future).unwrap();
        db.delete_all_remember_tokens().unwrap();
        assert!(db.validate_remember_token("hash-b").is_none());
        assert!(db.validate_remember_token("hash-c").is_none());
    }

    #[test]
    fn subscription_insights_count_confirmed_subscription_responses() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        let mut confirmed = sample_log(now - 3000);
        confirmed.sub_ids = vec!["sub-a".into()];
        confirmed.sub_urls = vec!["https://a.example.com/api/v1/subscribe?token=token_a".into()];
        confirmed.response_kind = Some("subscription".into());
        confirmed.node_count = Some(12);
        confirmed.userinfo = Some(SubscriptionUserInfo {
            upload: Some(100),
            download: Some(200),
            total: Some(1000),
            expire: Some(1_800_000_000),
            raw: "upload=100; download=200; total=1000; expire=1800000000".into(),
        });
        let confirmed_id = db.insert_log(confirmed).unwrap().id;
        let mut legacy = sample_log(now - 2000);
        legacy.sub_ids = vec!["sub-a".into()];
        legacy.response_kind = None;
        db.insert_log(legacy).unwrap();
        let mut other = sample_log(now - 1000);
        other.sub_ids = vec!["sub-a".into()];
        other.response_kind = Some("other".into());
        db.insert_log(other).unwrap();

        let insights = db.list_subscriptions(24, 10).unwrap();
        assert_eq!(insights.len(), 1);
        assert_eq!(insights[0].sub_id, "sub-a");
        assert_eq!(
            insights[0].sub_urls,
            vec!["https://a.example.com/api/v1/subscribe?token=token_a"]
        );
        // 只有后端确认的订阅响应计入；无响应类型与明确非订阅响应均不计入
        assert_eq!(insights[0].requests, 1);
        assert_eq!(insights[0].key, "id:sub-a");
        assert_eq!(insights[0].node_count, Some(12));
        assert_eq!(insights[0].upload, Some(100));
        assert_eq!(insights[0].download, Some(200));
        assert_eq!(insights[0].total, Some(1000));
        assert_eq!(insights[0].expire, Some(1_800_000_000));
        assert_eq!(insights[0].latest_log_id, confirmed_id);

        let mut newer = sample_log(now - 500);
        newer.sub_ids = vec!["sub-a".into()];
        newer.response_kind = Some("subscription".into());
        newer.node_count = Some(24);
        newer.userinfo = Some(SubscriptionUserInfo {
            upload: Some(300),
            download: Some(400),
            total: Some(2000),
            expire: Some(1_900_000_000),
            raw: "upload=300; download=400; total=2000; expire=1900000000".into(),
        });
        let newer_id = db.insert_log(newer).unwrap().id;
        let insights = db.list_subscriptions(24, 10).unwrap();
        assert_eq!(insights[0].requests, 2);
        assert_eq!(insights[0].node_count, Some(24));
        assert_eq!(insights[0].upload, Some(300));
        assert_eq!(insights[0].download, Some(400));
        assert_eq!(insights[0].total, Some(2000));
        assert_eq!(insights[0].expire, Some(1_900_000_000));
        assert_eq!(insights[0].latest_log_id, newer_id);

        let mut address_only = sample_log(now - 200);
        address_only.sub_urls = vec!["https://feed.example.com/sub".into()];
        address_only.sub_domains = vec!["feed.example.com".into()];
        address_only.response_kind = Some("subscription".into());
        db.insert_log(address_only).unwrap();
        let insights = db.list_subscriptions(24, 10).unwrap();
        let by_address = insights
            .iter()
            .find(|item| item.key == "addr:https://feed.example.com/sub")
            .expect("subscription without an id should group by its address");
        assert!(by_address.sub_id.is_empty());
        assert_eq!(by_address.sub_urls, vec!["https://feed.example.com/sub"]);
        assert_eq!(by_address.requests, 1);
    }

    #[test]
    fn subscription_insights_aggregate_all_logs_in_window() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        let total = 8_005;
        for i in 0..total {
            let mut entry = sample_log(now - (total - i) * 100);
            entry.sub_ids = vec!["sub-heavy".into()];
            entry.response_kind = Some("subscription".into());
            db.insert_log(entry).unwrap();
        }
        let insights = db.list_subscriptions(24, 10).unwrap();
        assert_eq!(insights.len(), 1);
        assert_eq!(insights[0].sub_id, "sub-heavy");
        assert_eq!(insights[0].requests, total);
    }

    #[test]
    fn stats_rankings_only_count_confirmed_subscriptions() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        let mut confirmed = sample_log(now - 2000);
        confirmed.sub_ids = vec!["sub-a".into()];
        confirmed.sub_domains = vec!["good.example".into()];
        confirmed.response_kind = Some("subscription".into());
        db.insert_log(confirmed).unwrap();

        let mut other = sample_log(now - 1000);
        other.sub_ids = vec!["sub-other".into()];
        other.sub_domains = vec!["other.example".into()];
        other.response_kind = Some("other".into());
        db.insert_log(other).unwrap();

        let stats = db.get_stats(24).unwrap();
        assert_eq!(stats.top_sub_ids.len(), 1);
        assert_eq!(stats.top_sub_ids[0].value, "sub-a");
        assert_eq!(stats.top_domains.len(), 1);
        assert_eq!(stats.top_domains[0].value, "good.example");
    }

    #[test]
    fn ip_geo_cache_roundtrips_and_honors_ttl() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let info = IpGeoInfo {
            ip: "223.5.5.5".into(),
            country: Some("China".into()),
            country_code: Some("CN".into()),
            region: Some("Zhejiang".into()),
            city: Some("Hangzhou".into()),
            isp: Some("Alibaba".into()),
            organization: None,
            asn: Some(45102),
            timezone: Some("Asia/Shanghai".into()),
            postal_code: None,
            special: None,
            source: Some("ip.sb".into()),
        };
        db.save_ip_geo("223.5.5.5", &info, 1_000).unwrap();
        let loaded = db.get_ip_geo("223.5.5.5", 500).unwrap();
        assert_eq!(loaded.city.as_deref(), Some("Hangzhou"));
        assert_eq!(loaded.asn, Some(45102));
        assert!(db.get_ip_geo("223.5.5.5", 1_001).is_none());
        assert!(db.get_ip_geo("2001:4860:4860::8888", 0).is_none());
    }

    #[test]
    fn backend_adapter_roundtrips_and_defaults_to_subconverter() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let legacy = db
            .insert_backend("default-adapter", "http://127.0.0.1:25500", "", 1, true, false, None, "", "manual")
            .unwrap();
        assert_eq!(legacy.adapter, "subconverter");
        let loaded = db.get_backend(legacy.id).unwrap().unwrap();
        assert_eq!(loaded.adapter, "subconverter");

        let created = db
            .insert_backend_with_adapter(
                "explicit-adapter",
                "http://127.0.0.1:25501",
                "",
                1,
                true,
                false,
                None,
                "",
                "manual",
                "subconverter",
            )
            .unwrap();
        assert_eq!(created.adapter, "subconverter");
        let mut changed = created.clone();
        changed.adapter = "subconverter".into();
        changed.tags = "adapter-test".into();
        db.update_backend(&changed).unwrap();
        let updated = db.get_backend(created.id).unwrap().unwrap();
        assert_eq!(updated.adapter, "subconverter");
        assert_eq!(updated.tags, "adapter-test");
    }

    #[test]
    fn storage_overview_counts_tables_and_clears_runtime_data() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        db.insert_log(sample_log(now)).unwrap();
        db.insert_audit("admin", "127.0.0.1", "settings.update", "guard settings", "test")
            .unwrap();
        db.insert_backend("keep", "http://127.0.0.1:25500", "", 1, true, false, None, "", "manual")
            .unwrap();
        let geo = IpGeoInfo {
            ip: "223.5.5.5".into(),
            country: Some("China".into()),
            ..Default::default()
        };
        db.save_ip_geo("223.5.5.5", &geo, now).unwrap();

        let usage = db.get_database_usage();
        assert!(usage.in_memory);
        assert_eq!(usage.disk_bytes, 0);
        assert!(usage.logical_bytes > 0);

        let stats = db.get_table_stats();
        let find = |key: &str| stats.iter().find(|item| item.key == key).unwrap();
        assert_eq!(find("request_logs").rows, 1);
        assert_eq!(find("admin_audit").rows, 1);
        assert_eq!(find("ip_geo").rows, 1);
        assert_eq!(find("backends").rows, 1);
        assert!(find("request_logs").bytes > 0);
        assert!(find("admin_audit").bytes > 0);

        assert_eq!(db.clear_all_logs().unwrap(), 1);
        assert_eq!(db.clear_audit_logs().unwrap(), 1);
        assert_eq!(db.clear_ip_geo_cache().unwrap(), 1);
        db.vacuum().unwrap();

        let stats = db.get_table_stats();
        let find = |key: &str| stats.iter().find(|item| item.key == key).unwrap();
        assert_eq!(find("request_logs").rows, 0);
        assert_eq!(find("admin_audit").rows, 0);
        assert_eq!(find("ip_geo").rows, 0);
        assert_eq!(find("backends").rows, 1);
    }

    #[test]
    fn file_database_usage_shrinks_after_cleanup_and_vacuum() {
        let path = std::env::temp_dir().join(format!("subgate-storage-{}.db", now_ms()));
        let path_str = path.to_string_lossy().to_string();
        {
            let db = GuardDatabase::open(&path_str).unwrap();
            let now = now_ms();
            for i in 0..120 {
                let mut log = sample_log(now + i);
                log.query_raw = "x".repeat(4096);
                db.insert_log(log).unwrap();
            }
            let before = db.get_database_usage();
            assert!(!before.in_memory);
            assert!(before.logical_bytes > 200_000);
            assert!(before.db_file_bytes + before.wal_bytes > 0);

            assert_eq!(db.clear_all_logs().unwrap(), 120);
            db.vacuum().unwrap();
            let after = db.get_database_usage();
            assert!(after.logical_bytes < before.logical_bytes);
            assert!(after.disk_bytes < before.disk_bytes);
            assert!(after.free_bytes <= 8192);
        }
        let _ = std::fs::remove_file(&path);
        for suffix in ["-wal", "-shm"] {
            let mut raw = path.as_os_str().to_os_string();
            raw.push(suffix);
            let _ = std::fs::remove_file(std::path::PathBuf::from(raw));
        }
    }

    #[test]
    fn log_filters_escape_like_wildcards_and_match_sub_id_exactly() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        let mut first = sample_log(now);
        first.client_ip = "10.0.0.1".into();
        first.sub_ids = vec!["sub-a".into()];
        first.request_url = "https://edge.example.com/sub?target=clash".into();
        first.backend_id = Some(11);
        first.backend_name = Some("后端甲".into());
        let first_id = db.insert_log(first).unwrap().id;
        let mut second = sample_log(now + 1);
        second.client_ip = "10.0.0.2".into();
        second.sub_ids = vec!["sub-ab".into()];
        second.query_raw = "100%_done".into();
        second.backend_id = Some(22);
        second.backend_name = Some("后端乙".into());
        second.error_message = Some("upstream timeout marker 规则X".into());
        let second_id = db.insert_log(second).unwrap().id;

        let filter = |sub_id: Option<&str>, q: Option<&str>, ip: Option<&str>| LogQueryFilter {
            sub_id: sub_id.map(str::to_string),
            q: q.map(str::to_string),
            ip: ip.map(str::to_string),
            page_size: 50,
            ..Default::default()
        };
        let exact = db.query_logs(&filter(Some("sub-a"), None, None)).unwrap();
        assert_eq!(exact.total, 1);
        assert_eq!(exact.items[0].id, first_id);

        // 请求地址与查询串已加密，关键词检索不再扫描这些列。
        let encrypted_hidden = db.query_logs(&filter(None, Some("%_"), None)).unwrap();
        assert_eq!(encrypted_hidden.total, 0);

        let no_wildcard = db.query_logs(&filter(None, None, Some("10.0.0_"))).unwrap();
        assert_eq!(no_wildcard.total, 0);
        let prefix = db.query_logs(&filter(None, None, Some("10.0.0."))).unwrap();
        assert_eq!(prefix.total, 2);

        let by_backend = db
            .query_logs(&LogQueryFilter {
                backend_id: Some(11),
                page_size: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(by_backend.total, 1);
        assert_eq!(by_backend.items[0].id, first_id);

        let by_backend_name = db.query_logs(&filter(None, Some("后端乙"), None)).unwrap();
        assert_eq!(by_backend_name.total, 1);
        assert_eq!(by_backend_name.items[0].id, second_id);
        let by_error = db.query_logs(&filter(None, Some("timeout marker"), None)).unwrap();
        assert_eq!(by_error.total, 1);
        assert_eq!(by_error.items[0].id, second_id);
        // 地址已加密：URL 片段检索不再可用，改用完整地址的哈希精确匹配。
        let by_url_fragment = db.query_logs(&filter(None, Some("edge.example.com"), None)).unwrap();
        assert_eq!(by_url_fragment.total, 0);
        let by_request_url = db
            .query_logs(&LogQueryFilter {
                url: Some("https://edge.example.com/sub?target=clash".into()),
                page_size: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(by_request_url.total, 1);
        assert_eq!(by_request_url.items[0].id, first_id);
        assert_eq!(
            by_request_url.items[0].request_url,
            "https://edge.example.com/sub?target=clash"
        );
    }

    #[test]
    fn settings_roundtrip_persists_geo_configuration() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let mut settings = RuntimeSettings::default();
        assert_eq!(settings.trusted_proxies, "127.0.0.1,::1");
        settings.geo_mode = "local".into();
        settings.geo_local_db_path = "/data/GeoLite2-City.mmdb".into();
        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.geo_mode, "local");
        assert_eq!(loaded.geo_local_db_path, "/data/GeoLite2-City.mmdb");
    }

    #[test]
    fn reclaim_space_if_needed_honors_threshold() {
        let path = std::env::temp_dir().join(format!("subgate-reclaim-{}.db", now_ms()));
        let path_str = path.to_string_lossy().to_string();
        {
            let db = GuardDatabase::open(&path_str).unwrap();
            let now = now_ms();
            for i in 0..100 {
                let mut log = sample_log(now + i);
                log.query_raw = "x".repeat(4096);
                db.insert_log(log).unwrap();
            }
            assert_eq!(db.clear_all_logs().unwrap(), 100);
            let before = db.get_database_usage();
            assert!(before.free_bytes > 0);
            assert!(!db.reclaim_space_if_needed(before.free_bytes + 1).unwrap());
            assert!(db.reclaim_space_if_needed(1).unwrap());
            let after = db.get_database_usage();
            assert!(after.free_bytes <= 8192);
            assert!(after.logical_bytes < before.logical_bytes);
        }
        let _ = std::fs::remove_file(&path);
        for suffix in ["-wal", "-shm"] {
            let mut raw = path.as_os_str().to_os_string();
            raw.push(suffix);
            let _ = std::fs::remove_file(std::path::PathBuf::from(raw));
        }
    }

    #[test]
    fn short_links_crud_listing_renewal_and_settings_roundtrip() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let day = 86_400_000_i64;
        let t0 = 1_800_000_000_000_i64;

        let active = db
            .insert_short_link(
                "abc23456",
                "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
                "main link",
                90,
                t0 + 90 * day,
                t0,
            )
            .unwrap();
        assert_eq!(active.access_count, 0);
        let expired = db
            .insert_short_link(
                "expired2",
                "/sub?target=singbox&url=https%3A%2F%2Fexample.com%2Fsub",
                "",
                30,
                t0 - 1,
                t0 - 30 * day,
            )
            .unwrap();
        assert_eq!(expired.code, "expired2");

        let all = db.list_short_links("", "", 1, 20, t0).unwrap();
        assert_eq!(all.total, 2);
        let only_active = db.list_short_links("", "active", 1, 20, t0).unwrap();
        assert_eq!(only_active.total, 1);
        assert_eq!(only_active.items[0].code, "abc23456");
        let only_expired = db.list_short_links("", "expired", 1, 20, t0).unwrap();
        assert_eq!(only_expired.total, 1);
        assert_eq!(only_expired.items[0].code, "expired2");
        let search = db.list_short_links("main", "", 1, 20, t0).unwrap();
        assert_eq!(search.total, 1);

        // Remaining one day -> a valid hit renews to the link's full 90 days.
        let near_expiry = db
            .insert_short_link(
                "renew234",
                "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
                "",
                90,
                t0 + day,
                t0,
            )
            .unwrap();
        let touched = db
            .touch_short_link_access("renew234", t0 + day / 2, true)
            .unwrap()
            .unwrap();
        assert_eq!(touched.access_count, 1);
        assert_eq!(touched.last_accessed_at, Some(t0 + day / 2));
        assert_eq!(touched.expires_at, near_expiry.expires_at.max(t0 + day / 2 + 90 * day));
        // Within 60 seconds the expiry write is throttled, but the hit is counted.
        let touched_again = db
            .touch_short_link_access("renew234", t0 + day / 2 + 1_000, true)
            .unwrap()
            .unwrap();
        assert_eq!(touched_again.access_count, 2);
        assert_eq!(touched_again.expires_at, touched.expires_at);
        // Renewal disabled keeps expiry unchanged.
        let no_renew = db
            .touch_short_link_access("abc23456", t0 + day, false)
            .unwrap()
            .unwrap();
        assert_eq!(no_renew.expires_at, active.expires_at);
        assert_eq!(no_renew.access_count, 1);
        // Expired links cannot be revived through public hits.
        assert!(db.touch_short_link_access("expired2", t0, true).unwrap().is_none());

        let updated = db
            .update_short_link(active.id, "renamed", false, 45, t0 + 45 * day, t0 + 2 * day)
            .unwrap()
            .unwrap();
        assert_eq!(updated.note, "renamed");
        assert!(!updated.enabled);
        assert_eq!(updated.ttl_days, 45);
        assert_eq!(updated.expires_at, t0 + 45 * day);
        assert!(db.touch_short_link_access("abc23456", t0 + 3 * day, true).unwrap().is_none());
        let disabled = db.list_short_links("", "disabled", 1, 20, t0 + 3 * day).unwrap();
        assert_eq!(disabled.total, 1);
        assert_eq!(disabled.items[0].id, active.id);
        assert!(db.delete_short_link(active.id).unwrap());
        assert!(!db.delete_short_link(active.id).unwrap());
        assert!(db.get_short_link_by_id(active.id).unwrap().is_none());

        let mut settings = RuntimeSettings::default();
        assert!(settings.short_link_enabled);
        assert_eq!(settings.short_link_default_ttl_days, 90);
        assert!(settings.short_link_sliding_renewal);
        assert_eq!(settings.short_link_create_per_minute, 10);
        assert!(settings.public_page_enabled);
        assert!(settings.public_convert_enabled);
        assert!(settings.public_aggregation_enabled);
        settings.short_link_enabled = false;
        settings.public_page_enabled = false;
        settings.public_convert_enabled = false;
        settings.public_aggregation_enabled = false;
        settings.short_link_default_ttl_days = 45;
        settings.short_link_sliding_renewal = false;
        settings.short_link_public_base_url = "https://sub.example.com".into();
        settings.short_link_create_per_minute = 7;
        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert!(!loaded.short_link_enabled);
        assert_eq!(loaded.short_link_default_ttl_days, 45);
        assert!(!loaded.short_link_sliding_renewal);
        assert_eq!(loaded.short_link_public_base_url, "https://sub.example.com");
        assert_eq!(loaded.short_link_create_per_minute, 7);
        assert!(!loaded.public_page_enabled);
        assert!(!loaded.public_convert_enabled);
        assert!(!loaded.public_aggregation_enabled);
        assert!(db.get_table_stats().iter().any(|t| t.key == "short_links"));
    }

    #[test]
    fn settings_remote_configs_roundtrip_and_explicit_empty_list_persists() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let mut settings = RuntimeSettings::default();
        assert_eq!(settings.remote_configs.len(), 1);
        assert_eq!(db.load_settings(&RuntimeSettings::default()).remote_configs.len(), 1);

        settings.remote_configs = vec![
            crate::models::RemoteConfigItem {
                group: "自定义".into(),
                label: "我的配置".into(),
                url: "https://example.com/custom.ini".into(),
                tags: vec![crate::models::RemoteConfigTag {
                    text: "推荐".into(),
                    color: "#2563eb".into(),
                }],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            crate::models::RemoteConfigItem {
                group: "自定义".into(),
                label: "备用配置".into(),
                url: "https://example.com/backup.ini".into(),
                tags: vec![],
                is_default: true,
                builtin_id: None,
                dynamic_rule_id: None,
            },
        ];
        settings.remote_config_tag_palette = vec!["#112233".into(), "#445566".into()];
        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.remote_configs, settings.remote_configs);
        assert_eq!(loaded.remote_config_tag_palette, settings.remote_config_tag_palette);

        settings.remote_configs.clear();
        db.save_settings(&settings).unwrap();
        let cleared = db.load_settings(&RuntimeSettings::default());
        assert!(cleared.remote_configs.is_empty());
    }

    #[test]
    fn migration_renames_legacy_default_rule_without_overwriting_custom_names() {
        let db = GuardDatabase::open(":memory:").unwrap();
        for (index, legacy_name) in crate::rule_center::LEGACY_DEFAULT_RULE_NAMES
            .iter()
            .enumerate()
        {
            let mut rule = crate::rule_center::default_dynamic_rule();
            rule.name = (*legacy_name).into();
            rule.description = crate::rule_center::LEGACY_DEFAULT_RULE_DESCRIPTIONS[index].into();
            rule.source.label = (*legacy_name).into();
            let mut settings = db.load_settings(&RuntimeSettings::default());
            settings.dynamic_rules = vec![rule];
            settings.remote_configs = vec![crate::models::RemoteConfigItem {
                group: crate::rule_center::DEFAULT_RULE_GROUP.into(),
                label: (*legacy_name).into(),
                url: crate::rule_center::dynamic_rule_canonical_url(
                    crate::rule_center::DEFAULT_RULE_ID,
                ),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: Some(crate::rule_center::DEFAULT_RULE_ID.into()),
            }];
            db.save_settings(&settings).unwrap();
            {
                let conn = db.conn.lock().unwrap();
                conn.execute(
                    "DELETE FROM settings WHERE key = ?1",
                    [MIGRATE_DEFAULT_RULE_NAME_FLAG],
                )
                .unwrap();
                migrate_default_rule_display_name(&conn).unwrap();
            }
            let loaded = db.load_settings(&RuntimeSettings::default());
            assert_eq!(
                loaded.dynamic_rules[0].name,
                crate::rule_center::DEFAULT_RULE_NAME
            );
            assert_eq!(
                loaded.dynamic_rules[0].description,
                crate::rule_center::DEFAULT_RULE_DESCRIPTION
            );
            assert_eq!(
                loaded.dynamic_rules[0].source.label,
                crate::rule_center::DEFAULT_RULE_NAME
            );
            assert_eq!(
                loaded.remote_configs[0].label,
                crate::rule_center::DEFAULT_RULE_NAME
            );
        }

        // A user-customized name is preserved, only the legacy description is refreshed.
        let mut loaded = db.load_settings(&RuntimeSettings::default());
        let mut custom = loaded.dynamic_rules[0].clone();
        custom.name = "我的规则".into();
        custom.description = crate::rule_center::LEGACY_DEFAULT_RULE_DESCRIPTIONS[1].into();
        loaded.dynamic_rules = vec![custom];
        db.save_settings(&loaded).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = ?1",
                [MIGRATE_DEFAULT_RULE_NAME_FLAG],
            )
            .unwrap();
            migrate_default_rule_display_name(&conn).unwrap();
        }
        let reloaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(reloaded.dynamic_rules[0].name, "我的规则");
        assert_eq!(
            reloaded.dynamic_rules[0].description,
            crate::rule_center::DEFAULT_RULE_DESCRIPTION
        );
    }

    #[test]
    fn migration_renames_builtin_group_and_pins_builtin_default() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let custom = crate::models::RemoteConfigItem {
            group: "CM规则".into(),
            label: "默认".into(),
            url: "https://example.com/custom.ini".into(),
            tags: vec![],
            is_default: true,
            builtin_id: None,
            dynamic_rule_id: None,
        };
        let builtin = crate::models::RemoteConfigItem {
            group: "Subgate 规则".into(),
            label: "CM 动态增强规则".into(),
            url: crate::rule_center::dynamic_rule_canonical_url(
                crate::rule_center::DEFAULT_RULE_ID,
            ),
            tags: vec![],
            is_default: false,
            builtin_id: None,
            dynamic_rule_id: Some(crate::rule_center::DEFAULT_RULE_ID.to_string()),
        };
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = 'builtin:remote-config-group-default:v1'",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![custom, builtin]).unwrap()],
            )
            .unwrap();
            migrate_builtin_remote_config_group(&conn).unwrap();
        }
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.remote_configs[0].group, "CM规则");
        assert!(!loaded.remote_configs[0].is_default);
        assert_eq!(
            loaded.remote_configs[1].group,
            crate::rule_center::DEFAULT_RULE_GROUP
        );
        assert!(loaded.remote_configs[1].is_default);
    }

    #[test]
    fn migration_renames_legacy_source_group() {
        let db = GuardDatabase::open(":memory:").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = 'builtin:rule-source-group:v1'",
                [],
            )
            .unwrap();
            let mut rule = crate::rule_center::default_dynamic_rule();
            rule.source.group = "Subgate 规则".into();
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![rule]).unwrap()],
            )
            .unwrap();
            migrate_rule_source_group(&conn).unwrap();
        }
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(
            loaded.dynamic_rules[0].source.group,
            crate::rule_center::DEFAULT_RULE_GROUP
        );
    }

    #[test]
    fn migration_enables_drop_direct_only_groups_for_existing_rules() {
        let db = GuardDatabase::open(":memory:").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = 'migration.drop_direct_only_groups.v1'",
                [],
            )
            .unwrap();
            let mut rule = crate::rule_center::default_dynamic_rule();
            rule.profile.drop_direct_only_groups = false;
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![rule]).unwrap()],
            )
            .unwrap();
            migrate_drop_direct_only_groups(&conn).unwrap();
        }
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert!(loaded.dynamic_rules[0].profile.drop_direct_only_groups);
    }

    #[test]
    fn migration_keeps_user_disabled_drop_direct_only_groups() {
        let db = GuardDatabase::open(":memory:").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = 'migration.drop_direct_only_groups.v1'",
                [],
            )
            .unwrap();
            let mut rule = crate::rule_center::default_dynamic_rule();
            rule.profile.drop_direct_only_groups = false;
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![rule]).unwrap()],
            )
            .unwrap();
            migrate_drop_direct_only_groups(&conn).unwrap();
            // 用户在迁移后主动关闭，再次启动不应被重新打开。
            let mut disabled = crate::rule_center::default_dynamic_rule();
            disabled.profile.drop_direct_only_groups = false;
            conn.execute(
                "UPDATE settings SET value = ?1 WHERE key = 'dynamicRules'",
                rusqlite::params![serde_json::to_string(&vec![disabled]).unwrap()],
            )
            .unwrap();
            migrate_drop_direct_only_groups(&conn).unwrap();
        }
        let loaded = db.load_settings(&RuntimeSettings::default());
        assert!(!loaded.dynamic_rules[0].profile.drop_direct_only_groups);
    }

    #[test]
    fn migration_renames_builtin_group_label_to_builtin_rules() {
        let db = GuardDatabase::open(":memory:").unwrap();
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = 'builtin:rule-config-group-name:v2'",
                [],
            )
            .unwrap();
            let item = crate::models::RemoteConfigItem {
                group: "内置配置".into(),
                label: "预设规则".into(),
                url: crate::rule_center::dynamic_rule_canonical_url(
                    crate::rule_center::DEFAULT_RULE_ID,
                ),
                tags: vec![],
                is_default: true,
                builtin_id: None,
                dynamic_rule_id: Some(crate::rule_center::DEFAULT_RULE_ID.to_string()),
            };
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![item]).unwrap()],
            )
            .unwrap();
            let mut rule = crate::rule_center::default_dynamic_rule();
            rule.source.group = "内置配置".into();
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('dynamicRules', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![rule]).unwrap()],
            )
            .unwrap();
            migrate_builtin_group_label(&conn).unwrap();
        }
        let loaded = db.load_settings(&RuntimeSettings::default());
        let builtin = loaded
            .remote_configs
            .iter()
            .find(|item| item.dynamic_rule_id.as_deref() == Some(crate::rule_center::DEFAULT_RULE_ID))
            .expect("builtin rule config");
        assert_eq!(builtin.group, crate::rule_center::DEFAULT_RULE_GROUP);
        assert_eq!(
            loaded.dynamic_rules[0].source.group,
            crate::rule_center::DEFAULT_RULE_GROUP
        );
    }

    #[test]
    fn migration_seeds_default_rule_and_converts_builtin_remote_config() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let custom = crate::models::RemoteConfigItem {
            group: "自定义".into(),
            label: "旧配置".into(),
            url: "https://example.com/custom.ini".into(),
            tags: vec![],
            is_default: true,
            builtin_id: None,
            dynamic_rule_id: None,
        };
        let builtin_rule =
            crate::builtin_rules::rule_by_id(crate::builtin_rules::SUBGATE_ONLINE_FULL_CF_ID)
                .unwrap();
        let legacy = crate::builtin_rules::builtin_remote_config_item(builtin_rule);
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM settings WHERE key = 'defaultDynamicRuleMigrationV1'",
                [],
            )
            .unwrap();
            conn.execute("DELETE FROM settings WHERE key = 'dynamicRules'", [])
                .unwrap();
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('remoteConfigs', ?1, 0)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![serde_json::to_string(&vec![custom, legacy]).unwrap()],
            )
            .unwrap();
            migrate_default_dynamic_rule(&conn).unwrap();
        }
        let mut loaded = db.load_settings(&RuntimeSettings::default());
        assert_eq!(loaded.remote_configs.len(), 2);
        assert_eq!(loaded.remote_configs[0].label, "旧配置");
        assert!(loaded.remote_configs[0].is_default);
        assert_eq!(loaded.remote_configs[1].builtin_id, None);
        assert_eq!(
            loaded.remote_configs[1].dynamic_rule_id.as_deref(),
            Some(crate::rule_center::DEFAULT_RULE_ID)
        );
        assert_eq!(
            loaded.remote_configs[1].url,
            crate::rule_center::dynamic_rule_route_path(crate::rule_center::DEFAULT_RULE_ID)
        );
        assert!(loaded
            .dynamic_rules
            .iter()
            .any(|rule| rule.id == crate::rule_center::DEFAULT_RULE_ID && rule.status == "published"));

        // Deleting the default rule stays deleted after saving and reloading.
        loaded
            .dynamic_rules
            .retain(|rule| rule.id != crate::rule_center::DEFAULT_RULE_ID);
        loaded
            .remote_configs
            .retain(|item| item.dynamic_rule_id.as_deref() != Some(crate::rule_center::DEFAULT_RULE_ID));
        db.save_settings(&loaded).unwrap();
        let reloaded = db.load_settings(&RuntimeSettings::default());
        assert!(!reloaded
            .dynamic_rules
            .iter()
            .any(|rule| rule.id == crate::rule_center::DEFAULT_RULE_ID));
        assert!(!reloaded
            .remote_configs
            .iter()
            .any(|item| item.dynamic_rule_id.as_deref() == Some(crate::rule_center::DEFAULT_RULE_ID)));
    }

    #[test]
    fn public_short_link_reuse_matches_active_target_and_skips_inactive() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let day = 86_400_000_i64;
        let t0 = 1_800_000_000_000_i64;
        let target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub";

        let created = db
            .reuse_or_insert_public_short_link("fresh123", target, 90, t0 + 90 * day, t0)
            .unwrap()
            .unwrap();
        assert!(!created.1);
        assert_eq!(created.0.code, "fresh123");

        // Same target returns the oldest active link and keeps its expiry untouched.
        let reused = db
            .reuse_or_insert_public_short_link("other789", target, 90, t0 + 120 * day, t0 + 5 * day)
            .unwrap()
            .unwrap();
        assert!(reused.1);
        assert_eq!(reused.0.code, "fresh123");
        assert_eq!(reused.0.expires_at, t0 + 90 * day);

        // A different target with a colliding candidate code asks the caller to retry.
        let conflict = db
            .reuse_or_insert_public_short_link(
                "fresh123",
                "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fother",
                90,
                t0 + 90 * day,
                t0,
            )
            .unwrap();
        assert!(conflict.is_none());

        // Expired links are ignored and replaced with a new active record.
        let expired_target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fexpired";
        db.insert_short_link("oldcode1", expired_target, "", 30, t0 - 1, t0 - 30 * day)
            .unwrap();
        let after_expiry = db
            .reuse_or_insert_public_short_link("newcode1", expired_target, 45, t0 + 45 * day, t0)
            .unwrap()
            .unwrap();
        assert!(!after_expiry.1);
        assert_eq!(after_expiry.0.code, "newcode1");

        // Disabled links are ignored even while unexpired.
        let active = db.get_short_link_by_code("fresh123").unwrap().unwrap();
        db.update_short_link(active.id, "", false, 90, t0 + 90 * day, t0 + day)
            .unwrap();
        let after_disable = db
            .reuse_or_insert_public_short_link("afterdis", target, 90, t0 + 90 * day, t0 + 2 * day)
            .unwrap()
            .unwrap();
        assert!(!after_disable.1);
        assert_eq!(after_disable.0.code, "afterdis");
    }

    #[test]
    fn request_log_short_link_fields_roundtrip_and_search() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let now = now_ms();
        let mut entry = sample_log(now);
        entry.path = "/d/abc23456".into();
        entry.query_raw = String::new();
        entry.request_url = "http://127.0.0.1/d/abc23456".into();
        entry.short_code = Some("abc23456".into());
        entry.resolved_url = Some(
            "http://127.0.0.1/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub".into(),
        );
        let stored = db.insert_log(entry).unwrap();
        assert_eq!(stored.short_code.as_deref(), Some("abc23456"));
        assert!(stored
            .resolved_url
            .as_deref()
            .unwrap()
            .contains("/sub?target=clash"));
        let detail = db.get_log_by_id(stored.id).unwrap().unwrap();
        assert_eq!(detail.path, "/d/abc23456");
        assert_eq!(detail.short_code.as_deref(), Some("abc23456"));
        let found = db
            .query_logs(&LogQueryFilter {
                q: Some("abc23456".into()),
                page: 1,
                page_size: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.items[0].id, stored.id);
        // 地址已加密：片段检索失效，只能按完整地址的哈希精确匹配。
        let found_by_fragment = db
            .query_logs(&LogQueryFilter {
                q: Some("example.com".into()),
                page: 1,
                page_size: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found_by_fragment.total, 0);
        let found_by_exact_url = db
            .query_logs(&LogQueryFilter {
                url: Some(stored.request_url.clone()),
                page: 1,
                page_size: 20,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found_by_exact_url.total, 1);
        assert_eq!(found_by_exact_url.items[0].id, stored.id);
    }
}
