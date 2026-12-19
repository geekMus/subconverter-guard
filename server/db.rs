use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use chrono::{Local, TimeZone};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row, ToSql};

use crate::models::{
    BlacklistEntry, BlacklistInput, BlacklistPatch, BlacklistType, DashboardStats, NewRequestLog,
    PaginatedResponse, RequestAction, RequestLogRecord, RuntimeSettings, SubscriptionUserInfo,
    TimeBucket, TopItem,
};

#[derive(Debug, Default)]
pub struct LogQueryFilter {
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
    pub page: i64,
    pub page_size: i64,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn parse_string_vec(raw: String) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn parse_userinfo(raw: Option<String>) -> Option<SubscriptionUserInfo> {
    raw.and_then(|s| serde_json::from_str::<SubscriptionUserInfo>(&s).ok())
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

fn map_log_row(row: &Row<'_>) -> rusqlite::Result<RequestLogRecord> {
    let action_str: String = row.get("action")?;
    let matched_type_str: Option<String> = row.get("matched_rule_type")?;
    let sub_urls_json: String = row.get("sub_urls_json")?;
    let sub_domains_json: String = row.get("sub_domains_json")?;
    let sub_ids_json: String = row.get("sub_ids_json")?;
    let userinfo_json: Option<String> = row.get("userinfo_json")?;
    let status_code: i64 = row.get("status_code")?;
    let upstream_status: Option<i64> = row.get("upstream_status")?;
    let latency_ms: i64 = row.get("latency_ms")?;
    let response_bytes: i64 = row.get("response_bytes")?;

    Ok(RequestLogRecord {
        id: row.get("id")?,
        ts: row.get("ts")?,
        client_ip: row.get("client_ip")?,
        user_agent: row.get("user_agent")?,
        method: row.get("method")?,
        path: row.get("path")?,
        query_raw: row.get("query_raw")?,
        target: row.get("target")?,
        config_url: row.get("config_url")?,
        sub_urls: parse_string_vec(sub_urls_json),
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

fn format_hour_label(ts_ms: i64) -> String {
    Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .map(|dt| dt.format("%H:00").to_string())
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

pub struct GuardDatabase {
    conn: Mutex<Connection>,
}

impl GuardDatabase {
    pub fn open(db_path: &str) -> rusqlite::Result<Self> {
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
              userinfo_json TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_logs_ts ON request_logs (ts DESC);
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

            CREATE TABLE IF NOT EXISTS admin_sessions (
              token_hash TEXT PRIMARY KEY,
              created_at INTEGER NOT NULL,
              expires_at INTEGER NOT NULL,
              client_ip TEXT NOT NULL DEFAULT '',
              user_agent TEXT NOT NULL DEFAULT ''
            );
            ",
        )?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert_log(&self, entry: NewRequestLog) -> rusqlite::Result<RequestLogRecord> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let ua = truncate_chars(&entry.user_agent, 512);
        let query = truncate_chars(&entry.query_raw, 4096);
        let config_url = truncate_chars(&entry.config_url, 1024);
        let sub_urls_json = serde_json::to_string(&entry.sub_urls).unwrap_or_else(|_| "[]".into());
        let sub_domains_json =
            serde_json::to_string(&entry.sub_domains).unwrap_or_else(|_| "[]".into());
        let sub_ids_json = serde_json::to_string(&entry.sub_ids).unwrap_or_else(|_| "[]".into());
        let userinfo_json = entry
            .userinfo
            .as_ref()
            .and_then(|u| serde_json::to_string(u).ok());

        conn.execute(
            "INSERT INTO request_logs (
                ts, client_ip, user_agent, method, path, query_raw, target, config_url,
                sub_urls_json, sub_domains_json, sub_ids_json,
                status_code, upstream_status, latency_ms, response_bytes, action,
                matched_rule_id, matched_rule_type, matched_rule_value, error_message, userinfo_json
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11,
                ?12, ?13, ?14, ?15, ?16,
                ?17, ?18, ?19, ?20, ?21
            )",
            params![
                entry.ts,
                entry.client_ip,
                ua,
                entry.method,
                entry.path,
                query,
                entry.target,
                config_url,
                sub_urls_json,
                sub_domains_json,
                sub_ids_json,
                entry.status_code as i64,
                entry.upstream_status.map(|s| s as i64),
                entry.latency_ms as i64,
                entry.response_bytes as i64,
                entry.action.as_str(),
                entry.matched_rule_id,
                entry.matched_rule_type.map(|t| t.as_str()),
                entry.matched_rule_value,
                entry.error_message,
                userinfo_json,
            ],
        )?;
        let id = conn.last_insert_rowid();

        Ok(RequestLogRecord {
            id,
            ts: entry.ts,
            client_ip: entry.client_ip,
            user_agent: ua,
            method: entry.method,
            path: entry.path,
            query_raw: query,
            target: entry.target,
            config_url,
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
        })
    }

    pub fn get_log_by_id(&self, id: i64) -> rusqlite::Result<Option<RequestLogRecord>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("SELECT * FROM request_logs WHERE id = ?1", [id], map_log_row)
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
            clauses.push("client_ip LIKE ?".into());
            values.push(Box::new(format!("%{ip}%")));
        }
        if let Some(sub_id) = filter.sub_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("sub_ids_json LIKE ?".into());
            values.push(Box::new(format!("%{sub_id}%")));
        }
        if let Some(u) = filter.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("(sub_urls_json LIKE ? OR config_url LIKE ?)".into());
            let pat = format!("%{u}%");
            values.push(Box::new(pat.clone()));
            values.push(Box::new(pat));
        }
        if let Some(d) = filter.domain.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("sub_domains_json LIKE ?".into());
            values.push(Box::new(format!("%{}%", d.to_lowercase())));
        }
        if let Some(t) = filter.target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("target = ?".into());
            values.push(Box::new(t.to_lowercase()));
        }
        if let Some(a) = filter.action.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("action = ?".into());
            values.push(Box::new(a.to_lowercase()));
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
            clauses.push("(client_ip LIKE ? OR sub_ids_json LIKE ? OR sub_urls_json LIKE ? OR sub_domains_json LIKE ? OR user_agent LIKE ? OR config_url LIKE ?)".into());
            let pat = format!("%{q}%");
            for _ in 0..6 {
                values.push(Box::new(pat.clone()));
            }
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };

        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM request_logs {where_sql}"),
            params_from_iter(values.iter().map(|v| v.as_ref())),
            |r| r.get(0),
        )?;

        let page = filter.page.max(1);
        let page_size = filter.page_size.clamp(1, 200);
        let offset = (page - 1) * page_size;

        let mut list_values: Vec<Box<dyn ToSql>> = values;
        list_values.push(Box::new(page_size));
        list_values.push(Box::new(offset));

        let mut stmt = conn.prepare(&format!(
            "SELECT * FROM request_logs {where_sql} ORDER BY ts DESC, id DESC LIMIT ? OFFSET ?"
        ))?;
        let items = stmt
            .query_map(
                params_from_iter(list_values.iter().map(|v| v.as_ref())),
                map_log_row,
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
        let cutoff = now_ms() - days.max(0) * 86_400_000;
        conn.execute("DELETE FROM request_logs WHERE ts < ?1", [cutoff])
    }

    pub fn clear_all_logs(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute("DELETE FROM request_logs", [])
    }

    pub fn get_stats(&self, window_hours: i64) -> rusqlite::Result<DashboardStats> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let safe_hours = window_hours.clamp(1, 168);
        let now = now_ms();
        let window_start = now - safe_hours * 3_600_000;
        let today_start = start_of_today_ms();

        let (total, blocked, ratelimited, errors, unique_ips, avg_latency): (
            i64,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            i64,
            Option<f64>,
        ) = conn.query_row(
            "SELECT
                COUNT(*),
                SUM(CASE WHEN action = 'block' THEN 1 ELSE 0 END),
                SUM(CASE WHEN action = 'ratelimit' THEN 1 ELSE 0 END),
                SUM(CASE WHEN action = 'error' THEN 1 ELSE 0 END),
                COUNT(DISTINCT client_ip),
                AVG(CASE WHEN action = 'allow' THEN latency_ms ELSE NULL END)
             FROM request_logs WHERE ts >= ?1",
            [window_start],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )?;

        let today_requests: i64 = conn.query_row(
            "SELECT COUNT(*) FROM request_logs WHERE ts >= ?1",
            [today_start],
            |r| r.get(0),
        )?;

        let active_rules: i64 = conn.query_row(
            "SELECT COUNT(*) FROM blacklist WHERE enabled = 1 AND (expires_at IS NULL OR expires_at > ?1)",
            [now],
            |r| r.get(0),
        )?;

        let hour_ms = 3_600_000_i64;
        let current_hour = (now / hour_ms) * hour_ms;
        let first_bucket = current_hour - (safe_hours - 1) * hour_ms;

        let mut timeline = Vec::with_capacity(safe_hours as usize);
        let mut idx_map = HashMap::with_capacity(safe_hours as usize);
        for i in 0..safe_hours {
            let bucket_ts = first_bucket + i * hour_ms;
            idx_map.insert(bucket_ts, i as usize);
            timeline.push(TimeBucket {
                bucket_ts,
                label: format_hour_label(bucket_ts),
                total: 0,
                blocked: 0,
                errors: 0,
            });
        }

        let mut bucket_stmt = conn.prepare(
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
            if let Some(&idx) = idx_map.get(&bts) {
                timeline[idx].total = btotal;
                timeline[idx].blocked = bblocked.unwrap_or(0);
                timeline[idx].errors = berrors.unwrap_or(0);
            }
        }

        let mut ip_stmt = conn.prepare(
            "SELECT client_ip, COUNT(*) as cnt FROM request_logs WHERE ts >= ?1 GROUP BY client_ip ORDER BY cnt DESC LIMIT 8",
        )?;
        let top_ips = ip_stmt
            .query_map([window_start], |r| {
                Ok(TopItem {
                    value: r.get(0)?,
                    count: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut target_stmt = conn.prepare(
            "SELECT target, COUNT(*) as cnt FROM request_logs WHERE ts >= ?1 AND target != '' GROUP BY target ORDER BY cnt DESC LIMIT 8",
        )?;
        let top_targets = target_stmt
            .query_map([window_start], |r| {
                Ok(TopItem {
                    value: r.get(0)?,
                    count: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut json_stmt = conn.prepare(
            "SELECT sub_domains_json, sub_ids_json FROM request_logs WHERE ts >= ?1 ORDER BY ts DESC LIMIT 5000",
        )?;
        let mut domain_counts: HashMap<String, i64> = HashMap::new();
        let mut sub_id_counts: HashMap<String, i64> = HashMap::new();
        let json_rows = json_stmt.query_map([window_start], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in json_rows {
            let (domains_raw, ids_raw) = row?;
            for d in parse_string_vec(domains_raw) {
                *domain_counts.entry(d).or_insert(0) += 1;
            }
            for id in parse_string_vec(ids_raw) {
                *sub_id_counts.entry(id).or_insert(0) += 1;
            }
        }

        let to_top = |map: HashMap<String, i64>| -> Vec<TopItem> {
            let mut list: Vec<TopItem> = map
                .into_iter()
                .map(|(value, count)| TopItem { value, count })
                .collect();
            list.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
            list.truncate(8);
            list
        };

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
            timeline,
            top_domains: to_top(domain_counts),
            top_sub_ids: to_top(sub_id_counts),
            top_ips,
            top_targets,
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
        let now = now_ms();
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
        let _ = conn.execute(
            "UPDATE blacklist SET hit_count = hit_count + 1, last_hit_at = ?1 WHERE id = ?2",
            params![now_ms(), id],
        );
    }

    pub fn cleanup_expired_blacklist(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM blacklist WHERE expires_at IS NOT NULL AND expires_at <= ?1",
            [now_ms()],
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
            sub_id_params: parse_field(&map, "subIdParams", defaults.sub_id_params.clone()),
            sub_id_regex: parse_field(&map, "subIdRegex", defaults.sub_id_regex.clone()),
        }
    }

    pub fn save_settings(&self, settings: &RuntimeSettings) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_ms();
        let tx = conn.transaction()?;
        let pairs: Vec<(&str, String)> = vec![
            ("rateLimitEnabled", serde_json::to_string(&settings.rate_limit_enabled).unwrap()),
            ("rateLimitMax", serde_json::to_string(&settings.rate_limit_max).unwrap()),
            ("rateLimitWindowSec", serde_json::to_string(&settings.rate_limit_window_sec).unwrap()),
            ("autoBanEnabled", serde_json::to_string(&settings.auto_ban_enabled).unwrap()),
            ("autoBanThreshold", serde_json::to_string(&settings.auto_ban_threshold).unwrap()),
            ("autoBanDurationMin", serde_json::to_string(&settings.auto_ban_duration_min).unwrap()),
            ("logRetentionDays", serde_json::to_string(&settings.log_retention_days).unwrap()),
            ("subIdParams", serde_json::to_string(&settings.sub_id_params).unwrap()),
            ("subIdRegex", serde_json::to_string(&settings.sub_id_regex).unwrap()),
        ];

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

    pub fn create_session(
        &self,
        token_hash: &str,
        expires_at: i64,
        client_ip: &str,
        user_agent: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO admin_sessions (token_hash, created_at, expires_at, client_ip, user_agent)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                token_hash,
                now_ms(),
                expires_at,
                client_ip,
                truncate_chars(user_agent, 256)
            ],
        )?;
        Ok(())
    }

    pub fn get_session(&self, token_hash: &str) -> rusqlite::Result<Option<i64>> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT expires_at FROM admin_sessions WHERE token_hash = ?1 AND expires_at > ?2",
            params![token_hash, now_ms()],
            |r| r.get(0),
        )
        .optional()
    }

    pub fn delete_session(&self, token_hash: &str) {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let _ = conn.execute(
            "DELETE FROM admin_sessions WHERE token_hash = ?1",
            [token_hash],
        );
    }

    pub fn cleanup_expired_sessions(&self) -> rusqlite::Result<usize> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM admin_sessions WHERE expires_at <= ?1",
            [now_ms()],
        )
    }
}
