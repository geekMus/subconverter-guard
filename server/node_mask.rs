use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::HeaderMap;
use bytes::Bytes;
use percent_encoding::percent_decode_str;
use rand::Rng;
use serde::Serialize;
use serde_json::{Value as JsonValue, json};
use serde_yaml::{Mapping as YamlMapping, Value as YamlValue};
use url::Url;

use crate::app::AppState;
use crate::cache::CachedResponse;
use crate::db::now_ms;
use crate::models::RuntimeSettings;
use crate::net_guard::OutboundClient;
use crate::parser::decode_base64_loose;
use crate::proxy::upstream_user_agent;

pub const MASK_CALLBACK_PREFIX: &str = "/__sg/f/";
pub const MASK_SUPPORTED_PATH: &str = "/sub";
const MASK_UNSUPPORTED_PATHS: &[&str] = &["/sub2clashr", "/surge2clash", "/convert"];

/// 所有文本型脱敏占位符统一使用的前缀，便于在还原失败或后端日志中快速检索定位。
const MASK_PLACEHOLDER_PREFIX: &str = "sgmask";
/// `sgmask` 的十六进制表示（按 UUID 8-4 分组），让假 UUID 保持合法形态同时具有统一可检索前缀。
const UUID_MARKER_PREFIX: &str = "73676d61-736b";
const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOTAL_FAKE_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 3000;
const FETCH_TIMEOUT: Duration = Duration::from_secs(12);
const STORE_TTL_MS: i64 = 120_000;
const MAX_STORE_ENTRIES: usize = 256;
const MAX_STORE_BYTES: usize = 32 * 1024 * 1024;
const MAX_TASKS: usize = 200;
const MAX_TASK_EVENTS: usize = 24;
const MAX_TASK_DETAILS: usize = 120;
const MAX_RECENT_TASKS: usize = 100;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskTaskEvent {
    pub at: i64,
    pub stage: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskTaskDetail {
    pub placeholder: String,
    pub kind: String,
    pub hint: String,
    pub length: u32,
    pub occurrences: u32,
    pub restored: u32,
}

#[derive(Debug, Clone, Default)]
struct RestoreReport {
    used: HashMap<String, u32>,
    callbacks: u32,
    replaced_total: u32,
    verified: bool,
}

#[derive(Debug, Default)]
struct RestoreStats {
    used: HashMap<String, u32>,
    callbacks: u32,
    replaced_total: u32,
    verified: bool,
}

impl RestoreStats {
    fn record(&mut self, placeholder: &str) {
        *self.used.entry(placeholder.to_string()).or_insert(0) += 1;
        self.replaced_total = self.replaced_total.saturating_add(1);
    }

    fn record_callbacks(&mut self, count: u32) {
        self.callbacks = self.callbacks.saturating_add(count);
        self.replaced_total = self.replaced_total.saturating_add(count);
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskDetailSummary {
    pub unique_values: u32,
    pub stored_values: u32,
    pub truncated: bool,
    pub hosts: u32,
    pub ports: u32,
    pub paths: u32,
    pub uuids: u32,
    pub credentials: u32,
    pub callbacks: u32,
    pub replaced_total: u32,
    pub used_values: u32,
    pub verified: bool,
}

#[derive(Debug, Clone)]
struct MaskTask {
    id: u64,
    started_at: i64,
    updated_at: i64,
    finished_at: Option<i64>,
    status: String,
    stage: String,
    stage_label: String,
    progress: u8,
    target: String,
    short_code: Option<String>,
    source_count: Option<u32>,
    backend_name: Option<String>,
    error: Option<String>,
    events: Vec<MaskTaskEvent>,
    detail_summary: MaskDetailSummary,
    details: Vec<MaskTaskDetail>,
}

impl MaskTask {
    fn view(&self, include_details: bool) -> serde_json::Value {
        let mut value = json!({
            "id": self.id,
            "startedAt": self.started_at,
            "updatedAt": self.updated_at,
            "finishedAt": self.finished_at,
            "status": self.status,
            "stage": self.stage,
            "stageLabel": self.stage_label,
            "progress": self.progress,
            "target": self.target,
            "shortCode": self.short_code,
            "sourceCount": self.source_count,
            "backendName": self.backend_name,
            "durationMs": self.finished_at.map(|end| (end - self.started_at).max(0)),
            "error": self.error,
            "events": self.events,
            "detailSummary": self.detail_summary,
        });
        if include_details {
            value["details"] = json!(self.details);
        }
        value
    }
}

struct TrackerInner {
    tasks: VecDeque<MaskTask>,
    next_id: u64,
    total: u64,
    succeeded: u64,
    failed: u64,
}

struct MaskTracker {
    inner: Mutex<TrackerInner>,
}

impl MaskTracker {
    fn new() -> Self {
        Self {
            inner: Mutex::new(TrackerInner {
                tasks: VecDeque::new(),
                next_id: (now_ms().max(0) as u64) * 1000,
                total: 0,
                succeeded: 0,
                failed: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TrackerInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn begin(&self, target: &str, short_code: Option<&str>) -> u64 {
        let now = now_ms();
        let mut inner = self.lock();
        inner.next_id = inner.next_id.saturating_add(1);
        let id = inner.next_id;
        if inner.tasks.len() >= MAX_TASKS {
            if let Some(pos) = inner.tasks.iter().position(|task| task.status != "running") {
                inner.tasks.remove(pos);
            } else {
                inner.tasks.pop_front();
            }
        }
        inner.total = inner.total.saturating_add(1);
        let target_label = if target.trim().is_empty() { "-" } else { target.trim() };
        let mut task = MaskTask {
            id,
            started_at: now,
            updated_at: now,
            finished_at: None,
            status: "running".into(),
            stage: "prepare".into(),
            stage_label: "准备脱敏".into(),
            progress: 5,
            target: target_label.chars().take(64).collect(),
            short_code: short_code.map(|s| s.to_string()),
            source_count: None,
            backend_name: None,
            error: None,
            events: Vec::new(),
            detail_summary: MaskDetailSummary::default(),
            details: Vec::new(),
        };
        task.events.push(MaskTaskEvent {
            at: now,
            stage: "prepare".into(),
            label: "准备脱敏".into(),
            detail: Some("开始处理请求".into()),
        });
        inner.tasks.push_back(task);
        id
    }

    fn stage(&self, id: u64, stage: &str, label: &str, progress: u8, detail: Option<String>) {
        let now = now_ms();
        let mut inner = self.lock();
        let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) else {
            return;
        };
        if task.status != "running" {
            return;
        }
        task.stage = stage.into();
        task.stage_label = label.into();
        task.progress = progress;
        task.updated_at = now;
        task.events.push(MaskTaskEvent {
            at: now,
            stage: stage.into(),
            label: label.into(),
            detail: detail.filter(|text| !text.trim().is_empty()),
        });
        if task.events.len() > MAX_TASK_EVENTS {
            let overflow = task.events.len() - MAX_TASK_EVENTS;
            task.events.drain(0..overflow);
        }
    }

    fn set_source_count(&self, id: u64, count: usize) {
        let mut inner = self.lock();
        if let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) {
            task.source_count = Some(count.min(u32::MAX as usize) as u32);
        }
    }

    fn set_backend(&self, id: u64, backend_name: &str) {
        let mut inner = self.lock();
        if let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) {
            task.backend_name = Some(backend_name.chars().take(80).collect());
        }
    }

    fn set_details(&self, id: u64, details: Vec<MaskTaskDetail>, summary: MaskDetailSummary) {
        let mut inner = self.lock();
        if let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) {
            task.details = details;
            task.detail_summary = summary;
            task.updated_at = now_ms();
        }
    }

    fn apply_restore_report(&self, id: u64, report: &RestoreReport) {
        let mut inner = self.lock();
        let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) else {
            return;
        };
        let mut used_values = 0u32;
        for detail in task.details.iter_mut() {
            let count = report.used.get(&detail.placeholder).copied().unwrap_or(0);
            detail.restored = count;
            if count > 0 {
                used_values = used_values.saturating_add(1);
            }
        }
        task.detail_summary.used_values = used_values;
        task.detail_summary.replaced_total = report.replaced_total;
        task.detail_summary.callbacks = report.callbacks;
        task.detail_summary.verified = report.verified;
        task.updated_at = now_ms();
    }

    fn task_json(&self, id: u64) -> Option<serde_json::Value> {
        let inner = self.lock();
        inner
            .tasks
            .iter()
            .find(|task| task.id == id)
            .map(|task| task.view(true))
    }

    fn finish_success(&self, id: u64) -> bool {
        let now = now_ms();
        let mut inner = self.lock();
        let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        if task.status != "running" {
            return false;
        }
        task.status = "success".into();
        task.stage = "done".into();
        task.stage_label = "完成".into();
        task.progress = 100;
        task.updated_at = now;
        task.finished_at = Some(now);
        let done_detail = if task.detail_summary.replaced_total > 0 {
            format!(
                "已脱敏并还原节点，替换 {} 处",
                task.detail_summary.replaced_total
            )
        } else {
            "已脱敏并还原节点".to_string()
        };
        task.events.push(MaskTaskEvent {
            at: now,
            stage: "done".into(),
            label: "完成".into(),
            detail: Some(done_detail),
        });
        if task.events.len() > MAX_TASK_EVENTS {
            let overflow = task.events.len() - MAX_TASK_EVENTS;
            task.events.drain(0..overflow);
        }
        inner.succeeded = inner.succeeded.saturating_add(1);
        true
    }

    fn finish_failure(&self, id: u64, error: &str) -> bool {
        let now = now_ms();
        let mut inner = self.lock();
        let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        if task.status != "running" {
            return false;
        }
        task.status = "failed".into();
        task.stage = "failed".into();
        task.stage_label = "失败".into();
        task.progress = 100;
        task.updated_at = now;
        task.finished_at = Some(now);
        let message: String = error.trim().chars().take(240).collect();
        task.error = Some(message.clone());
        task.events.push(MaskTaskEvent {
            at: now,
            stage: "failed".into(),
            label: "失败".into(),
            detail: Some(message),
        });
        if task.events.len() > MAX_TASK_EVENTS {
            let overflow = task.events.len() - MAX_TASK_EVENTS;
            task.events.drain(0..overflow);
        }
        inner.failed = inner.failed.saturating_add(1);
        true
    }

    fn status_json(&self) -> serde_json::Value {
        let inner = self.lock();
        let active: Vec<serde_json::Value> = inner
            .tasks
            .iter()
            .rev()
            .filter(|task| task.status == "running")
            .map(|task| task.view(true))
            .collect();
        let recent: Vec<serde_json::Value> = inner
            .tasks
            .iter()
            .rev()
            .take(MAX_RECENT_TASKS)
            .map(|task| task.view(false))
            .collect();
        json!({
            "active": active,
            "recent": recent,
            "stats": {
                "totalTasks": inner.total,
                "succeeded": inner.succeeded,
                "failed": inner.failed,
                "activeTasks": active.len(),
            }
        })
    }

}

struct MaskEntry {
    body: Bytes,
    content_type: String,
    created_at: i64,
    expires_at: i64,
    hits: u32,
}

struct StoreInner {
    entries: HashMap<String, MaskEntry>,
    total_bytes: usize,
    created: u64,
    hits: u64,
    removed: u64,
    expired: u64,
}

struct MaskStore {
    inner: Mutex<StoreInner>,
}

impl MaskStore {
    fn new() -> Self {
        Self {
            inner: Mutex::new(StoreInner {
                entries: HashMap::new(),
                total_bytes: 0,
                created: 0,
                hits: 0,
                removed: 0,
                expired: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StoreInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sweep(inner: &mut StoreInner, now: i64) {
        let mut freed = 0usize;
        let mut expired = 0u64;
        inner.entries.retain(|_, entry| {
            if entry.expires_at <= now {
                freed = freed.saturating_add(entry.body.len());
                expired = expired.saturating_add(1);
                false
            } else {
                true
            }
        });
        if expired > 0 {
            inner.total_bytes = inner.total_bytes.saturating_sub(freed);
            inner.expired = inner.expired.saturating_add(expired);
        }
    }

    fn create(&self, body: Vec<u8>, content_type: &str) -> Result<(String, Bytes), String> {
        if body.is_empty() {
            return Err("假订阅内容为空".into());
        }
        if body.len() > MAX_SOURCE_BYTES * 2 {
            return Err("假订阅内容过大".into());
        }
        let now = now_ms();
        let mut inner = self.lock();
        Self::sweep(&mut inner, now);
        while inner.entries.len() >= MAX_STORE_ENTRIES
            || inner.total_bytes.saturating_add(body.len()) > MAX_STORE_BYTES
        {
            let Some(oldest_key) = inner
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.created_at)
                .map(|(key, _)| key.clone())
            else {
                return Err("假订阅暂存空间不足".into());
            };
            if let Some(entry) = inner.entries.remove(&oldest_key) {
                inner.total_bytes = inner.total_bytes.saturating_sub(entry.body.len());
                inner.removed = inner.removed.saturating_add(1);
            }
        }
        let mut rng = rand::rng();
        let mut token = String::new();
        for _ in 0..8 {
            let mut bytes = [0u8; 24];
            rng.fill_bytes(&mut bytes);
            token = hex::encode(bytes);
            if !inner.entries.contains_key(&token) {
                break;
            }
            token.clear();
        }
        if token.is_empty() {
            return Err("无法生成回调凭证".into());
        }
        let body = Bytes::from(body);
        inner.total_bytes = inner.total_bytes.saturating_add(body.len());
        inner.created = inner.created.saturating_add(1);
        inner.entries.insert(
            token.clone(),
            MaskEntry {
                body: body.clone(),
                content_type: content_type.to_string(),
                created_at: now,
                expires_at: now.saturating_add(STORE_TTL_MS),
                hits: 0,
            },
        );
        Ok((token, body))
    }

    fn get(&self, token: &str) -> Option<(Bytes, String)> {
        let now = now_ms();
        let mut inner = self.lock();
        let expired = inner
            .entries
            .get(token)
            .is_some_and(|entry| entry.expires_at <= now);
        if expired {
            if let Some(entry) = inner.entries.remove(token) {
                inner.total_bytes = inner.total_bytes.saturating_sub(entry.body.len());
                inner.expired = inner.expired.saturating_add(1);
            }
            return None;
        }
        inner.hits = inner.hits.saturating_add(1);
        let entry = inner.entries.get_mut(token)?;
        entry.hits = entry.hits.saturating_add(1);
        Some((entry.body.clone(), entry.content_type.clone()))
    }

    fn remove_tokens(&self, tokens: &[String]) {
        if tokens.is_empty() {
            return;
        }
        let mut inner = self.lock();
        for token in tokens {
            if let Some(entry) = inner.entries.remove(token) {
                inner.total_bytes = inner.total_bytes.saturating_sub(entry.body.len());
                inner.removed = inner.removed.saturating_add(1);
            }
        }
    }

    fn cleanup(&self) {
        let now = now_ms();
        let mut inner = self.lock();
        Self::sweep(&mut inner, now);
    }

    fn stats_json(&self) -> serde_json::Value {
        let inner = self.lock();
        json!({
            "tokensActive": inner.entries.len(),
            "bytesActive": inner.total_bytes,
            "tokensCreated": inner.created,
            "callbackHits": inner.hits,
            "tokensRemoved": inner.removed,
            "tokensExpired": inner.expired,
        })
    }
}

pub struct NodeMaskService {
    store: MaskStore,
    tracker: MaskTracker,
}

impl Default for NodeMaskService {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeMaskService {
    pub fn new() -> Self {
        Self {
            store: MaskStore::new(),
            tracker: MaskTracker::new(),
        }
    }

    pub fn cleanup(&self) {
        self.store.cleanup();
    }

    pub fn get_callback(&self, token: &str) -> Option<(Bytes, String)> {
        self.store.get(token)
    }

    pub fn put_ephemeral_callback(
        &self,
        body: Vec<u8>,
        content_type: &str,
    ) -> Result<String, String> {
        self.store.create(body, content_type).map(|(token, _)| token)
    }

    pub fn remove_ephemeral_callback(&self, token: &str) {
        self.store.remove_tokens(&[token.to_string()]);
    }

    pub fn task_json(&self, id: u64) -> Option<serde_json::Value> {
        self.tracker.task_json(id)
    }

    pub fn status_json(&self, settings: &RuntimeSettings) -> serde_json::Value {
        let mut value = self.tracker.status_json();
        let store_stats = self.store.stats_json();
        if let (Some(stats), Some(store)) = (value.get_mut("stats"), store_stats.as_object()) {
            for (key, val) in store {
                stats[key] = val.clone();
            }
        }
        value["enabled"] = json!(settings.node_mask_enabled);
        value["publicBaseUrl"] = json!(settings.node_mask_public_base_url);
        value["callbackPathPrefix"] = json!(MASK_CALLBACK_PREFIX);
        value["requiresReachableDomain"] = json!(true);
        value
    }
}

pub fn is_unsupported_path_in_mask_mode(path: &str) -> bool {
    MASK_UNSUPPORTED_PATHS.contains(&path)
}

pub fn validate_mask_request_query(query_raw: &str) -> Result<(), String> {
    let mut has_url = false;
    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        let trimmed = value.trim();
        if key.eq_ignore_ascii_case("url") {
            if !trimmed.is_empty() {
                has_url = true;
            }
        } else if key.eq_ignore_ascii_case("upload") {
            if trimmed.eq_ignore_ascii_case("true") || trimmed == "1" || trimmed.eq_ignore_ascii_case("yes")
            {
                return Err("节点脱敏模式暂不支持 upload 参数".into());
            }
        } else if (key.eq_ignore_ascii_case("filter_script")
            || key.eq_ignore_ascii_case("sort_script"))
            && !trimmed.is_empty()
        {
            return Err("节点脱敏模式暂不支持 filter_script / sort_script 参数".into());
        }
    }
    if !has_url {
        return Err("节点脱敏模式要求显式提供 url 订阅链接".into());
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct MaskMap {
    nonce: String,
    strings: HashMap<String, String>,
    uuids: HashMap<String, String>,
    ports: HashMap<u16, u16>,
    port_scrubs: HashMap<u16, String>,
    host_ports: Vec<(String, u16)>,
    host_port_map: HashMap<String, Vec<u16>>,
    host_prefix: String,
    scrub: Vec<(String, String)>,
    details: Vec<MaskTaskDetail>,
    candidate_placeholders: HashMap<String, String>,
    generic_by_real: HashMap<String, String>,
    host_by_real: HashMap<String, String>,
    path_by_real: HashMap<String, String>,
    uuid_by_real: HashMap<String, String>,
    port_by_real: HashMap<u16, u16>,
}

#[derive(Debug, Clone)]
pub struct MaskedRequestError {
    pub status: u16,
    pub message: String,
}

impl MaskedRequestError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self { status: 400, message: message.into() }
    }
    fn config(message: impl Into<String>) -> Self {
        Self { status: 503, message: message.into() }
    }
    fn upstream(message: impl Into<String>) -> Self {
        Self { status: 502, message: message.into() }
    }
}

struct Sanitizer {
    map: MaskMap,
    next_id: u32,
    used_ports: HashSet<u16>,
    node_count: usize,
}

impl Sanitizer {
    fn new() -> Self {
        let mut rng = rand::rng();
        let mut bytes = [0u8; 4];
        rng.fill_bytes(&mut bytes);
        Self {
            map: MaskMap {
                nonce: hex::encode(bytes),
                strings: HashMap::new(),
                uuids: HashMap::new(),
                ports: HashMap::new(),
                port_scrubs: HashMap::new(),
                host_ports: Vec::new(),
                host_port_map: HashMap::new(),
                host_prefix: String::new(),
                scrub: Vec::new(),
                details: Vec::new(),
                candidate_placeholders: HashMap::new(),
                generic_by_real: HashMap::new(),
                host_by_real: HashMap::new(),
                path_by_real: HashMap::new(),
                uuid_by_real: HashMap::new(),
                port_by_real: HashMap::new(),
            },
            next_id: 1,
            used_ports: HashSet::new(),
            node_count: 0,
        }
    }

    fn next_token(&mut self, kind: char) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        format!("{MASK_PLACEHOLDER_PREFIX}-{}-{}{}", self.map.nonce, kind, id)
    }

    fn remember_scrub(&mut self, real: &str, fake: &str) {
        if !real.is_empty() && real != "-" && !real.eq_ignore_ascii_case(fake) {
            self.map.scrub.push((real.to_string(), fake.to_string()));
        }
    }

    fn push_detail(&mut self, placeholder: String, kind: &str, real: &str) {
        if self.map.details.len() >= MAX_TASK_DETAILS {
            return;
        }
        self.map.details.push(MaskTaskDetail {
            placeholder,
            kind: kind.to_string(),
            hint: first_char_hint(real),
            length: real.chars().count().min(u32::MAX as usize) as u32,
            occurrences: 0,
            restored: 0,
        });
    }

    fn fake_generic(&mut self, real: &str) -> String {
        if real.is_empty() || real == "-" {
            return real.to_string();
        }
        if let Some(existing) = self.map.generic_by_real.get(real) {
            return existing.clone();
        }
        let fake = self.next_token('s');
        self.map.strings.insert(fake.clone(), real.to_string());
        self.map.generic_by_real.insert(real.to_string(), fake.clone());
        self.push_detail(fake.clone(), "credential", real);
        self.remember_scrub(real, &fake);
        fake
    }

    fn fake_host(&mut self, real: &str) -> String {
        let trimmed = real.trim();
        if trimmed.is_empty() {
            return real.to_string();
        }
        if let Some(existing) = self.map.host_by_real.get(trimmed) {
            return existing.clone();
        }
        let token = self.next_token('h');
        let fake = format!("{token}.invalid");
        self.map.strings.insert(fake.clone(), trimmed.to_string());
        self.map.host_by_real.insert(trimmed.to_string(), fake.clone());
        self.push_detail(fake.clone(), "host", trimmed);
        self.remember_scrub(trimmed, &fake);
        fake
    }

    fn fake_path(&mut self, real: &str) -> String {
        if real.is_empty() {
            return String::new();
        }
        if let Some(existing) = self.map.path_by_real.get(real) {
            return existing.clone();
        }
        let token = self.next_token('p');
        let fake = if let Some(rest) = real.strip_prefix('/') {
            self.map.strings.insert(token.clone(), rest.to_string());
            self.map
                .candidate_placeholders
                .insert(token.clone(), format!("/{token}"));
            format!("/{token}")
        } else {
            self.map.strings.insert(token.clone(), real.to_string());
            token.clone()
        };
        self.map.path_by_real.insert(real.to_string(), fake.clone());
        self.push_detail(fake.clone(), "path", real);
        self.remember_scrub(real, &fake);
        if let Some(rest) = real.strip_prefix('/')
            && !rest.is_empty()
        {
            self.remember_scrub(rest, &token);
        }
        fake
    }

    fn fake_uuid(&mut self, real: &str) -> String {
        let trimmed = real.trim();
        if trimmed.is_empty() {
            return real.to_string();
        }
        if let Some(existing) = self.map.uuid_by_real.get(trimmed) {
            return existing.clone();
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let fake = format!(
            "{UUID_MARKER_PREFIX}-4{:03x}-8{:03x}-{}{:04x}",
            id & 0x0fff,
            (id >> 12) & 0x0fff,
            self.map.nonce,
            id & 0xffff,
        );
        self.map.uuids.insert(fake.clone(), trimmed.to_string());
        self.map.uuid_by_real.insert(trimmed.to_string(), fake.clone());
        self.push_detail(fake.clone(), "uuid", trimmed);
        self.remember_scrub(trimmed, &fake);
        fake
    }

    fn fake_port(&mut self, real: u16) -> u16 {
        if let Some(existing) = self.map.port_by_real.get(&real) {
            return *existing;
        }
        let seed = self
            .map
            .nonce
            .bytes()
            .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
        for _ in 0..50000 {
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1);
            let candidate = 28000u16.saturating_add(
                ((seed.wrapping_add(id.wrapping_mul(7919))) % 30000) as u16,
            );
            if self.used_ports.insert(candidate) {
                self.map.ports.insert(candidate, real);
                self.map.port_by_real.insert(real, candidate);
                if !self.map.port_scrubs.contains_key(&real) {
                    let token = self.next_token('o');
                    self.map.strings.insert(token.clone(), real.to_string());
                    self.map
                        .candidate_placeholders
                        .insert(token.clone(), candidate.to_string());
                    self.map.port_scrubs.insert(real, token);
                }
                self.push_detail(candidate.to_string(), "port", &real.to_string());
                return candidate;
            }
        }
        self.map.ports.insert(real, real);
        self.map.port_by_real.insert(real, real);
        real
    }

    fn record_node(&mut self, host_token: Option<&str>, port_token: Option<u16>) -> Result<(), String> {
        self.node_count += 1;
        if self.node_count > MAX_NODES {
            return Err("节点数量超过脱敏上限".into());
        }
        if let (Some(host), Some(port)) = (host_token, port_token)
            && !host.is_empty()
        {
            self.map.host_ports.push((host.to_string(), port));
        }
        Ok(())
    }

    fn finish_map(mut self) -> Result<(usize, MaskMap), String> {
        self.map.scrub.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        self.map.scrub.dedup_by(|a, b| a.0 == b.0);
        self.map.host_ports.sort_by(|a, b| {
            b.0.len()
                .cmp(&a.0.len())
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.1.cmp(&b.1))
        });
        self.map.host_ports.dedup();
        self.map.host_prefix = format!("{MASK_PLACEHOLDER_PREFIX}-{}-h", self.map.nonce);
        let mut by_host: HashMap<String, Vec<u16>> = HashMap::new();
        for (host, port) in &self.map.host_ports {
            let entry = by_host.entry(host.clone()).or_default();
            if !entry.contains(port) {
                entry.push(*port);
            }
        }
        self.map.host_port_map = by_host;
        if self.node_count == 0 {
            return Err("未解析到可脱敏的节点".into());
        }
        Ok((self.node_count, self.map))
    }
}

fn normalized_key(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn first_char_hint(real: &str) -> String {
    let trimmed = real.strip_prefix('/').unwrap_or(real);
    trimmed.chars().next().map(|c| c.to_string()).unwrap_or_default()
}

fn boundary_count(haystack: &str, needle: &str, numeric: bool) -> u32 {
    if needle.is_empty() {
        return 0;
    }
    let bytes = haystack.as_bytes();
    let mut count = 0u32;
    let mut pos = 0usize;
    while let Some(rel) = haystack[pos..].find(needle) {
        let start = pos + rel;
        let end = start + needle.len();
        let ok = if numeric {
            (start == 0 || !bytes[start - 1].is_ascii_digit())
                && (end >= bytes.len() || !bytes[end].is_ascii_digit())
        } else {
            true
        };
        if ok {
            count = count.saturating_add(1);
        }
        pos = end;
    }
    count
}

fn build_details(
    map: &MaskMap,
    fake_bodies: &[(usize, Vec<u8>)],
) -> (Vec<MaskTaskDetail>, MaskDetailSummary) {
    let joined = fake_bodies
        .iter()
        .map(|(_, body)| String::from_utf8_lossy(body))
        .collect::<Vec<_>>()
        .join("\n");
    let mut details = map.details.clone();
    for detail in &mut details {
        detail.occurrences = boundary_count(
            &joined,
            &detail.placeholder,
            detail.kind == "port",
        );
    }
    details.sort_by(|a, b| {
        b.occurrences
            .cmp(&a.occurrences)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.placeholder.cmp(&b.placeholder))
    });
    let hosts = map.host_by_real.len() as u32;
    let ports = map.port_by_real.len() as u32;
    let paths = map.path_by_real.len() as u32;
    let uuids = map.uuid_by_real.len() as u32;
    let credentials = map.generic_by_real.len() as u32;
    let unique_values = hosts
        .saturating_add(ports)
        .saturating_add(paths)
        .saturating_add(uuids)
        .saturating_add(credentials);
    let stored_values = details.len() as u32;
    let summary = MaskDetailSummary {
        unique_values,
        stored_values,
        truncated: unique_values > stored_values,
        hosts,
        ports,
        paths,
        uuids,
        credentials,
        callbacks: 0,
        replaced_total: 0,
        used_values: 0,
        verified: false,
    };
    (details, summary)
}

fn scrub_ports_with_map(text: &str, map: &MaskMap) -> String {
    if text.is_empty() || map.ports.is_empty() {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos].is_ascii_digit() {
            let start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
            let token = &text[start..pos];
            if let Ok(port) = token.parse::<u16>()
                && let Some(scrub_token) = map.port_scrubs.get(&port)
            {
                out.push_str(scrub_token);
                continue;
            }
            out.push_str(token);
        } else {
            let ch = text[pos..].chars().next().unwrap_or('\0');
            out.push(ch);
            pos += ch.len_utf8();
        }
    }
    out
}

fn scrub_text_with_map(map: &MaskMap, text: &mut String) {
    if text.is_empty() {
        return;
    }
    let mut current = text.clone();
    for (real, fake) in &map.scrub {
        if real.is_empty() || current.is_empty() {
            continue;
        }
        if real.chars().count() < 3 {
            if current == *real {
                current = fake.clone();
            }
            continue;
        }
        if current.contains(real.as_str()) {
            current = current.replace(real, fake);
        }
    }
    current = scrub_ports_with_map(&current, map);
    *text = current;
}

fn is_name_key(key: &str) -> bool {
    matches!(key, "name" | "ps" | "remarks" | "remark" | "tag" | "title")
}

fn is_port_key(key: &str) -> bool {
    matches!(key, "port" | "serverport" | "mport" | "ports" | "portrange" | "localport")
        || key.ends_with("port")
}

fn is_uuid_key(key: &str) -> bool {
    matches!(key, "uuid" | "userid" | "id")
}

fn is_path_key(key: &str) -> bool {
    key.contains("path")
        || key.contains("servicename")
        || matches!(key, "grpcservice" | "spx" | "spiderx")
}

fn is_host_key(key: &str) -> bool {
    matches!(
        key,
        "server"
            | "address"
            | "addr"
            | "add"
            | "host"
            | "hostname"
            | "hosts"
            | "sni"
            | "servername"
            | "peer"
            | "domain"
            | "authority"
            | "endpoint"
    ) || key.ends_with("host")
        || key.ends_with("hostname")
        || key.ends_with("servername")
}

fn is_credential_key(key: &str) -> bool {
    matches!(
        key,
        "password"
            | "passwd"
            | "pass"
            | "secret"
            | "token"
            | "auth"
            | "authstr"
            | "username"
            | "user"
            | "psk"
            | "presharedkey"
            | "privatekey"
            | "publickey"
            | "pbk"
            | "shortid"
            | "sid"
            | "obfspassword"
            | "obfsparam"
            | "protoparam"
            | "protocolparam"
            | "key"
            | "cookie"
            | "session"
            | "credential"
            | "encryptionkey"
            | "fingerprint"
            | "ca"
            | "castr"
    ) || key.contains("password")
        || key.contains("secret")
        || key.contains("token")
        || key.contains("privatekey")
        || key.contains("publickey")
        || key.contains("authstr")
        || key.contains("username")
        || key.contains("shortid")
}

fn is_enum_key(key: &str) -> bool {
    matches!(
        key,
        "type"
            | "network"
            | "tls"
            | "security"
            | "flow"
            | "cipher"
            | "method"
            | "mode"
            | "udp"
            | "tfo"
            | "mptcp"
            | "alpn"
            | "clientfingerprint"
            | "skipcertverify"
            | "scv"
            | "alterid"
            | "packetencoding"
            | "congestion"
            | "udprelaymode"
            | "reducertt"
            | "insecure"
            | "allowinsecure"
            | "fastopen"
            | "obfs"
            | "plugin"
            | "up"
            | "down"
            | "version"
            | "protocol"
            | "remarks"
            | "group"
            | "dialerproxy"
            | "interface"
            | "routingmark"
    )
}

fn sanitize_yaml_value(value: &mut YamlValue, ctx: &mut Sanitizer, _key_hint: &str) -> Result<(), String> {
    match value {
        YamlValue::Mapping(map) => {
            let keys: Vec<YamlValue> = map.keys().cloned().collect();
            for key in keys {
                let Some(raw_key) = key.as_str() else {
                    continue;
                };
                let norm = normalized_key(raw_key);
                let Some(child) = map.get_mut(&key) else {
                    continue;
                };
                if is_name_key(&norm) {
                    continue;
                }
                if norm == "headers" || norm == "header" {
                    sanitize_yaml_headers(child, ctx)?;
                    continue;
                }
                sanitize_yaml_child(child, ctx, &norm)?;
            }
        }
        YamlValue::Sequence(items) => {
            for item in items {
                sanitize_yaml_value(item, ctx, _key_hint)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn sanitize_yaml_headers(value: &mut YamlValue, ctx: &mut Sanitizer) -> Result<(), String> {
    match value {
        YamlValue::Mapping(map) => {
            let keys: Vec<YamlValue> = map.keys().cloned().collect();
            for key in keys {
                let Some(raw_key) = key.as_str() else { continue; };
                let norm = normalized_key(raw_key);
                let Some(child) = map.get_mut(&key) else { continue; };
                if norm == "host" {
                    sanitize_yaml_child(child, ctx, "host")?;
                } else if let YamlValue::Sequence(items) = child {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            let fake = ctx.fake_generic(s);
                            *item = YamlValue::String(fake);
                        }
                    }
                } else if let Some(s) = child.as_str() {
                    let fake = ctx.fake_generic(s);
                    *child = YamlValue::String(fake);
                } else {
                    sanitize_yaml_value(child, ctx, &norm)?;
                }
            }
        }
        _ => sanitize_yaml_value(value, ctx, "headers")?,
    }
    Ok(())
}

fn sanitize_yaml_child(value: &mut YamlValue, ctx: &mut Sanitizer, key: &str) -> Result<(), String> {
    if is_enum_key(key) && !matches!(key, "remarks" | "group") {
        return Ok(());
    }
    match value {
        YamlValue::String(text) => {
            let real = text.clone();
            let fake = if is_port_key(key) {
                match real.trim().parse::<u16>() {
                    Ok(port) if port > 0 => ctx.fake_port(port).to_string(),
                    _ => ctx.fake_generic(&real),
                }
            } else if is_host_key(key) {
                if real.contains(',') {
                    real.split(',')
                        .map(|part| ctx.fake_host(part.trim()))
                        .collect::<Vec<_>>()
                        .join(",")
                } else {
                    ctx.fake_host(&real)
                }
            } else if is_uuid_key(key) {
                ctx.fake_uuid(real.trim())
            } else if is_path_key(key) {
                ctx.fake_path(&real)
            } else if is_credential_key(key)
                || key.contains("password")
                || key.contains("secret")
                || key.contains("token")
                || key.contains("key")
                || key.contains("auth")
            {
                ctx.fake_generic(&real)
            } else {
                return Ok(());
            };
            if fake != *text {
                *text = fake;
            }
        }
        YamlValue::Number(number) => {
            if is_port_key(key)
                && let Some(port) = number.as_u64().and_then(|v| u16::try_from(v).ok())
                && port > 0
            {
                let fake = ctx.fake_port(port);
                *value = YamlValue::Number(serde_yaml::Number::from(fake));
            } else if is_uuid_key(key) {
                let real = number.to_string();
                let fake = ctx.fake_uuid(&real);
                *value = YamlValue::String(fake);
            }
        }
        YamlValue::Sequence(items) => {
            for item in items {
                if let YamlValue::String(s) = item {
                    let real = s.clone();
                    let fake = if is_host_key(key) {
                        ctx.fake_host(&real)
                    } else if is_path_key(key) {
                        ctx.fake_path(&real)
                    } else if is_port_key(key) {
                        match real.trim().parse::<u16>() {
                            Ok(port) if port > 0 => ctx.fake_port(port).to_string(),
                            _ => ctx.fake_generic(&real),
                        }
                    } else {
                        continue;
                    };
                    *s = fake;
                } else {
                    sanitize_yaml_value(item, ctx, key)?;
                }
            }
        }
        YamlValue::Mapping(_) => sanitize_yaml_value(value, ctx, key)?,
        _ => {}
    }
    Ok(())
}

fn yaml_first_host_and_port(map: &YamlMapping) -> (Option<String>, Option<u16>) {
    let mut host = None;
    let mut port = None;
    for (k, v) in map {
        let Some(key) = k.as_str() else { continue; };
        let norm = normalized_key(key);
        if host.is_none()
            && matches!(norm.as_str(), "server" | "address" | "host" | "add")
            && let Some(s) = v.as_str()
        {
            host = Some(s.to_string());
        }
        if port.is_none() && is_port_key(&norm) {
            match v {
                YamlValue::Number(n) => port = n.as_u64().and_then(|p| u16::try_from(p).ok()),
                YamlValue::String(s) => port = s.trim().parse::<u16>().ok(),
                _ => {}
            }
        }
    }
    (host, port)
}

fn scrub_canonical_names(value: &mut YamlValue, map: &MaskMap) {
    match value {
        YamlValue::Mapping(map_node) => {
            for (key, child) in map_node.iter_mut() {
                let norm = key.as_str().map(normalized_key).unwrap_or_default();
                if is_name_key(&norm) {
                    if let Some(name) = child.as_str() {
                        let mut owned = name.to_string();
                        scrub_text_with_map(map, &mut owned);
                        if owned != name {
                            *child = YamlValue::String(owned);
                        }
                    } else {
                        scrub_canonical_names(child, map);
                    }
                } else {
                    scrub_canonical_names(child, map);
                }
            }
        }
        YamlValue::Sequence(items) => {
            for item in items {
                scrub_canonical_names(item, map);
            }
        }
        _ => {}
    }
}

fn serialize_canonical_nodes(mut nodes: Vec<YamlValue>, map: &MaskMap) -> Result<Vec<u8>, String> {
    if nodes.is_empty() {
        return Err("未生成可脱敏的节点".into());
    }
    for node in nodes.iter_mut() {
        scrub_canonical_names(node, map);
    }
    let mut out = YamlMapping::new();
    out.insert(YamlValue::String("proxies".into()), YamlValue::Sequence(nodes));
    serde_yaml::to_string(&YamlValue::Mapping(out))
        .map(String::into_bytes)
        .map_err(|_| "生成假订阅失败".to_string())
}

fn parse_clash_yaml_nodes(content: &str, ctx: &mut Sanitizer) -> Result<Vec<YamlValue>, String> {
    let mut doc: YamlValue =
        serde_yaml::from_str(content).map_err(|_| "Clash YAML 解析失败".to_string())?;
    let root = doc
        .as_mapping_mut()
        .ok_or_else(|| "Clash 配置格式无效".to_string())?;
    let key = if root.contains_key(YamlValue::String("proxies".into())) {
        YamlValue::String("proxies".into())
    } else if root.contains_key(YamlValue::String("Proxy".into())) {
        YamlValue::String("Proxy".into())
    } else {
        return Err("Clash 配置中未找到 proxies 节点列表".into());
    };
    let proxies = root
        .get_mut(&key)
        .and_then(YamlValue::as_sequence_mut)
        .ok_or_else(|| "Clash proxies 字段不是节点列表".to_string())?;
    let mut nodes = Vec::new();
    for mut proxy in std::mem::take(proxies) {
        if proxy.as_mapping().is_none() {
            return Err("Clash 节点格式无效".into());
        }
        sanitize_yaml_value(&mut proxy, ctx, "")?;
        let sanitized = proxy
            .as_mapping()
            .ok_or_else(|| "Clash 节点脱敏失败".to_string())?;
        let (host, port) = yaml_first_host_and_port(sanitized);
        ctx.record_node(host.as_deref(), port)?;
        nodes.push(proxy);
    }
    if nodes.is_empty() {
        return Err("Clash 配置中没有节点".into());
    }
    Ok(nodes)
}

fn decode_data_uri(value: &str) -> Result<Vec<u8>, String> {
    let Some(rest) = value.strip_prefix("data:") else {
        return Err("不是 data URI".into());
    };
    let Some((meta, data)) = rest.split_once(',') else {
        return Err("data URI 格式无效".into());
    };
    if meta.to_ascii_lowercase().ends_with(";base64") {
        let payload: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        decode_base64_loose(&payload).ok_or_else(|| "data URI Base64 解码失败".to_string())
    } else {
        let decoded = percent_decode_str(data).collect::<Vec<u8>>();
        Ok(decoded)
    }
}

fn decode_source_query_value(value: &str) -> String {
    let direct = value.to_string();
    if direct.contains("://") || direct.starts_with("data:") {
        return direct;
    }
    let decoded = percent_decode_str(&direct).decode_utf8_lossy().into_owned();
    if decoded.contains("://") || decoded.starts_with("data:") {
        decoded
    } else {
        direct
    }
}

fn split_suffix<'a>(raw: &'a str, chars: &[char]) -> (&'a str, Option<&'a str>) {
    if let Some(pos) = raw.find(chars) {
        (&raw[..pos], Some(&raw[pos..]))
    } else {
        (raw, None)
    }
}

fn yaml_insert_str(map: &mut YamlMapping, key: &str, value: impl Into<String>) {
    map.insert(
        YamlValue::String(key.to_string()),
        YamlValue::String(value.into()),
    );
}

fn yaml_insert_bool(map: &mut YamlMapping, key: &str, value: bool) {
    map.insert(YamlValue::String(key.to_string()), YamlValue::Bool(value));
}

fn yaml_insert_num(map: &mut YamlMapping, key: &str, value: u16) {
    map.insert(
        YamlValue::String(key.to_string()),
        YamlValue::Number(serde_yaml::Number::from(value)),
    );
}

fn yaml_insert_mapping(map: &mut YamlMapping, key: &str, value: YamlMapping) {
    map.insert(
        YamlValue::String(key.to_string()),
        YamlValue::Mapping(value),
    );
}

fn yaml_insert_seq(map: &mut YamlMapping, key: &str, values: Vec<String>) {
    map.insert(
        YamlValue::String(key.to_string()),
        YamlValue::Sequence(values.into_iter().map(YamlValue::String).collect()),
    );
}

fn parse_flag(raw: &str) -> Option<bool> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Some(true);
    }
    match lower.as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => lower.parse::<i64>().ok().map(|value| value != 0),
    }
}

fn parse_query_pairs(raw: &str) -> Vec<(String, String)> {
    raw.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let key = percent_decode_str(key).decode_utf8_lossy().into_owned();
            let value = percent_decode_str(value).decode_utf8_lossy().into_owned();
            (key, value)
        })
        .collect()
}

fn query_norm(pairs: &[(String, String)], names: &[&str]) -> Option<String> {
    let normalized: Vec<String> = names.iter().map(|name| normalized_key(name)).collect();
    pairs
        .iter()
        .find(|(key, _)| {
            let key_norm = normalized_key(key);
            normalized.contains(&key_norm)
        })
        .map(|(_, value)| value.clone())
}

fn query_bool(pairs: &[(String, String)], names: &[&str]) -> Option<bool> {
    query_norm(pairs, names).and_then(|value| parse_flag(&value))
}

fn fake_host_value(ctx: &mut Sanitizer, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains(',') {
        trimmed.split(',').map(|part| ctx.fake_host(part.trim())).collect::<Vec<_>>().join(",")
    } else {
        ctx.fake_host(trimmed)
    }
}

fn mask_value_by_key(key: &str, value: &str, ctx: &mut Sanitizer) -> String {
    let norm = normalized_key(key);
    if norm.is_empty() {
        return ctx.fake_generic(value);
    }
    if is_host_key(&norm)
        || matches!(norm.as_str(), "sni" | "peer" | "servername" | "obfshost" | "authority")
    {
        fake_host_value(ctx, value)
    } else if is_path_key(&norm)
        || matches!(norm.as_str(), "path" | "spx" | "spiderx" | "servicename")
    {
        ctx.fake_path(value)
    } else if is_uuid_key(&norm) {
        ctx.fake_uuid(value)
    } else if is_port_key(&norm) {
        match value.trim().parse::<u16>() {
            Ok(port) if port > 0 => ctx.fake_port(port).to_string(),
            _ => ctx.fake_generic(value),
        }
    } else if is_credential_key(&norm)
        || norm.contains("pass")
        || norm.contains("secret")
        || norm.contains("token")
        || norm.contains("key")
        || norm.contains("auth")
        || norm.contains("pin")
        || matches!(norm.as_str(), "sid" | "pbk")
    {
        ctx.fake_generic(value)
    } else if matches!(
        norm.as_str(),
        "mode"
            | "tls"
            | "mux"
            | "version"
            | "udp"
            | "obfs"
            | "protocol"
            | "alpn"
            | "flow"
            | "fp"
            | "clientfingerprint"
            | "congestioncontrol"
            | "udprelaymode"
            | "reducertt"
            | "disable"
            | "enable"
    ) {
        value.to_string()
    } else {
        ctx.fake_generic(value)
    }
}

fn sanitize_plugin_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

struct SsPlugin {
    name: String,
    opts: Option<YamlMapping>,
}

fn plugin_mode_value(raw: &str, allowed: &[&str], ctx: &mut Sanitizer) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if allowed.iter().any(|item| *item == lower) {
        lower
    } else {
        ctx.fake_generic(trimmed)
    }
}

fn build_ss_plugin(plugin_raw: &str, ctx: &mut Sanitizer) -> Result<Option<SsPlugin>, String> {
    let raw = plugin_raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let mut parts = raw.split(';');
    let Some(name_raw) = parts.next() else {
        return Ok(None);
    };
    let name_trimmed = name_raw.trim();
    if name_trimmed.is_empty() {
        return Ok(None);
    }
    let name_lower = name_trimmed.to_ascii_lowercase();
    let mut raw_opts: Vec<(String, Option<String>)> = Vec::new();
    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((key, value)) = part.split_once('=') {
            raw_opts.push((key.trim().to_string(), Some(value.trim().to_string())));
        } else {
            raw_opts.push((part.to_string(), None));
        }
    }
    let mut opts = YamlMapping::new();
    let name = match name_lower.as_str() {
        "obfs-local" | "simple-obfs" | "obfs" => {
            for (key, value) in &raw_opts {
                match normalized_key(key).as_str() {
                    "obfs" | "mode" => {
                        if let Some(value) = value {
                            let mode = plugin_mode_value(value, &["http", "tls"], ctx);
                            yaml_insert_str(&mut opts, "mode", mode);
                        }
                    }
                    "obfshost" | "host" => {
                        if let Some(value) = value {
                            yaml_insert_str(&mut opts, "host", fake_host_value(ctx, value));
                        }
                    }
                    _ => {}
                }
            }
            "obfs".to_string()
        }
        "v2ray-plugin" => {
            for (key, value) in &raw_opts {
                match normalized_key(key).as_str() {
                    "mode" => {
                        if let Some(value) = value {
                            let mode = plugin_mode_value(value, &["websocket", "quic"], ctx);
                            yaml_insert_str(&mut opts, "mode", mode);
                        }
                    }
                    "host" => {
                        if let Some(value) = value {
                            yaml_insert_str(&mut opts, "host", fake_host_value(ctx, value));
                        }
                    }
                    "path" => {
                        if let Some(value) = value {
                            yaml_insert_str(&mut opts, "path", ctx.fake_path(value));
                        }
                    }
                    "tls" => {
                        let enabled = value.as_deref().and_then(parse_flag).unwrap_or(true);
                        yaml_insert_bool(&mut opts, "tls", enabled);
                    }
                    "mux" => {
                        let enabled = match value {
                            None => true,
                            Some(value) => parse_flag(value)
                                .unwrap_or_else(|| value.trim().parse::<u32>().map(|n| n > 0).unwrap_or(false)),
                        };
                        yaml_insert_bool(&mut opts, "mux", enabled);
                    }
                    "skipcertverify" | "allowinsecure" => {
                        if let Some(enabled) = value.as_deref().and_then(parse_flag) {
                            yaml_insert_bool(&mut opts, "skip-cert-verify", enabled);
                        }
                    }
                    _ => {}
                }
            }
            "v2ray-plugin".to_string()
        }
        _ => {
            let safe_name = sanitize_plugin_token(name_trimmed)
                .ok_or_else(|| "SS 插件名称无效".to_string())?;
            for (key, value) in &raw_opts {
                let Some(safe_key) = sanitize_plugin_token(key) else {
                    continue;
                };
                let norm = normalized_key(&safe_key);
                let inserted = match norm.as_str() {
                    "tls" | "mux" | "udp" | "fastopen" | "skipcertverify" | "allowinsecure" => {
                        let enabled = value.as_deref().and_then(parse_flag).unwrap_or(true);
                        yaml_insert_bool(&mut opts, &safe_key, enabled);
                        true
                    }
                    "mode" => {
                        if let Some(value) = value {
                            let mode = plugin_mode_value(
                                value,
                                &["websocket", "quic", "http", "tls", "auto", "native"],
                                ctx,
                            );
                            yaml_insert_str(&mut opts, &safe_key, mode);
                            true
                        } else {
                            false
                        }
                    }
                    _ => match value {
                        Some(value) => {
                            let masked = mask_value_by_key(&safe_key, value, ctx);
                            yaml_insert_str(&mut opts, &safe_key, masked);
                            true
                        }
                        None => {
                            yaml_insert_bool(&mut opts, &safe_key, true);
                            true
                        }
                    },
                };
                if !inserted {
                    continue;
                }
            }
            safe_name
        }
    };
    let opts = if opts.is_empty() { None } else { Some(opts) };
    Ok(Some(SsPlugin { name, opts }))
}

fn build_node_base(
    ctx: &mut Sanitizer,
    name: Option<&str>,
    node_type: &str,
    host: &str,
    port: u16,
) -> Result<YamlMapping, String> {
    let fake_host = ctx.fake_host(host);
    let fake_port = ctx.fake_port(port);
    let clean_name = name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{fake_host}:{fake_port}"));
    let mut node = YamlMapping::new();
    yaml_insert_str(&mut node, "name", clean_name);
    yaml_insert_str(&mut node, "type", node_type);
    yaml_insert_str(&mut node, "server", fake_host.clone());
    yaml_insert_num(&mut node, "port", fake_port);
    ctx.record_node(Some(&fake_host), Some(fake_port))?;
    Ok(node)
}

fn insert_ws_opts(
    node: &mut YamlMapping,
    path: Option<&str>,
    host: Option<&str>,
    ctx: &mut Sanitizer,
) {
    let mut opts = YamlMapping::new();
    if let Some(path) = path.map(str::trim).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut opts, "path", ctx.fake_path(path));
    }
    if let Some(host) = host.map(str::trim).filter(|value| !value.is_empty()) {
        let mut headers = YamlMapping::new();
        yaml_insert_str(&mut headers, "Host", fake_host_value(ctx, host));
        yaml_insert_mapping(&mut opts, "headers", headers);
    }
    if !opts.is_empty() {
        yaml_insert_mapping(node, "ws-opts", opts);
    }
}

fn insert_grpc_opts(node: &mut YamlMapping, service: Option<&str>, ctx: &mut Sanitizer) {
    if let Some(service) = service.map(str::trim).filter(|value| !value.is_empty()) {
        let mut opts = YamlMapping::new();
        yaml_insert_str(&mut opts, "grpc-service-name", ctx.fake_path(service));
        yaml_insert_mapping(node, "grpc-opts", opts);
    }
}

fn insert_h2_opts(
    node: &mut YamlMapping,
    path: Option<&str>,
    host: Option<&str>,
    ctx: &mut Sanitizer,
) {
    let mut opts = YamlMapping::new();
    if let Some(path) = path.map(str::trim).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut opts, "path", ctx.fake_path(path));
    }
    if let Some(host) = host.map(str::trim).filter(|value| !value.is_empty()) {
        yaml_insert_seq(&mut opts, "host", vec![fake_host_value(ctx, host)]);
    }
    if !opts.is_empty() {
        yaml_insert_mapping(node, "h2-opts", opts);
    }
}

fn insert_http_opts(
    node: &mut YamlMapping,
    path: Option<&str>,
    host: Option<&str>,
    ctx: &mut Sanitizer,
) {
    let mut opts = YamlMapping::new();
    if let Some(path) = path.map(str::trim).filter(|value| !value.is_empty()) {
        yaml_insert_seq(&mut opts, "path", vec![ctx.fake_path(path)]);
    }
    if let Some(host) = host.map(str::trim).filter(|value| !value.is_empty()) {
        let mut headers = YamlMapping::new();
        yaml_insert_seq(&mut headers, "Host", vec![fake_host_value(ctx, host)]);
        yaml_insert_mapping(&mut opts, "headers", headers);
    }
    if !opts.is_empty() {
        yaml_insert_mapping(node, "http-opts", opts);
    }
}

fn insert_alpn_seq(node: &mut YamlMapping, key: &str, raw: &str) {
    let values: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    if !values.is_empty() {
        yaml_insert_seq(node, key, values);
    }
}

struct LinkAuthority {
    userinfo: Option<String>,
    host: String,
    port: u16,
    query: Vec<(String, String)>,
    fragment: Option<String>,
}

fn parse_host_port_pair(raw: &str) -> Result<(String, u16), String> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Err("节点地址格式无效".into());
    }
    let (host, port_raw) = if let Some(rest) = raw.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| "节点地址格式无效".to_string())?;
        let port = tail
            .trim()
            .strip_prefix(':')
            .ok_or_else(|| "节点端口无效".to_string())?;
        (host.trim().to_string(), port.trim().to_string())
    } else {
        let (host, port) = raw
            .rsplit_once(':')
            .ok_or_else(|| "节点地址格式无效".to_string())?;
        (host.trim().to_string(), port.trim().to_string())
    };
    if host.is_empty() {
        return Err("节点地址缺少主机名".to_string());
    }
    let port = port_raw
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| "节点端口无效".to_string())?;
    Ok((host, port))
}

fn parse_link_authority(rest: &str) -> Result<LinkAuthority, String> {
    let (before_frag, frag_raw) = match rest.split_once('#') {
        Some((left, right)) => (left, Some(right)),
        None => (rest, None),
    };
    let fragment = frag_raw
        .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
        .filter(|value| !value.trim().is_empty());
    let (main_raw, query_raw) = match before_frag.split_once('?') {
        Some((left, right)) => (left, Some(right)),
        None => (before_frag, None),
    };
    let main = main_raw.trim().trim_end_matches('/');
    let (userinfo, hostport) = match main.rsplit_once('@') {
        Some((left, right)) => (
            Some(percent_decode_str(left).decode_utf8_lossy().into_owned()),
            right,
        ),
        None => (None, main),
    };
    let (host, port) = parse_host_port_pair(hostport)?;
    Ok(LinkAuthority {
        userinfo: userinfo.filter(|value| !value.is_empty()),
        host,
        port,
        query: query_raw.map(parse_query_pairs).unwrap_or_default(),
        fragment,
    })
}

fn json_field_ci<'a>(
    obj: &'a serde_json::Map<String, JsonValue>,
    names: &[&str],
) -> Option<&'a JsonValue> {
    for name in names {
        if let Some(value) = obj.get(*name) {
            return Some(value);
        }
    }
    obj.iter()
        .find(|(key, _)| names.iter().any(|name| key.eq_ignore_ascii_case(name)))
        .map(|(_, value)| value)
}

fn json_value_string(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        JsonValue::Number(number) => Some(number.to_string()),
        JsonValue::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn json_field_string(obj: &serde_json::Map<String, JsonValue>, names: &[&str]) -> Option<String> {
    json_field_ci(obj, names).and_then(json_value_string)
}

fn json_field_bool(obj: &serde_json::Map<String, JsonValue>, names: &[&str]) -> Option<bool> {
    json_field_ci(obj, names).and_then(|value| match value {
        JsonValue::Bool(flag) => Some(*flag),
        JsonValue::String(text) => parse_flag(text),
        JsonValue::Number(number) => number.as_i64().map(|number| number != 0),
        _ => None,
    })
}

fn json_field_port(obj: &serde_json::Map<String, JsonValue>, names: &[&str]) -> Option<u16> {
    json_field_string(obj, names)
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
}

fn parse_vmess_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let (payload, suffix) = split_suffix(rest, &['?', '#']);
    let decoded =
        decode_base64_loose(payload.trim()).ok_or_else(|| "VMess 链接解码失败".to_string())?;
    let value: JsonValue =
        serde_json::from_slice(&decoded).map_err(|_| "VMess 节点 JSON 无效".to_string())?;
    let obj = value
        .as_object()
        .ok_or_else(|| "VMess 节点 JSON 无效".to_string())?;
    let fragment_name = suffix
        .and_then(|raw| raw.split_once('#').map(|(_, right)| right))
        .map(|fragment| percent_decode_str(fragment).decode_utf8_lossy().into_owned())
        .filter(|value| !value.trim().is_empty());
    let name = json_field_string(obj, &["ps", "name", "remarks"]).or(fragment_name);
    let host = json_field_string(obj, &["add", "server", "address"])
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "VMess 节点缺少服务器地址".to_string())?;
    let port = json_field_port(obj, &["port"]).ok_or_else(|| "VMess 端口无效".to_string())?;
    let uuid = json_field_string(obj, &["id", "uuid"])
        .ok_or_else(|| "VMess 节点缺少凭据".to_string())?;
    let mut node = build_node_base(ctx, name.as_deref(), "vmess", &host, port)?;
    yaml_insert_str(&mut node, "uuid", ctx.fake_uuid(&uuid));
    let alter_id = json_field_string(obj, &["aid", "alterId", "alterid"])
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    node.insert(
        YamlValue::String("alterId".into()),
        YamlValue::Number(serde_yaml::Number::from(alter_id)),
    );
    let cipher = json_field_string(obj, &["scy", "cipher", "security"])
        .unwrap_or_else(|| "auto".to_string());
    yaml_insert_str(&mut node, "cipher", cipher);
    let net_raw = json_field_string(obj, &["net", "network"])
        .unwrap_or_else(|| "tcp".to_string())
        .to_ascii_lowercase();
    let header_type = json_field_string(obj, &["type", "headerType"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    let network = if net_raw == "tcp" && header_type == "http" {
        "http".to_string()
    } else {
        net_raw
    };
    yaml_insert_str(&mut node, "network", network.clone());
    let tls_raw = json_field_string(obj, &["tls"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !tls_raw.is_empty() && !matches!(tls_raw.as_str(), "none" | "false" | "0") {
        yaml_insert_bool(&mut node, "tls", true);
    }
    let sni = json_field_string(obj, &["sni", "servername"]);
    let version = json_field_string(obj, &["v"]).unwrap_or_default();
    let mut host_header = json_field_string(obj, &["host", "wsHost"]);
    let mut path = json_field_string(obj, &["path", "wsPath"]);
    if version == "1"
        && path.is_none()
        && let Some(split_host) = host_header.clone()
        && let Some((host_part, path_part)) = split_host.split_once(';')
    {
        host_header = Some(host_part.to_string());
        path = Some(path_part.to_string());
    }
    if let Some(sni) = sni.as_deref().filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "servername", ctx.fake_host(sni));
    } else if network == "grpc"
        && let Some(host_header) = host_header.as_deref().filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "servername", fake_host_value(ctx, host_header));
    }
    if let Some(skip) = json_field_bool(
        obj,
        &[
            "allowInsecure",
            "skip-cert-verify",
            "skipCertVerify",
            "skip_cert_verify",
            "insecure",
        ],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(fingerprint) = json_field_string(obj, &["fp", "client-fingerprint", "fingerprint"])
    {
        yaml_insert_str(&mut node, "client-fingerprint", fingerprint);
    }
    if let Some(packet_encoding) =
        json_field_string(obj, &["packetEncoding", "packet-encoding"])
    {
        yaml_insert_str(&mut node, "packet-encoding", packet_encoding);
    }
    if let Some(udp) = json_field_bool(obj, &["udp"]) {
        yaml_insert_bool(&mut node, "udp", udp);
    }
    if let Some(tfo) = json_field_bool(obj, &["tfo", "fast-open", "fastOpen"]) {
        yaml_insert_bool(&mut node, "fast-open", tfo);
    }
    match network.as_str() {
        "ws" => insert_ws_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        "grpc" => insert_grpc_opts(
            &mut node,
            path.as_deref().or(host_header.as_deref()),
            ctx,
        ),
        "h2" => insert_h2_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        "http" => insert_http_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        _ => {}
    }
    Ok(node)
}

fn decode_ss_credentials(left: &str) -> Option<String> {
    if left.contains(':') {
        Some(percent_decode_str(left).decode_utf8_lossy().into_owned())
    } else {
        let decoded_input = percent_decode_str(left).decode_utf8_lossy().into_owned();
        decode_base64_loose(&decoded_input)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn parse_ss_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let (before_frag, frag_raw) = match rest.split_once('#') {
        Some((left, right)) => (left, Some(right)),
        None => (rest, None),
    };
    let fragment = frag_raw
        .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
        .filter(|value| !value.trim().is_empty());
    let (main, query_raw) = match before_frag.split_once('?') {
        Some((left, right)) => (left, Some(right)),
        None => (before_frag, None),
    };
    let query = query_raw.map(parse_query_pairs).unwrap_or_default();
    let (method, pass, host, port) = if let Some((left, right)) = main.rsplit_once('@') {
        let (host, port) = parse_host_port_pair(right)?;
        let creds = decode_ss_credentials(left.trim())
            .ok_or_else(|| "SS 凭据解码失败".to_string())?;
        let (method, pass) = creds
            .split_once(':')
            .ok_or_else(|| "SS 凭据格式无效".to_string())?;
        (method.trim().to_string(), pass.to_string(), host, port)
    } else {
        let decoded =
            decode_base64_loose(main.trim()).ok_or_else(|| "SS 链接解码失败".to_string())?;
        let inner = String::from_utf8_lossy(&decoded).into_owned();
        let (creds, hostport) = inner
            .rsplit_once('@')
            .ok_or_else(|| "SS 节点格式无效".to_string())?;
        let (host, port) = parse_host_port_pair(hostport)?;
        let (method, pass) = creds
            .split_once(':')
            .ok_or_else(|| "SS 凭据格式无效".to_string())?;
        (method.trim().to_string(), pass.to_string(), host, port)
    };
    if method.is_empty() {
        return Err("SS 加密方式无效".to_string());
    }
    let mut node = build_node_base(ctx, fragment.as_deref(), "ss", &host, port)?;
    yaml_insert_str(&mut node, "cipher", method);
    yaml_insert_str(&mut node, "password", ctx.fake_generic(&pass));
    if let Some(plugin_raw) = query_norm(&query, &["plugin"])
        && let Some(plugin) = build_ss_plugin(&plugin_raw, ctx)?
    {
        yaml_insert_str(&mut node, "plugin", plugin.name);
        if let Some(opts) = plugin.opts {
            yaml_insert_mapping(&mut node, "plugin-opts", opts);
        }
    }
    if let Some(udp) = query_bool(&query, &["udp"]) {
        yaml_insert_bool(&mut node, "udp", udp);
    }
    if let Some(tfo) = query_bool(&query, &["tfo", "fastopen", "fast-open"]) {
        yaml_insert_bool(&mut node, "fast-open", tfo);
    }
    if let Some(uot) = query_bool(&query, &["uot", "udp-over-tcp", "udpovertcp"]) {
        yaml_insert_bool(&mut node, "udp-over-tcp", uot);
    }
    Ok(node)
}

fn parse_ssr_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let decoded = decode_base64_loose(rest.trim()).ok_or_else(|| "SSR 链接解码失败".to_string())?;
    let text = String::from_utf8_lossy(&decoded).into_owned();
    let (main_raw, query_raw) = if let Some((left, right)) = text.split_once("/?") {
        (left, Some(right))
    } else if let Some((left, right)) = text.split_once('?') {
        (left, Some(right))
    } else {
        (text.as_str(), None)
    };
    let query_raw = query_raw.unwrap_or("");
    let (host, rest_parts): (String, Vec<&str>) = if let Some(after_bracket) = main_raw.trim().strip_prefix('[') {
        let Some((h, tail)) = after_bracket.split_once("]:") else {
            return Err("SSR 节点格式无效".into());
        };
        (h.trim().to_string(), tail.splitn(5, ':').collect())
    } else {
        let parts: Vec<&str> = main_raw.trim().splitn(6, ':').collect();
        if parts.len() < 6 {
            return Err("SSR 节点格式无效".into());
        }
        (parts[0].trim().to_string(), parts[1..].to_vec())
    };
    if rest_parts.len() < 5 {
        return Err("SSR 节点格式无效".into());
    }
    if host.is_empty() {
        return Err("SSR 服务器地址无效".into());
    }
    let port = rest_parts[0]
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| "SSR 端口无效".to_string())?;
    let protocol = rest_parts[1].trim().to_string();
    let method = rest_parts[2].trim().to_string();
    let obfs = rest_parts[3].trim().to_string();
    let pass_raw = decode_base64_loose(rest_parts[4].trim())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .ok_or_else(|| "SSR 密码解码失败".to_string())?;
    let mut name: Option<String> = None;
    let mut obfs_param: Option<String> = None;
    let mut proto_param: Option<String> = None;
    for pair in query_raw.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let key = key.to_ascii_lowercase();
        let value = decode_base64_loose(value)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_else(|| value.to_string());
        match key.as_str() {
            "remarks" if !value.trim().is_empty() => name = Some(value),
            "obfsparam" if !value.is_empty() => obfs_param = Some(value),
            "protoparam" if !value.is_empty() => proto_param = Some(value),
            _ => {}
        }
    }
    let mut node = build_node_base(ctx, name.as_deref(), "ssr", &host, port)?;
    yaml_insert_str(&mut node, "cipher", method);
    yaml_insert_str(&mut node, "password", ctx.fake_generic(&pass_raw));
    yaml_insert_str(&mut node, "protocol", protocol);
    yaml_insert_str(&mut node, "obfs", obfs);
    if let Some(param) = proto_param {
        yaml_insert_str(&mut node, "protocol-param", ctx.fake_generic(&param));
    }
    if let Some(param) = obfs_param {
        yaml_insert_str(&mut node, "obfs-param", ctx.fake_generic(&param));
    }
    Ok(node)
}

fn parse_vless_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let parsed = parse_link_authority(rest)?;
    let uuid = parsed
        .userinfo
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "VLESS 节点缺少凭据".to_string())?;
    let mut node = build_node_base(ctx, parsed.fragment.as_deref(), "vless", &parsed.host, parsed.port)?;
    yaml_insert_str(&mut node, "uuid", ctx.fake_uuid(&uuid));
    let q = &parsed.query;
    if let Some(flow) = query_norm(q, &["flow"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "flow", flow);
    }
    if let Some(encryption) = query_norm(q, &["encryption"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "encryption", encryption);
    }
    let security = query_norm(q, &["security"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    let reality = security == "reality" || query_norm(q, &["pbk"]).is_some();
    let tls_enabled = matches!(security.as_str(), "tls" | "reality" | "xtls")
        || query_bool(q, &["tls"]).unwrap_or(false);
    if tls_enabled {
        yaml_insert_bool(&mut node, "tls", true);
    }
    let network = query_norm(q, &["type", "network"])
        .unwrap_or_else(|| "tcp".to_string())
        .to_ascii_lowercase();
    yaml_insert_str(&mut node, "network", network.clone());
    if let Some(sni) = query_norm(q, &["sni", "servername", "peer"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "servername", fake_host_value(ctx, &sni));
    }
    if let Some(skip) = query_bool(
        q,
        &["allowinsecure", "insecure", "skip-cert-verify", "skipcertverify"],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(fingerprint) =
        query_norm(q, &["fp", "client-fingerprint", "clientfingerprint"]).filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "client-fingerprint", fingerprint);
    }
    if let Some(alpn) = query_norm(q, &["alpn"]).filter(|value| !value.is_empty()) {
        insert_alpn_seq(&mut node, "alpn", &alpn);
    }
    if reality {
        let mut opts = YamlMapping::new();
        if let Some(pbk) =
            query_norm(q, &["pbk", "publickey", "public-key"]).filter(|value| !value.is_empty())
        {
            yaml_insert_str(&mut opts, "public-key", ctx.fake_generic(&pbk));
        }
        if let Some(sid) =
            query_norm(q, &["sid", "shortid", "short-id"]).filter(|value| !value.is_empty())
        {
            yaml_insert_str(&mut opts, "short-id", ctx.fake_generic(&sid));
        }
        if !opts.is_empty() {
            yaml_insert_mapping(&mut node, "reality-opts", opts);
        }
    }
    let path = query_norm(q, &["path"]);
    let host_header = query_norm(q, &["host"]);
    let service_name =
        query_norm(q, &["servicename", "service-name"]).or_else(|| path.clone());
    match network.as_str() {
        "ws" => insert_ws_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        "grpc" => insert_grpc_opts(&mut node, service_name.as_deref(), ctx),
        "h2" => insert_h2_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        "http" => insert_http_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        _ => {}
    }
    if let Some(udp) = query_bool(q, &["udp"]) {
        yaml_insert_bool(&mut node, "udp", udp);
    }
    Ok(node)
}

fn parse_trojan_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let parsed = parse_link_authority(rest)?;
    let cred = parsed
        .userinfo
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Trojan 节点缺少凭据".to_string())?;
    let mut node = build_node_base(ctx, parsed.fragment.as_deref(), "trojan", &parsed.host, parsed.port)?;
    yaml_insert_str(&mut node, "password", ctx.fake_generic(&cred));
    let q = &parsed.query;
    if let Some(sni) = query_norm(q, &["sni", "peer", "servername"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "sni", fake_host_value(ctx, &sni));
    }
    let mut network = query_norm(q, &["type", "network"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    if network.is_empty() && query_bool(q, &["ws"]).unwrap_or(false) {
        network = "ws".to_string();
    }
    if !matches!(network.as_str(), "ws" | "grpc" | "h2" | "http") {
        network = "tcp".to_string();
    }
    yaml_insert_str(&mut node, "network", network.clone());
    if let Some(skip) = query_bool(
        q,
        &["allowinsecure", "insecure", "skip-cert-verify", "skipcertverify"],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(udp) = query_bool(q, &["udp"]) {
        yaml_insert_bool(&mut node, "udp", udp);
    }
    if let Some(tfo) = query_bool(q, &["tfo", "fastopen"]) {
        yaml_insert_bool(&mut node, "fast-open", tfo);
    }
    if let Some(alpn) = query_norm(q, &["alpn"]).filter(|value| !value.is_empty()) {
        insert_alpn_seq(&mut node, "alpn", &alpn);
    }
    let path = query_norm(q, &["path", "wspath"]);
    let host_header = query_norm(q, &["host"]);
    let service_name =
        query_norm(q, &["servicename", "service-name"]).or_else(|| path.clone());
    match network.as_str() {
        "ws" => insert_ws_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        "grpc" => insert_grpc_opts(&mut node, service_name.as_deref(), ctx),
        "h2" => insert_h2_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        "http" => insert_http_opts(&mut node, path.as_deref(), host_header.as_deref(), ctx),
        _ => {}
    }
    Ok(node)
}

fn parse_hysteria2_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let parsed = parse_link_authority(rest)?;
    let mut node = build_node_base(
        ctx,
        parsed.fragment.as_deref(),
        "hysteria2",
        &parsed.host,
        parsed.port,
    )?;
    let q = &parsed.query;
    let cred = parsed
        .userinfo
        .clone()
        .or_else(|| query_norm(q, &["auth", "authstr"]))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Hysteria2 节点缺少认证信息".to_string())?;
    yaml_insert_str(&mut node, "password", ctx.fake_generic(&cred));
    if let Some(sni) = query_norm(q, &["sni", "peer", "servername"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "sni", fake_host_value(ctx, &sni));
    }
    if let Some(obfs) = query_norm(q, &["obfs"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "obfs", obfs);
    }
    if let Some(obfs_password) = query_norm(q, &["obfspassword", "obfs-password"])
        .filter(|value| !value.is_empty())
    {
        yaml_insert_str(
            &mut node,
            "obfs-password",
            ctx.fake_generic(&obfs_password),
        );
    }
    if let Some(skip) = query_bool(
        q,
        &["insecure", "allowinsecure", "skip-cert-verify", "skipcertverify"],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(up) = query_norm(q, &["up", "upmbps"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "up", up);
    }
    if let Some(down) = query_norm(q, &["down", "downmbps"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "down", down);
    }
    if let Some(alpn) = query_norm(q, &["alpn"]).filter(|value| !value.is_empty()) {
        insert_alpn_seq(&mut node, "alpn", &alpn);
    }
    if let Some(fingerprint) =
        query_norm(q, &["pinsha256", "fingerprint"]).filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "fingerprint", ctx.fake_generic(&fingerprint));
    }
    if let Some(ca) = query_norm(q, &["ca"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "ca", ctx.fake_generic(&ca));
    }
    if let Some(ca_str) = query_norm(q, &["castr", "ca-str"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "ca-str", ctx.fake_generic(&ca_str));
    }
    if let Some(cwnd) = query_norm(q, &["cwnd"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "cwnd", cwnd);
    }
    if let Some(hop) = query_norm(q, &["hopinterval", "hop-interval"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "hop-interval", hop);
    }
    if let Some(ports) = query_norm(q, &["ports"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "ports", ctx.fake_generic(&ports));
    }
    Ok(node)
}

fn parse_hysteria_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let parsed = parse_link_authority(rest)?;
    let mut node = build_node_base(ctx, parsed.fragment.as_deref(), "hysteria", &parsed.host, parsed.port)?;
    let q = &parsed.query;
    let auth = query_norm(q, &["authstr", "auth"])
        .filter(|value| !value.is_empty())
        .or_else(|| parsed.userinfo.clone().filter(|value| !value.is_empty()));
    if let Some(auth) = auth {
        yaml_insert_str(&mut node, "auth-str", ctx.fake_generic(&auth));
    }
    if let Some(sni) = query_norm(q, &["sni", "peer", "servername"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "sni", fake_host_value(ctx, &sni));
    }
    if let Some(protocol) = query_norm(q, &["protocol"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "protocol", protocol);
    }
    if let Some(obfs_protocol) = query_norm(q, &["obfsprotocol", "obfs-protocol"])
        .filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "obfs-protocol", obfs_protocol);
    }
    if let Some(obfs) = query_norm(q, &["obfs"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "obfs", obfs);
    }
    if let Some(up) = query_norm(q, &["up", "upmbps"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "up", up);
    }
    if let Some(down) = query_norm(q, &["down", "downmbps"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "down", down);
    }
    if let Some(up_speed) = query_norm(q, &["upspeed", "up-speed"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "up-speed", up_speed);
    }
    if let Some(down_speed) =
        query_norm(q, &["downspeed", "down-speed"]).filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "down-speed", down_speed);
    }
    if let Some(obfs_param) =
        query_norm(q, &["obfsparam", "obfs-param"]).filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "obfs-param", ctx.fake_generic(&obfs_param));
    }
    if let Some(skip) = query_bool(
        q,
        &["insecure", "allowinsecure", "skip-cert-verify", "skipcertverify"],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(fingerprint) =
        query_norm(q, &["pinsha256", "fingerprint"]).filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "fingerprint", ctx.fake_generic(&fingerprint));
    }
    if let Some(alpn) = query_norm(q, &["alpn"]).filter(|value| !value.is_empty()) {
        insert_alpn_seq(&mut node, "alpn", &alpn);
    }
    if let Some(ca) = query_norm(q, &["ca"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "ca", ctx.fake_generic(&ca));
    }
    if let Some(ca_str) = query_norm(q, &["castr", "ca-str"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "ca-str", ctx.fake_generic(&ca_str));
    }
    if let Some(ports) = query_norm(q, &["ports"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "ports", ctx.fake_generic(&ports));
    }
    if let Some(hop) = query_norm(q, &["hopinterval", "hop-interval"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "hop-interval", hop);
    }
    Ok(node)
}

fn parse_tuic_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let parsed = parse_link_authority(rest)?;
    let userinfo = parsed
        .userinfo
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "TUIC 节点缺少凭据".to_string())?;
    let (uuid, pass) = match userinfo.split_once(':') {
        Some((uuid, pass)) => (uuid.to_string(), Some(pass.to_string())),
        None => (userinfo, None),
    };
    let mut node = build_node_base(ctx, parsed.fragment.as_deref(), "tuic", &parsed.host, parsed.port)?;
    yaml_insert_str(&mut node, "uuid", ctx.fake_uuid(&uuid));
    if let Some(pass) = pass.filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "password", ctx.fake_generic(&pass));
    }
    let q = &parsed.query;
    if let Some(sni) = query_norm(q, &["sni", "peer", "servername"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "sni", fake_host_value(ctx, &sni));
    }
    if let Some(congestion) = query_norm(q, &["congestioncontrol", "congestion-controller"])
        .filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "congestion-controller", congestion);
    }
    if let Some(mode) = query_norm(q, &["udprelaymode", "udp-relay-mode"])
        .filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "udp-relay-mode", mode);
    }
    if let Some(reduce_rtt) = query_bool(q, &["reducertt", "reduce-rtt"]) {
        yaml_insert_bool(&mut node, "reduce-rtt", reduce_rtt);
    }
    if let Some(disable_sni) = query_bool(q, &["disablesni", "disable-sni"]) {
        yaml_insert_bool(&mut node, "disable-sni", disable_sni);
    }
    if let Some(skip) = query_bool(
        q,
        &["insecure", "allowinsecure", "skip-cert-verify", "skipcertverify"],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(alpn) = query_norm(q, &["alpn"]).filter(|value| !value.is_empty()) {
        insert_alpn_seq(&mut node, "alpn", &alpn);
    }
    if let Some(heartbeat) = query_norm(q, &["heartbeatinterval", "heartbeat-interval"])
        .filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "heartbeat-interval", heartbeat);
    }
    if let Some(timeout) = query_norm(q, &["requesttimeout", "request-timeout"])
        .filter(|value| !value.is_empty())
    {
        yaml_insert_str(&mut node, "request-timeout", timeout);
    }
    Ok(node)
}

fn parse_anytls_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let parsed = parse_link_authority(rest)?;
    let cred = parsed
        .userinfo
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "AnyTLS 节点缺少凭据".to_string())?;
    let mut node = build_node_base(ctx, parsed.fragment.as_deref(), "anytls", &parsed.host, parsed.port)?;
    yaml_insert_str(&mut node, "password", ctx.fake_generic(&cred));
    let q = &parsed.query;
    if let Some(sni) = query_norm(q, &["sni", "peer", "servername"]).filter(|value| !value.is_empty()) {
        yaml_insert_str(&mut node, "sni", fake_host_value(ctx, &sni));
    }
    if let Some(udp) = query_bool(q, &["udp"]) {
        yaml_insert_bool(&mut node, "udp", udp);
    }
    if let Some(skip) = query_bool(
        q,
        &["insecure", "allowinsecure", "skip-cert-verify", "skipcertverify"],
    ) {
        yaml_insert_bool(&mut node, "skip-cert-verify", skip);
    }
    if let Some(tfo) = query_bool(q, &["tfo", "fastopen"]) {
        yaml_insert_bool(&mut node, "fast-open", tfo);
    }
    Ok(node)
}

fn parse_socks_link(rest: &str, ctx: &mut Sanitizer) -> Result<YamlMapping, String> {
    let (before_frag, frag_raw) = match rest.split_once('#') {
        Some((left, right)) => (left, Some(right)),
        None => (rest, None),
    };
    let fragment = frag_raw
        .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
        .filter(|value| !value.trim().is_empty());
    let (main, query_raw) = match before_frag.split_once('?') {
        Some((left, right)) => (left, Some(right)),
        None => (before_frag, None),
    };
    let query = query_raw.map(parse_query_pairs).unwrap_or_default();
    let (userinfo, host, port) = if main.contains('@') {
        let Some((left, right)) = main.rsplit_once('@') else {
            return Err("Socks 节点格式无效".into());
        };
        let (host, port) = parse_host_port_pair(right)?;
        (
            Some(percent_decode_str(left).decode_utf8_lossy().into_owned()),
            host,
            port,
        )
    } else {
        let decoded =
            decode_base64_loose(main.trim()).ok_or_else(|| "Socks 链接解码失败".to_string())?;
        let inner = String::from_utf8_lossy(&decoded).into_owned();
        let (left, right) = match inner.rsplit_once('@') {
            Some((left, right)) => (Some(left.to_string()), right),
            None => (None, inner.trim()),
        };
        let (host, port) = parse_host_port_pair(right)?;
        (
            left.map(|value| percent_decode_str(&value).decode_utf8_lossy().into_owned()),
            host,
            port,
        )
    };
    let mut node = build_node_base(ctx, fragment.as_deref(), "socks5", &host, port)?;
    if let Some(userinfo) = userinfo.filter(|value| !value.is_empty()) {
        let (username, pass) = match userinfo.split_once(':') {
            Some((username, pass)) => (username.to_string(), Some(pass.to_string())),
            None => (userinfo, None),
        };
        if !username.is_empty() {
            yaml_insert_str(&mut node, "username", ctx.fake_generic(&username));
        }
        if let Some(pass) = pass.filter(|value| !value.is_empty()) {
            yaml_insert_str(&mut node, "password", ctx.fake_generic(&pass));
        }
    }
    if let Some(udp) = query_bool(&query, &["udp"]) {
        yaml_insert_bool(&mut node, "udp", udp);
    }
    if let Some(tfo) = query_bool(&query, &["tfo", "fastopen"]) {
        yaml_insert_bool(&mut node, "fast-open", tfo);
    }
    Ok(node)
}

fn link_to_clash_node(line: &str, ctx: &mut Sanitizer) -> Result<Option<YamlValue>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return Ok(None);
    }
    let Some((scheme_raw, rest)) = trimmed.split_once("://") else {
        return if trimmed.contains("://") {
            Err("存在不支持的节点链接格式".into())
        } else {
            Ok(None)
        };
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    let node = match scheme.as_str() {
        "vmess" => parse_vmess_link(rest, ctx)?,
        "ssr" => parse_ssr_link(rest, ctx)?,
        "ss" => parse_ss_link(rest, ctx)?,
        "vless" => parse_vless_link(rest, ctx)?,
        "trojan" => parse_trojan_link(rest, ctx)?,
        "hysteria" => parse_hysteria_link(rest, ctx)?,
        "hysteria2" | "hy2" => parse_hysteria2_link(rest, ctx)?,
        "tuic" => parse_tuic_link(rest, ctx)?,
        "anytls" => parse_anytls_link(rest, ctx)?,
        "socks" => parse_socks_link(rest, ctx)?,
        _ => return Err("存在不支持的节点协议".into()),
    };
    Ok(Some(YamlValue::Mapping(node)))
}

fn parse_canonical_nodes(content: &[u8], ctx: &mut Sanitizer) -> Result<Vec<YamlValue>, String> {
    let text = String::from_utf8_lossy(content);
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("订阅内容为空".into());
    }
    if trimmed.contains("proxies:") || trimmed.starts_with("Proxy:") || trimmed.starts_with("proxies:")
    {
        return parse_clash_yaml_nodes(trimmed, ctx);
    }
    if trimmed.starts_with("ssd://") {
        return Err("暂不支持 SSD 订阅脱敏".into());
    }
    if trimmed.starts_with('[')
        || trimmed.contains("[server_local]")
        || (trimmed.contains("[Proxy]") && !trimmed.contains("://"))
    {
        return Err("暂不支持该订阅格式的脱敏".into());
    }
    let direct_try = trimmed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    let candidates: Vec<String> = if direct_try
        .iter()
        .any(|line| line.to_ascii_lowercase().starts_with("vmess://") || line.contains("://"))
    {
        direct_try
    } else if let Some(decoded) = decode_base64_loose(
        &trimmed
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>(),
    ) {
        let decoded_text = String::from_utf8_lossy(&decoded).to_string();
        if decoded_text.contains("://") {
            decoded_text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    if candidates.is_empty() {
        return Err("无法识别订阅格式，已拒绝发送给后端".into());
    }
    let mut nodes = Vec::new();
    let mut failed = 0usize;
    for line in candidates {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            failed += 1;
            continue;
        }
        match link_to_clash_node(&line, ctx) {
            Ok(Some(node)) => nodes.push(node),
            Ok(None) => {}
            Err(_) => failed += 1,
        }
    }
    if nodes.is_empty() {
        return if failed > 0 {
            Err("订阅包含不支持的节点格式".into())
        } else {
            Err("未能解析出可脱敏的节点链接".into())
        };
    }
    Ok(nodes)
}

struct ResponseRestorer {
    map: MaskMap,
    callback_replacements: Vec<(String, String)>,
    userinfo: Option<String>,
    stats: RefCell<RestoreStats>,
}

impl ResponseRestorer {
    fn report(&self) -> RestoreReport {
        let stats = self.stats.borrow();
        RestoreReport {
            used: stats.used.clone(),
            callbacks: stats.callbacks,
            replaced_total: stats.replaced_total,
            verified: stats.verified,
        }
    }

    fn restore_text_body(&self, body: &[u8]) -> Result<Vec<u8>, String> {
        let text = std::str::from_utf8(body).map_err(|_| "后端响应不是有效的 UTF-8 文本".to_string())?;
        let trimmed = text.trim_start_matches('\u{feff}');
        if trimmed.trim().is_empty() {
            self.stats.borrow_mut().verified = true;
            return Ok(body.to_vec());
        }
        let mut restored = self.restore_core(trimmed)?;
        const URL_ENCODE_SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'_')
            .remove(b'.')
            .remove(b'~');
        let mut callback_hits = 0u32;
        for (fake_url, real_url) in &self.callback_replacements {
            if !fake_url.is_empty() && restored.contains(fake_url.as_str()) {
                callback_hits = callback_hits.saturating_add(
                    restored
                        .matches(fake_url.as_str())
                        .count()
                        .min(u32::MAX as usize) as u32,
                );
                restored = restored.replace(fake_url, real_url);
            }
            let encoded_fake = percent_encoding::utf8_percent_encode(fake_url, URL_ENCODE_SET).to_string();
            if restored.contains(encoded_fake.as_str()) {
                callback_hits = callback_hits.saturating_add(
                    restored
                        .matches(encoded_fake.as_str())
                        .count()
                        .min(u32::MAX as usize) as u32,
                );
                let encoded_real = percent_encoding::utf8_percent_encode(real_url, URL_ENCODE_SET).to_string();
                restored = restored.replace(&encoded_fake, &encoded_real);
            }
            let token = fake_url.rsplit('/').next().unwrap_or("");
            if token.len() >= 16
                && let Some(offset) = restored.find(token)
            {
                let (line, column) = line_col_of(&restored, offset);
                return Err(format!(
                    "还原后仍残留假回调凭证 {token}（第 {line} 行第 {column} 列）"
                ));
            }
        }
        if callback_hits > 0 {
            self.stats.borrow_mut().record_callbacks(callback_hits);
        }
        let marker = format!("{MASK_PLACEHOLDER_PREFIX}-{}", self.map.nonce);
        if let Some((token, offset)) = find_residual_marker(&restored, &marker) {
            let (line, column) = line_col_of(&restored, offset);
            return Err(format!(
                "还原后仍残留假值标记 {token}（第 {line} 行第 {column} 列）"
            ));
        }
        if !self.map.uuids.is_empty()
            && let Some((token, offset)) = find_residual_uuid(&restored, &self.map.uuids)
        {
            let (line, column) = line_col_of(&restored, offset);
            return Err(format!(
                "还原后仍残留假凭据 {token}（第 {line} 行第 {column} 列）"
            ));
        }
        self.stats.borrow_mut().verified = true;
        Ok(restored.into_bytes())
    }

    fn restore_core(&self, trimmed: &str) -> Result<String, String> {
        let looks_json = trimmed.starts_with('{') || trimmed.starts_with('[');
        if looks_json
            && let Ok(mut value) = serde_json::from_str::<JsonValue>(trimmed)
        {
            self.restore_json_value(&mut value);
            return serde_json::to_string(&value).map_err(|_| "还原 JSON 输出失败".to_string());
        }
        let looks_yaml = trimmed.lines().any(|line| {
            let l = line.trim_start();
            l.starts_with("proxies:") || l.starts_with("Proxy:") || l.starts_with("proxy-groups:") || l.starts_with("Proxy Group:")
        });
        if looks_yaml
            && let Ok(mut value) = serde_yaml::from_str::<YamlValue>(trimmed)
        {
            self.restore_yaml_value(&mut value);
            return serde_yaml::to_string(&value).map_err(|_| "还原 YAML 输出失败".to_string());
        }
        let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        if !trimmed.contains("://") && !trimmed.contains('\n') && compact.len() >= 16
            && let Some(decoded) = decode_base64_loose(&compact)
        {
            let decoded_text = String::from_utf8_lossy(&decoded).to_string();
            if decoded_text.contains("://") {
                let mut out_lines = Vec::new();
                for line in decoded_text.lines() {
                    out_lines.push(self.restore_line_any(line));
                }
                let restored_text = out_lines.join("\n");
                let encoded = base64_encode_standard(restored_text.as_bytes());
                return Ok(encoded);
            }
        }
        let mut out = Vec::new();
        let has_trailing_newline = trimmed.ends_with('\n');
        for line in trimmed.lines() {
            out.push(self.restore_line_any(line));
        }
        let mut joined = out.join("\n");
        if has_trailing_newline {
            joined.push('\n');
        }
        Ok(joined)
    }

    fn restore_yaml_value(&self, value: &mut YamlValue) {
        match value {
            YamlValue::String(text) => {
                *text = self.restore_line_text(text);
            }
            YamlValue::Number(_) => {}
            YamlValue::Sequence(items) => {
                for item in items {
                    self.restore_yaml_value(item);
                }
            }
            YamlValue::Mapping(map) => {
                for (key, child) in map.iter_mut() {
                    let norm = key.as_str().map(normalized_key).unwrap_or_default();
                    if is_port_key(&norm) {
                        match child {
                            YamlValue::Number(n) => {
                                if let Some(port) = n.as_u64().and_then(|v| u16::try_from(v).ok())
                                    && let Some(real) = self.map.ports.get(&port)
                                {
                                    self.stats.borrow_mut().record(&port.to_string());
                                    *n = serde_yaml::Number::from(*real);
                                }
                            }
                            YamlValue::String(s) => {
                                if let Ok(port) = s.trim().parse::<u16>()
                                    && let Some(real) = self.map.ports.get(&port)
                                {
                                    self.stats.borrow_mut().record(&port.to_string());
                                    *s = real.to_string();
                                } else {
                                    *s = self.restore_line_text(s);
                                }
                            }
                            _ => self.restore_yaml_value(child),
                        }
                    } else {
                        self.restore_yaml_value(child);
                    }
                }
            }
            _ => {}
        }
    }

    fn restore_json_value(&self, value: &mut JsonValue) {
        match value {
            JsonValue::String(text) => {
                *text = self.restore_line_text(text);
            }
            JsonValue::Array(items) => {
                for item in items {
                    self.restore_json_value(item);
                }
            }
            JsonValue::Object(map) => {
                for (key, child) in map.iter_mut() {
                    let norm = normalized_key(key);
                    if is_port_key(&norm) {
                        match child {
                            JsonValue::Number(n) => {
                                if let Some(port) = n.as_u64().and_then(|v| u16::try_from(v).ok())
                                    && let Some(real) = self.map.ports.get(&port)
                                {
                                    self.stats.borrow_mut().record(&port.to_string());
                                    *n = (*real).into();
                                }
                            }
                            JsonValue::String(s) => {
                                if let Ok(port) = s.trim().parse::<u16>()
                                    && let Some(real) = self.map.ports.get(&port)
                                {
                                    self.stats.borrow_mut().record(&port.to_string());
                                    *s = real.to_string();
                                } else {
                                    *s = self.restore_line_text(s);
                                }
                            }
                            _ => self.restore_json_value(child),
                        }
                    } else {
                        self.restore_json_value(child);
                    }
                }
            }
            _ => {}
        }
    }

    fn restore_line_any(&self, line: &str) -> String {
        let trimmed = line.trim();
        if let Some((scheme, rest)) = trimmed.split_once("://") {
            let lower = scheme.to_ascii_lowercase();
            match lower.as_str() {
                "vmess" => {
                    let (payload, suffix) = split_suffix(rest, &['?', '#']);
                    if let Some(decoded) = decode_base64_loose(payload.trim()) {
                        let text = String::from_utf8_lossy(&decoded).to_string();
                        if text.trim_start().starts_with('{') {
                            let restored_text = self.restore_decoded_json_text(&text);
                            let reencoded = base64_encode_standard(restored_text.as_bytes());
                            let mut out = format!("{scheme}://{reencoded}");
                            if let Some(suffix) = suffix {
                                out.push_str(&self.restore_line_text(suffix));
                            }
                            return out;
                        }
                    }
                    return self.restore_line_text(line);
                }
                "ssr" => {
                    if let Some(decoded) = decode_base64_loose(rest.trim()) {
                        let text = String::from_utf8_lossy(&decoded).to_string();
                        let restored = self.restore_ssr_text(&text);
                        return format!("{scheme}://{}", base64_encode_url_safe(restored.as_bytes()));
                    }
                    return self.restore_line_text(line);
                }
                "ss" => {
                    return self.restore_ss_line(scheme, rest);
                }
                _ => return self.restore_line_text(line),
            }
        }
        self.restore_line_text(line)
    }

    fn restore_decoded_json_text(&self, text: &str) -> String {
        if let Ok(mut value) = serde_json::from_str::<JsonValue>(text) {
            self.restore_json_value(&mut value);
            return serde_json::to_string(&value).unwrap_or_else(|_| text.to_string());
        }
        self.restore_line_text(text)
    }

    fn restore_ssr_text(&self, text: &str) -> String {
        let (main, query) = match text.split_once("/?") {
            Some((left, right)) => (left, Some(right)),
            None => (text, None),
        };
        let restored_main = self.restore_line_text(main);
        let Some(query) = query else {
            return restored_main;
        };
        let mut pairs = Vec::new();
        for pair in query.split('&') {
            let Some((k, v)) = pair.split_once('=') else { continue; };
            let lower = k.to_ascii_lowercase();
            let decoded_val = decode_base64_loose(v).map(|b| String::from_utf8_lossy(&b).to_string());
            let new_v = match decoded_val {
                Some(val)
                    if !val.is_empty()
                        && (val.contains(&format!("{MASK_PLACEHOLDER_PREFIX}-{}", self.map.nonce))
                            || val.contains(&self.map.nonce)) =>
                {
                    let restored = self.restore_line_text(&val);
                    if matches!(lower.as_str(), "remarks" | "obfsparam" | "protoparam" | "group") {
                        base64_encode_url_safe(restored.as_bytes())
                    } else {
                        restored
                    }
                }
                _ => v.to_string(),
            };
            pairs.push(format!("{k}={new_v}"));
        }
        format!("{restored_main}/?{}", pairs.join("&"))
    }

    fn restore_ss_line(&self, scheme: &str, rest: &str) -> String {
        let (before_fragment, fragment) = match rest.split_once('#') {
            Some((l, r)) => (l.to_string(), Some(r.to_string())),
            None => (rest.to_string(), None),
        };
        let (main, query) = match before_fragment.split_once('?') {
            Some((l, r)) => (l.to_string(), Some(r.to_string())),
            None => (before_fragment, None),
        };
        if let Some((left, right)) = main.rsplit_once('@') {
            let left_restored = if !left.contains(':') {
                if let Some(decoded) = decode_base64_loose(left) {
                    let text = String::from_utf8_lossy(&decoded).to_string();
                    if text.contains(':') {
                        let restored = self.restore_line_text(&text);
                        base64_encode_url_safe(restored.as_bytes())
                    } else {
                        self.restore_line_text(left)
                    }
                } else {
                    self.restore_line_text(left)
                }
            } else {
                self.restore_line_text(left)
            };
            let right_restored = self.restore_line_text(right);
            let mut out = format!("{scheme}://{left_restored}@{right_restored}");
            if let Some(query) = query {
                out.push('?');
                out.push_str(&self.restore_line_text(&query));
            }
            if let Some(fragment) = fragment {
                out.push('#');
                out.push_str(&self.restore_line_text(&fragment));
            }
            return out;
        }
        if let Some(decoded) = decode_base64_loose(main.trim()) {
            let text = String::from_utf8_lossy(&decoded).to_string();
            if text.contains('@') {
                let restored = self.restore_line_text(&text);
                let mut out = format!("{scheme}://{}", base64_encode_url_safe(restored.as_bytes()));
                if let Some(query) = query {
                    out.push('?');
                    out.push_str(&self.restore_line_text(&query));
                }
                if let Some(fragment) = fragment {
                    out.push('#');
                    out.push_str(&self.restore_line_text(&fragment));
                }
                return out;
            }
        }
        format!("{scheme}://{}", self.restore_line_text(rest))
    }

    fn restore_line_text(&self, line: &str) -> String {
        if !line.contains(self.map.nonce.as_str()) {
            return line.to_string();
        }
        let mut current = line.to_string();
        let mut stats_guard = self.stats.borrow_mut();
        let stats = &mut *stats_guard;
        if !self.map.host_ports.is_empty()
            && !self.map.host_prefix.is_empty()
            && current.contains(self.map.host_prefix.as_str())
        {
            let prefix = self.map.host_prefix.as_str();
            let bytes = current.as_bytes();
            let mut matched_ports: Vec<u16> = Vec::new();
            let mut search_from = 0usize;
            while let Some(rel) = current[search_from..].find(prefix) {
                let start = search_from + rel;
                let mut end = start + prefix.len();
                while end < bytes.len() {
                    let byte = bytes[end];
                    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.') {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if let Some(fake_ports) = self.map.host_port_map.get(&current[start..end]) {
                    for &fake_port in fake_ports {
                        if !matched_ports.contains(&fake_port) {
                            matched_ports.push(fake_port);
                        }
                    }
                }
                search_from = end.max(start + prefix.len());
            }
            for fake_port in matched_ports {
                if let Some(real_port) = self.map.ports.get(&fake_port) {
                    let fake_port_text = fake_port.to_string();
                    let hits = boundary_count(&current, &fake_port_text, true);
                    for _ in 0..hits {
                        stats.record(&fake_port_text);
                    }
                    current = replace_standalone_number(&current, fake_port, *real_port);
                }
            }
        }
        let mut out = replace_marker_tokens(
            &current,
            &self.map.strings,
            &self.map.candidate_placeholders,
            &self.map.nonce,
            stats,
        );
        out = replace_uuid_tokens(&out, &self.map.uuids, stats);
        out
    }
}

fn replace_standalone_number(input: &str, from: u16, to: u16) -> String {
    let needle = from.to_string();
    let replacement = to.to_string();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel) = input[pos..].find(&needle) {
        let start = pos + rel;
        let end = start + needle.len();
        let prev_ok = start == 0 || !bytes[start - 1].is_ascii_digit();
        let next_ok = end >= bytes.len() || !bytes[end].is_ascii_digit();
        if prev_ok && next_ok {
            out.push_str(&input[pos..start]);
            out.push_str(&replacement);
            pos = end;
        } else {
            out.push_str(&input[pos..end]);
            pos = end;
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn replace_marker_tokens(
    input: &str,
    map: &HashMap<String, String>,
    aliases: &HashMap<String, String>,
    nonce: &str,
    stats: &mut RestoreStats,
) -> String {
    if map.is_empty() {
        return input.to_string();
    }
    let needle = format!("{MASK_PLACEHOLDER_PREFIX}-{nonce}-");
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel) = input[pos..].find(&needle) {
        let start = pos + rel;
        out.push_str(&input[pos..start]);
        let bytes = input.as_bytes();
        let mut end = start + needle.len();
        while end < bytes.len() {
            let b = bytes[end];
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                end += 1;
            } else {
                break;
            }
        }
        let mut matched = false;
        while end > start + needle.len() {
            let candidate = &input[start..end];
            if let Some(real) = map.get(candidate) {
                out.push_str(real);
                let placeholder = aliases
                    .get(candidate)
                    .map(String::as_str)
                    .unwrap_or(candidate);
                stats.record(placeholder);
                pos = end;
                matched = true;
                break;
            }
            end -= 1;
        }
        if !matched {
            out.push_str(&needle);
            pos = start + needle.len();
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn replace_uuid_tokens(
    input: &str,
    map: &HashMap<String, String>,
    stats: &mut RestoreStats,
) -> String {
    if map.is_empty() {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel) = input[pos..].find(UUID_MARKER_PREFIX) {
        let start = pos + rel;
        out.push_str(&input[pos..start]);
        if start + 36 <= input.len() && input.is_char_boundary(start + 36) {
            let candidate = &input[start..start + 36];
            let shape_ok = candidate.as_bytes().iter().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    *b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            });
            if shape_ok
                && let Some(real) = map.get(candidate)
            {
                out.push_str(real);
                stats.record(candidate);
                pos = start + 36;
                continue;
            }
        }
        out.push_str(UUID_MARKER_PREFIX);
        pos = start + UUID_MARKER_PREFIX.len();
    }
    out.push_str(&input[pos..]);
    out
}

fn line_col_of(text: &str, byte_idx: usize) -> (usize, usize) {
    let idx = byte_idx.min(text.len());
    let before = &text[..idx];
    let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
    let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let column = text[line_start..idx].chars().count() + 1;
    (line, column)
}

fn find_residual_marker(text: &str, needle: &str) -> Option<(String, usize)> {
    if needle.is_empty() {
        return None;
    }
    let start = text.find(needle)?;
    let bytes = text.as_bytes();
    let mut end = start + needle.len();
    while end < bytes.len()
        && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'-' | b'_' | b'.'))
    {
        end += 1;
    }
    Some((text[start..end].to_string(), start))
}

fn find_residual_uuid(
    text: &str,
    uuids: &HashMap<String, String>,
) -> Option<(String, usize)> {
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find(UUID_MARKER_PREFIX) {
        let start = search_from + rel;
        if start + 36 <= text.len() && text.is_char_boundary(start + 36) {
            let candidate = &text[start..start + 36];
            let shape_ok = candidate.as_bytes().iter().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    *b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            });
            if shape_ok && uuids.contains_key(candidate) {
                return Some((candidate.to_string(), start));
            }
        }
        search_from = start + UUID_MARKER_PREFIX.len();
    }
    None
}

fn base64_encode_with(input: &[u8], table: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(table[((n >> 18) & 63) as usize] as char);
        out.push(table[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(table[((n >> 6) & 63) as usize] as char);
        } else if pad {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(table[(n & 63) as usize] as char);
        } else if pad {
            out.push('=');
        }
    }
    out
}

fn base64_encode_standard(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    base64_encode_with(input, TABLE, true)
}

fn base64_encode_url_safe(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    base64_encode_with(input, TABLE, false)
}

pub struct MaskedRequest {
    service: Arc<NodeMaskService>,
    task_id: u64,
    forward_query_raw: String,
    restorer: Option<ResponseRestorer>,
    tokens: Vec<String>,
    finished: bool,
}

impl MaskedRequest {
    pub fn forward_query_raw(&self) -> &str {
        &self.forward_query_raw
    }

    pub fn mark_dispatching(&self) {
        self.service.tracker.stage(
            self.task_id,
            "dispatch",
            "等待后端转换",
            75,
            Some("假订阅已交给后端，等待转换结果".into()),
        );
    }

    pub fn mark_backend(&self, backend_name: &str) {
        self.service.tracker.set_backend(self.task_id, backend_name);
    }

    pub fn restore_response(&mut self, response: &mut CachedResponse) -> Result<(), String> {
        let restorer = self
            .restorer
            .as_ref()
            .ok_or_else(|| "脱敏还原上下文缺失".to_string())?;
        self.service.tracker.stage(
            self.task_id,
            "restore",
            "还原真实节点",
            90,
            Some("正在按目标格式还原响应".into()),
        );
        if (200..300).contains(&response.status) && !response.body.is_empty() {
            match restorer.restore_text_body(&response.body) {
                Ok(restored) => response.body = restored.into(),
                Err(err) => {
                    let report = restorer.report();
                    self.service.tracker.apply_restore_report(self.task_id, &report);
                    return Err(err);
                }
            }
        }
        let report = restorer.report();
        self.service.tracker.apply_restore_report(self.task_id, &report);
        response
            .headers
            .retain(|(k, _)| !k.eq_ignore_ascii_case("subscription-userinfo"));
        if let Some(userinfo) = &restorer.userinfo {
            response
                .headers
                .push(("subscription-userinfo".into(), userinfo.clone()));
        }
        response
            .headers
            .retain(|(k, _)| !k.eq_ignore_ascii_case("x-subgate-node-mask"));
        response
            .headers
            .push(("x-subgate-node-mask".into(), "applied".into()));
        Ok(())
    }

    pub fn finish_success(mut self) {
        self.cleanup_tokens();
        let _ = self
            .service
            .tracker
            .finish_success(self.task_id);
        self.finished = true;
    }

    pub fn finish_failure(mut self, reason: &str) {
        self.cleanup_tokens();
        let _ = self.service.tracker.finish_failure(self.task_id, reason);
        self.finished = true;
    }

    fn cleanup_tokens(&self) {
        self.service.store.remove_tokens(&self.tokens);
    }
}

impl Drop for MaskedRequest {
    fn drop(&mut self) {
        if !self.tokens.is_empty() {
            self.cleanup_tokens();
        }
        if !self.finished {
            let _ = self
                .service
                .tracker
                .finish_failure(self.task_id, "请求中断，假订阅已清理");
        }
    }
}

#[derive(Clone)]
struct SourceSpec {
    tag_prefix: String,
    source: String,
}

fn parse_url_sources(query_raw: &str) -> Result<Vec<SourceSpec>, MaskedRequestError> {
    let mut specs = Vec::new();
    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        if !key.eq_ignore_ascii_case("url") {
            continue;
        }
        let decoded = decode_source_query_value(&value);
        for part in decoded.split('|').map(str::trim).filter(|part| !part.is_empty()) {
            let (tag_prefix, source) = if let Some(rest) = part.strip_prefix("tag:") {
                if let Some((group, link)) = rest.split_once(',') {
                    (format!("tag:{group},"), link.trim().to_string())
                } else {
                    (String::new(), part.to_string())
                }
            } else {
                (String::new(), part.to_string())
            };
            if source.is_empty() {
                continue;
            }
            specs.push(SourceSpec { tag_prefix, source });
        }
    }
    if specs.is_empty() {
        return Err(MaskedRequestError::bad_request("节点脱敏模式缺少可用的 url 订阅来源"));
    }
    Ok(specs)
}

struct PrepareTaskGuard {
    service: Arc<NodeMaskService>,
    task_id: u64,
    armed: bool,
}

impl Drop for PrepareTaskGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self
                .service
                .tracker
                .finish_failure(self.task_id, "请求中断，假订阅已清理");
        }
    }
}

type MaskSourceFetch = Result<(Vec<u8>, Option<String>), MaskedRequestError>;

async fn fetch_mask_source(
    idx: usize,
    spec: &SourceSpec,
    user_agent: Option<axum::http::HeaderValue>,
    forward_depth: u32,
    outbound: OutboundClient,
) -> MaskSourceFetch {
    if crate::net_guard::is_direct_link_scheme(&spec.source) {
        return Ok((spec.source.as_bytes().to_vec(), None));
    }
    if spec
        .source
        .as_bytes()
        .get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"data:"))
    {
        let decoded = decode_data_uri(&spec.source).map_err(MaskedRequestError::bad_request)?;
        return Ok((decoded, None));
    }
    let url =
        Url::parse(&spec.source).map_err(|_| MaskedRequestError::bad_request("订阅链接格式无效"))?;
    outbound
        .validate_url(&url)
        .map_err(|err| MaskedRequestError::bad_request(err.message()))?;
    outbound
        .check_resolved(&url)
        .await
        .map_err(|err| MaskedRequestError::bad_request(err.message()))?;
    let mut req = outbound
        .get(&url)
        .map_err(|err| MaskedRequestError::bad_request(err.message()))?;
    if let Some(ua) = user_agent {
        req = req.header("user-agent", ua);
    }
    req = req
        .timeout(FETCH_TIMEOUT)
        .header("accept", "*/*")
        .header(
            crate::short_links::SUBGATE_DEPTH_HEADER,
            forward_depth.to_string(),
        );
    let resp = req
        .send()
        .await
        .map_err(|_| MaskedRequestError::upstream(format!("拉取原订阅失败（来源 {}）", idx + 1)))?;
    if !resp.status().is_success() {
        return Err(MaskedRequestError::upstream(format!(
            "原订阅返回异常状态（来源 {}）",
            idx + 1
        )));
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_SOURCE_BYTES
    {
        return Err(MaskedRequestError::upstream("原订阅超过最大体积限制"));
    }
    let userinfo = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let bytes = resp
        .bytes()
        .await
        .map_err(|_| MaskedRequestError::upstream(format!("读取原订阅失败（来源 {}）", idx + 1)))?;
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(MaskedRequestError::upstream("原订阅超过最大体积限制"));
    }
    Ok((bytes.to_vec(), userinfo))
}

pub async fn prepare_masked_request(
    state: &AppState,
    query_raw: &str,
    headers: &HeaderMap,
    short_code: Option<&str>,
) -> Result<MaskedRequest, MaskedRequestError> {
    let settings = state.get_settings();
    let base_url = settings.node_mask_public_base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        return Err(MaskedRequestError::config("节点脱敏模式尚未配置后端可访问的公开基础地址"));
    }
    let parsed_base = Url::parse(&base_url).map_err(|_| MaskedRequestError::config("节点脱敏公开基础地址格式无效"))?;
    if !matches!(parsed_base.scheme(), "http" | "https") || parsed_base.host_str().is_none() {
        return Err(MaskedRequestError::config("节点脱敏公开基础地址格式无效"));
    }
    validate_mask_request_query(query_raw).map_err(MaskedRequestError::bad_request)?;
    let specs = parse_url_sources(query_raw)?;
    let target = url::form_urlencoded::parse(query_raw.as_bytes())
        .find(|(k, _)| k.eq_ignore_ascii_case("target"))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default();
    let service = state.node_mask.clone();
    let task_id = service.tracker.begin(&target, short_code);
    let mut task_guard = PrepareTaskGuard {
        service: Arc::clone(&service),
        task_id,
        armed: true,
    };
    service.tracker.stage(task_id, "fetch", "拉取原订阅", 20, Some(format!("共 {} 个订阅来源", specs.len())));
    service.tracker.set_source_count(task_id, specs.len());

    let user_agent = upstream_user_agent(headers);
    let forward_depth = crate::short_links::request_forward_depth(headers).saturating_add(1);
    let outbound = state.outbound.clone();
    let fetched: Vec<MaskSourceFetch> = if specs.len() <= 1 {
        let mut results = Vec::with_capacity(specs.len());
        for (idx, spec) in specs.iter().enumerate() {
            results.push(
                fetch_mask_source(idx, spec, user_agent.clone(), forward_depth, outbound.clone())
                    .await,
            );
        }
        results
    } else {
        let mut set = tokio::task::JoinSet::new();
        for (idx, spec) in specs.iter().enumerate() {
            let spec = spec.clone();
            let ua = user_agent.clone();
            let outbound = outbound.clone();
            set.spawn(async move {
                (idx, fetch_mask_source(idx, &spec, ua, forward_depth, outbound).await)
            });
        }
        let mut slots: Vec<Option<MaskSourceFetch>> =
            (0..specs.len()).map(|_| None).collect();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok((idx, result)) => slots[idx] = Some(result),
                Err(_) => {
                    let msg = "拉取原订阅任务失败";
                    let _ = service.tracker.finish_failure(task_id, msg);
                    return Err(MaskedRequestError::upstream(msg));
                }
            }
        }
        slots
            .into_iter()
            .map(|slot| slot.unwrap_or_else(|| Err(MaskedRequestError::upstream("拉取原订阅失败"))))
            .collect()
    };

    let mut sanitizer = Sanitizer::new();
    let mut fake_sources: Vec<Vec<YamlValue>> = Vec::new();
    let mut first_userinfo: Option<String> = None;
    for (idx, result) in fetched.into_iter().enumerate() {
        let (content, userinfo) = match result {
            Ok(value) => value,
            Err(err) => {
                let _ = service.tracker.finish_failure(task_id, &err.message);
                return Err(err);
            }
        };
        if first_userinfo.is_none() && userinfo.is_some() {
            first_userinfo = userinfo;
        }
        service
            .tracker
            .stage(task_id, "sanitize", "解析并脱敏节点", 45, Some(format!("正在处理来源 {}", idx + 1)));
        let nodes = parse_canonical_nodes(&content, &mut sanitizer).map_err(|msg| {
            let _ = service.tracker.finish_failure(task_id, &msg);
            MaskedRequestError::bad_request(msg)
        })?;
        if nodes.is_empty() {
            let msg = "来源未生成可脱敏的节点";
            let _ = service.tracker.finish_failure(task_id, msg);
            return Err(MaskedRequestError::bad_request(msg));
        }
        fake_sources.push(nodes);
    }
    let (_node_count, map) = sanitizer.finish_map().map_err(|msg| {
        let _ = service.tracker.finish_failure(task_id, &msg);
        MaskedRequestError::bad_request(msg)
    })?;
    service.tracker.stage(task_id, "store", "生成假订阅与回调", 60, Some("已生成假订阅与回调".into()));

    let mut fake_bodies: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut total_fake_bytes = 0usize;
    for (idx, nodes) in fake_sources.into_iter().enumerate() {
        let fake_body = serialize_canonical_nodes(nodes, &map).map_err(|msg| {
            let _ = service.tracker.finish_failure(task_id, &msg);
            MaskedRequestError::upstream(msg)
        })?;
        if fake_body.is_empty() {
            let msg = "来源未生成假订阅内容";
            let _ = service.tracker.finish_failure(task_id, msg);
            return Err(MaskedRequestError::upstream(msg));
        }
        if fake_body.len() > MAX_TOTAL_FAKE_BYTES
            || total_fake_bytes.saturating_add(fake_body.len()) > MAX_TOTAL_FAKE_BYTES
        {
            let msg = "订阅节点过多或体积过大";
            let _ = service.tracker.finish_failure(task_id, msg);
            return Err(MaskedRequestError::bad_request(msg));
        }
        total_fake_bytes = total_fake_bytes.saturating_add(fake_body.len());
        fake_bodies.push((idx, fake_body));
    }
    let (details, summary) = build_details(&map, &fake_bodies);
    service.tracker.set_details(task_id, details, summary);

    let mut callback_replacements = Vec::new();
    let mut tokens = Vec::new();
    let mut fake_parts = Vec::new();
    for ((idx, body), spec) in fake_bodies.into_iter().zip(specs.iter()) {
        let _ = idx;
        let (token, _body) = service
            .store
            .create(body, "text/plain; charset=utf-8")
            .map_err(|msg| {
                for token in &tokens {
                    service.store.remove_tokens(std::slice::from_ref(token));
                }
                let _ = service.tracker.finish_failure(task_id, &msg);
                MaskedRequestError::upstream(msg)
            })?;
        let callback_url = format!("{base_url}{MASK_CALLBACK_PREFIX}{token}");
        callback_replacements.push((callback_url.clone(), spec.source.clone()));
        tokens.push(token);
        fake_parts.push(format!("{}{}", spec.tag_prefix, callback_url));
    }
    let rewritten_url_value = fake_parts.join("|");
    let mut serializer = url::form_urlencoded::Serializer::new(String::with_capacity(query_raw.len() + 64));
    let mut replaced = false;
    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        if key.eq_ignore_ascii_case("url") {
            if !replaced {
                serializer.append_pair(&key, &rewritten_url_value);
                replaced = true;
            }
        } else {
            serializer.append_pair(&key, &value);
        }
    }
    let forward_query_raw = serializer.finish();
    task_guard.armed = false;
    Ok(MaskedRequest {
        service,
        task_id,
        forward_query_raw,
        restorer: Some(ResponseRestorer {
            map,
            callback_replacements,
            userinfo: first_userinfo,
            stats: RefCell::new(RestoreStats::default()),
        }),
        tokens,
        finished: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_component(raw: &str) -> String {
        percent_encoding::utf8_percent_encode(raw, percent_encoding::NON_ALPHANUMERIC).to_string()
    }

    fn canonical_yaml_from_content(content: &[u8]) -> (String, usize, MaskMap) {
        let mut sanitizer = Sanitizer::new();
        let nodes = parse_canonical_nodes(content, &mut sanitizer).unwrap();
        let (count, map) = sanitizer.finish_map().unwrap();
        let body = serialize_canonical_nodes(nodes, &map).unwrap();
        (String::from_utf8(body).unwrap(), count, map)
    }

    #[test]
    fn clash_nodes_are_masked_and_restored() {
        let real = r#"proxies:
  - name: HK 01
    type: ss
    server: real.example.com
    port: 443
    cipher: aes-256-gcm
    password: real-secret-pass
    sni: tls.real.example.com
    ws-opts:
      path: /secret-ws
      headers:
        Host: cdn.real.example.com
"#;
        let (fake_text, count, map) = canonical_yaml_from_content(real.as_bytes());
        assert_eq!(count, 1);
        assert!(fake_text.starts_with("proxies:"));
        assert!(!fake_text.contains("real.example.com"));
        assert!(!fake_text.contains("real-secret-pass"));
        assert!(!fake_text.contains("secret-ws"));
        assert!(fake_text.contains("HK 01"));
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: Some("upload=1; download=2; total=3".into()),
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("real.example.com"));
        assert!(restored_text.contains("443"));
        assert!(restored_text.contains("real-secret-pass"));
        assert!(restored_text.contains("tls.real.example.com"));
        assert!(restored_text.contains("/secret-ws"));
        assert!(restored_text.contains("cdn.real.example.com"));
    }

    #[test]
    fn vmess_and_trojan_links_are_emitted_as_canonical_clash_yaml() {
        let vmess_json = json!({
            "v": "2", "ps": "JP", "add": "jp.real.test", "port": "443",
            "id": "11111111-2222-3333-4444-555555555555", "aid": "0", "scy": "auto",
            "net": "ws", "type": "none", "host": "ws.real.test", "path": "/v2", "tls": "tls"
        });
        let vmess = format!("vmess://{}", base64_encode_standard(vmess_json.to_string().as_bytes()));
        let trojan = "trojan://real-pass@jp.example.net:443?sni=sni.example.net&type=ws&path=%2Ftr#JP";
        let content = format!("{vmess}\n{trojan}");
        let (fake_text, count, map) = canonical_yaml_from_content(content.as_bytes());
        assert_eq!(count, 2);
        assert!(fake_text.contains("proxies:"));
        assert!(fake_text.contains("type: vmess"));
        assert!(fake_text.contains("type: trojan"));
        assert!(fake_text.contains("name: JP"));
        assert!(!fake_text.contains("jp.real.test"));
        assert!(!fake_text.contains("real-pass"));
        assert!(!fake_text.contains("jp.example.net"));
        assert!(!fake_text.contains("sni.example.net"));
        assert!(!fake_text.contains("ws.real.test"));
        assert!(!fake_text.contains("/v2"));
        assert!(!fake_text.contains("11111111-2222-3333-4444-555555555555"));
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("jp.real.test"));
        assert!(restored_text.contains("jp.example.net"));
        assert!(restored_text.contains("real-pass"));
        assert!(restored_text.contains("sni.example.net"));
        assert!(restored_text.contains("/tr"));
        assert!(restored_text.contains("/v2"));
        assert!(restored_text.contains("ws.real.test"));
        assert!(restored_text.contains("11111111-2222-3333-4444-555555555555"));
    }

    #[test]
    fn canonical_yaml_scrubs_ss_plugin_options() {
        let v2ray_creds = base64_encode_url_safe(b"aes-256-gcm:real-ss-pass");
        let obfs_creds = base64_encode_url_safe(b"aes-128-gcm:obfs-pass");
        let v2ray_plugin = encode_component(
            "v2ray-plugin;mode=websocket;host=cdn.real.test;path=/plugin-secret;tls",
        );
        let obfs_plugin = encode_component("obfs-local;obfs=http;obfs-host=obfs.real.test");
        let content = format!(
            "ss://{v2ray_creds}@ss.real.test:8443?plugin={v2ray_plugin}#SS V2Ray\nss://{obfs_creds}@obfs.real.test:9443?plugin={obfs_plugin}#SS Obfs"
        );
        let (fake_text, count, map) = canonical_yaml_from_content(content.as_bytes());
        assert_eq!(count, 2);
        assert!(fake_text.contains("plugin: v2ray-plugin"));
        assert!(fake_text.contains("plugin: obfs"));
        assert!(!fake_text.contains("cdn.real.test"));
        assert!(!fake_text.contains("plugin-secret"));
        assert!(!fake_text.contains("obfs.real.test"));
        assert!(!fake_text.contains("real-ss-pass"));
        assert!(!fake_text.contains("obfs-pass"));
        assert!(!fake_text.contains("ss.real.test"));
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("cdn.real.test"));
        assert!(restored_text.contains("/plugin-secret"));
        assert!(restored_text.contains("obfs.real.test"));
        assert!(restored_text.contains("real-ss-pass"));
        assert!(restored_text.contains("ss.real.test"));
    }

    #[test]
    fn vmess_suffix_is_dropped_and_fragment_name_is_scrubbed() {
        let vmess_json = json!({
            "v": "2", "add": "vm.real.test", "port": "443",
            "id": "11111111-2222-3333-4444-555555555555", "aid": "0", "scy": "auto",
            "net": "ws", "type": "none", "host": "ws.real.test", "path": "/secret-v2",
            "tls": "tls", "sni": "sni.real.test"
        });
        let vmess = format!("vmess://{}", base64_encode_standard(vmess_json.to_string().as_bytes()));
        let query_secret = ["query", "secret", "value"].join("-");
        let link = format!("{vmess}?token={query_secret}#frag-name%20vm.real.test%20/secret-v2");
        let (fake_text, count, map) = canonical_yaml_from_content(link.as_bytes());
        assert_eq!(count, 1);
        assert!(fake_text.contains("frag-name"));
        assert!(!fake_text.contains("query-secret-value"));
        assert!(!fake_text.contains("vm.real.test"));
        assert!(!fake_text.contains("ws.real.test"));
        assert!(!fake_text.contains("secret-v2"));
        assert!(!fake_text.contains("sni.real.test"));
        assert!(!fake_text.contains("11111111-2222-3333-4444-555555555555"));
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("frag-name"));
        assert!(restored_text.contains("vm.real.test"));
        assert!(restored_text.contains("secret-v2"));
        assert!(!restored_text.contains("query-secret-value"));
    }

    #[test]
    fn clash_node_names_scrub_host_path_and_port() {
        let real = r#"proxies:
  - name: "HK jp.real.test:8443 /v2"
    type: ss
    server: jp.real.test
    port: 8443
    cipher: aes-256-gcm
    password: real-pass
    ws-opts:
      path: /v2
"#;
        let (fake_text, count, map) = canonical_yaml_from_content(real.as_bytes());
        assert_eq!(count, 1);
        assert!(fake_text.contains("HK"));
        assert!(!fake_text.contains("jp.real.test"));
        assert!(!fake_text.contains(":8443"));
        assert!(!fake_text.contains("/v2"));
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("jp.real.test"));
        assert!(restored_text.contains(":8443"));
        assert!(restored_text.contains("/v2"));
    }

    #[test]
    fn canonical_link_protocols_are_parsed_and_sanitized() {
        let ssr_pass = base64_encode_url_safe(b"ssr-pass-secret");
        let ssr_rem = base64_encode_url_safe(b"SSR Node");
        let ssr_obfs = base64_encode_url_safe(b"ssr-obfs.real.test");
        let ssr_raw = format!("ssr.real.test:443:auth_aes128_md5:aes-256-cfb:http_simple:{ssr_pass}/?remarks={ssr_rem}&obfsparam={ssr_obfs}");
        let ssr_link = format!("ssr://{}", base64_encode_url_safe(ssr_raw.as_bytes()));
        let socks_link = format!(
            "socks://{}#SOCKS",
            base64_encode_standard(b"socksuser:sockspass@so.real.test:1080")
        );
        let content = format!(
            "hysteria2://hy2-secret@hy2.real.test:8443?sni=hy2-sni.real.test&obfs=salamander&obfs-password=hy2-obfs-secret\nanytls://any-secret@any.real.test:9443?sni=any-sni.real.test&insecure=1#ANY\nvless://11111111-2222-3333-4444-555555555555@vless.real.test:443?security=reality&sni=vless-sni.real.test&pbk=vless-pbk-secret&sid=abcd&type=grpc&serviceName=grpc-secret&flow=xtls-rprx-vision#VLESS\ntuic://11111111-2222-3333-4444-555555555555:tuic-pass-secret@tuic.real.test:8443?sni=tuic-sni.real.test&alpn=h3&congestion_control=bbr#TUIC\n{ssr_link}\n{socks_link}"
        );
        let (fake_text, count, map) = canonical_yaml_from_content(content.as_bytes());
        assert_eq!(count, 6);
        for expected in ["type: hysteria2", "type: anytls", "type: vless", "type: tuic", "type: ssr", "type: socks5"] {
            assert!(fake_text.contains(expected), "missing {expected} in {fake_text}");
        }
        for secret in [
            "hy2-secret",
            "hy2.real.test",
            "hy2-sni.real.test",
            "hy2-obfs-secret",
            "any-secret",
            "any.real.test",
            "vless-pbk-secret",
            "grpc-secret",
            "vless.real.test",
            "tuic-pass-secret",
            "tuic.real.test",
            "ssr-pass-secret",
            "ssr.real.test",
            "ssr-obfs.real.test",
            "socksuser",
            "sockspass",
            "so.real.test",
        ] {
            assert!(!fake_text.contains(secret), "leaked {secret} in {fake_text}");
        }
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        for original in ["hy2-obfs-secret", "vless-pbk-secret", "tuic-pass-secret", "ssr-pass-secret", "sockspass", "so.real.test"] {
            assert!(restored_text.contains(original), "missing restored {original}");
        }
    }

    #[test]
    fn marker_and_uuid_and_port_restoration_work_together() {
        let mut sanitizer = Sanitizer::new();
        let host = sanitizer.fake_host("node.real.test");
        let port = sanitizer.fake_port(443);
        let pass = sanitizer.fake_generic("pass@real");
        let uuid_real = "11111111-2222-3333-4444-555555555555";
        let uuid_fake = sanitizer.fake_uuid(uuid_real);
        sanitizer.record_node(Some(&host), Some(port)).unwrap();
        let (_, map) = sanitizer.finish_map().unwrap();
        let restorer = ResponseRestorer { map, callback_replacements: Vec::new(), userinfo: None, stats: RefCell::new(RestoreStats::default()) };
        let line = format!("trojan://{pass}@{host}:{port}?sni={host}#SG");
        let restored = restorer.restore_line_text(&line);
        assert!(restored.contains("node.real.test"));
        assert!(restored.contains(":443"));
        assert!(restored.contains("pass@real"));
        let json_line = format!(r#"{{"id":"{uuid_fake}","port":{port},"add":"{host}"}}"#);
        let restored_json = restorer.restore_line_text(&json_line);
        assert!(restored_json.contains(uuid_real));
        assert!(restored_json.contains("443"));
        assert!(restored_json.contains("node.real.test"));
        let report = restorer.report();
        assert!(report.replaced_total >= 5);
        assert_eq!(restorer.map.details.len(), 4);
        for detail in &restorer.map.details {
            let count = report.used.get(&detail.placeholder).copied().unwrap_or(0);
            assert!(
                count > 0,
                "missing restore count for {} ({})",
                detail.placeholder,
                detail.kind
            );
        }
    }

    #[test]
    fn token_store_lifecycle_and_task_tracker() {
        let service = NodeMaskService::new();
        let (token, _) = service.store.create(b"proxies: []".to_vec(), "text/plain").unwrap();
        let (first, _) = service.get_callback(&token).unwrap();
        let (second, _) = service.get_callback(&token).unwrap();
        assert_eq!(first.as_ref(), second.as_ref());
        service.store.remove_tokens(std::slice::from_ref(&token));
        assert!(service.get_callback(&token).is_none());

        let task_id = service.tracker.begin("clash", Some("abc"));
        service.tracker.stage(task_id, "fetch", "拉取原订阅", 20, None);
        assert!(service.tracker.finish_success(task_id));
        let status = service.status_json(&RuntimeSettings::default());
        assert!(status["stats"].get("nodesMasked").is_none());
        assert!(status["recent"].as_array().unwrap().iter().any(|t| t["status"] == "success"));
    }

    #[test]
    fn fork_protocol_fields_are_masked_and_restored() {
        let real_yaml = concat!(
            "proxies:\n",
            "  - name: Fork vless reality\n",
            "    type: vless\n",
            "    server: vless-fork.origin-host.example\n",
            "    port: 443\n",
            "    uuid: 22222222-3333-4444-8555-666666666666\n",
            "    network: tcp\n",
            "    tls: true\n",
            "    flow: xtls-rprx-vision\n",
            "    servername: vless-sni.origin-host.example\n",
            "    reality-opts:\n",
            "      public-key: reality-pubkey-real-991\n",
            "      short-id: ab12cd34ef56\n",
            "    client-fingerprint: chrome\n",
            "  - name: Fork hysteria2\n",
            "    type: hysteria2\n",
            "    server: hy2-fork.origin-host.example\n",
            "    port: 8443\n",
            "    password: hy2-cred-real-991\n",
            "    sni: hy2-sni.origin-host.example\n",
            "    obfs: salamander\n",
            "    obfs-password: obfs-cred-real-991\n",
            "  - name: Fork anytls\n",
            "    type: anytls\n",
            "    server: anytls-fork.origin-host.example\n",
            "    port: 443\n",
            "    password: anytls-cred-real-991\n",
            "    sni: anytls-sni.origin-host.example\n",
            "  - name: Fork tuic\n",
            "    type: tuic\n",
            "    server: tuic-fork.origin-host.example\n",
            "    port: 10443\n",
            "    uuid: 33333333-4444-5555-8666-777777777777\n",
            "    password: tuic-cred-real-991\n",
            "    sni: tuic-sni.origin-host.example\n",
            "  - name: Fork mieru\n",
            "    type: mieru\n",
            "    server: mieru-fork.origin-host.example\n",
            "    port: 9090\n",
            "    username: mieru-user-real-991\n",
            "    password: mieru-cred-real-991\n",
            "    transport: TCP\n",
            "    multiplexing: MULTIPLEXING_LOW\n",
        );
        let (fake_text, count, map) = canonical_yaml_from_content(real_yaml.as_bytes());
        assert_eq!(count, 5);
        assert!(fake_text.contains(".invalid"));
        assert!(fake_text.contains("sgm"));
        let secrets = [
            "vless-fork.origin-host.example",
            "vless-sni.origin-host.example",
            "22222222-3333-4444-8555-666666666666",
            "reality-pubkey-real-991",
            "ab12cd34ef56",
            "hy2-fork.origin-host.example",
            "hy2-sni.origin-host.example",
            "hy2-cred-real-991",
            "obfs-cred-real-991",
            "anytls-fork.origin-host.example",
            "anytls-sni.origin-host.example",
            "anytls-cred-real-991",
            "tuic-fork.origin-host.example",
            "tuic-sni.origin-host.example",
            "33333333-4444-5555-8666-777777777777",
            "tuic-cred-real-991",
            "mieru-fork.origin-host.example",
            "mieru-user-real-991",
            "mieru-cred-real-991",
        ];
        for secret in secrets {
            assert!(!fake_text.contains(secret), "leaked {secret} in fake YAML");
        }
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        for secret in secrets {
            assert!(restored_text.contains(secret), "missing restored {secret}");
        }
        assert!(!restored_text.contains(".invalid"));
        assert!(!restored_text.contains("sgm"));
        assert!(restorer.report().verified);
    }

    #[test]
    fn singbox_json_response_restores_masked_fields() {
        let real_host = "node.singbox.test";
        let real_sni = "edge.singbox.test";
        let real_uuid = "11111111-2222-3333-4444-555555555555";
        let real_cred = "singbox-cred-real-991";
        let real_path = "/ws-singbox";
        let real_pub = "singbox-pubkey-real-991";
        let real_short = "a1b2c3d4";
        let mut sanitizer = Sanitizer::new();
        let host = sanitizer.fake_host(real_host);
        let sni = sanitizer.fake_host(real_sni);
        let port = sanitizer.fake_port(8443);
        let uuid = sanitizer.fake_uuid(real_uuid);
        let cred = sanitizer.fake_generic(real_cred);
        let path = sanitizer.fake_path(real_path);
        let public_key = sanitizer.fake_generic(real_pub);
        let short_id = sanitizer.fake_generic(real_short);
        sanitizer.record_node(Some(&host), Some(port)).unwrap();
        let (_, map) = sanitizer.finish_map().unwrap();
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let fake_json = json!({
            "outbounds": [{
                "type": "vless",
                "server": host,
                "server_port": port,
                "uuid": uuid,
                "tls": {
                    "enabled": true,
                    "server_name": sni,
                    "reality": {
                        "enabled": true,
                        "public_key": public_key,
                        "short_id": short_id,
                    },
                },
                "transport": { "type": "ws", "path": path },
                "password": cred,
                "tag": "proxy",
            }],
        })
        .to_string();
        assert!(!fake_json.contains(real_host));
        assert!(!fake_json.contains(real_cred));
        let restored = restorer.restore_text_body(fake_json.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        for expected in [
            real_host, real_sni, real_uuid, real_cred, real_path, real_pub, real_short,
        ] {
            assert!(
                restored_text.contains(expected),
                "missing restored {expected}"
            );
        }
        assert!(!restored_text.contains(".invalid"));
        assert!(!restored_text.contains("sgm"));
        let parsed: JsonValue = serde_json::from_str(&restored_text).unwrap();
        assert_eq!(parsed["outbounds"][0]["server"], real_host);
        assert_eq!(parsed["outbounds"][0]["server_port"], 8443);
        assert_eq!(parsed["outbounds"][0]["uuid"], real_uuid);
        assert_eq!(parsed["outbounds"][0]["transport"]["path"], real_path);
        assert_eq!(parsed["outbounds"][0]["tls"]["reality"]["public_key"], real_pub);
        assert_eq!(parsed["outbounds"][0]["tls"]["reality"]["short_id"], real_short);
        assert!(restorer.report().verified);
    }

    #[tokio::test]
    async fn masked_subscription_roundtrip_hides_real_nodes_from_backend() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use axum::Router;
        use axum::body::Body;
        use axum::extract::Query;
        use axum::http::StatusCode;
        use axum::routing::get as axum_get;
        use tokio::net::TcpListener;

        use crate::app::{AppState, build_public_router};
        use crate::config::ServerConfig;

        let sub_hits = Arc::new(AtomicUsize::new(0));
        let sub_hits_route = Arc::clone(&sub_hits);
        let original_yaml = "proxies:\n  - name: HK 01\n    type: ss\n    server: real-node.example.com\n    port: 443\n    cipher: aes-256-gcm\n    password: real-secret-pass\n    sni: tls.real-node.example.com\n    ws-opts:\n      path: /secret-ws\n      headers:\n        Host: cdn.real-node.example.com\n";
        let sub_router = Router::new().route(
            "/sub",
            axum_get(move || {
                let hits = Arc::clone(&sub_hits_route);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    axum::response::Response::builder()
                        .status(200)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header("subscription-userinfo", "upload=10; download=20; total=100; expire=1893456000")
                        .body(Body::from(original_yaml))
                        .unwrap()
                }
            }),
        );
        let sub_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sub_addr = sub_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(sub_listener, sub_router).await.unwrap();
        });

        let seen = Arc::new(Mutex::new((String::new(), String::new(), String::new())));
        let seen_route = Arc::clone(&seen);
        let backend_router = Router::new().route(
            "/sub",
            axum_get(
                move |Query(params): Query<HashMap<String, String>>,
                      headers: axum::http::HeaderMap| {
                let seen = Arc::clone(&seen_route);
                async move {
                    let callback_url = params.get("url").cloned().unwrap_or_default();
                    let referer = headers
                        .get("referer")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    let fetched = reqwest::Client::new()
                        .get(&callback_url)
                        .send()
                        .await
                        .unwrap()
                        .text()
                        .await
                        .unwrap();
                    *seen.lock().unwrap() = (callback_url, fetched.clone(), referer);
                    axum::response::Response::builder()
                        .status(200)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header("profile-update-interval", "24")
                        .body(Body::from(fetched))
                        .unwrap()
                }
            },
            ),
        );
        let backend_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(backend_listener, backend_router).await.unwrap();
        });

        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = None;
        cfg.allow_private_outbound = true;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            node_mask_enabled: true,
            ..RuntimeSettings::default()
        };
        let state = AppState::new(cfg).unwrap();
        state
            .db
            .insert_backend(
                "mock",
                &format!("http://{backend_addr}"),
                "",
                1,
                true,
                false,
                None,
                "",
                "",
            )
            .unwrap();
        crate::admin::reload_pool_from_db(&state).unwrap();

        let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let public_addr = public_listener.local_addr().unwrap();
        let mut settings = state.get_settings().as_ref().clone();
        settings.node_mask_public_base_url = format!("http://{public_addr}");
        state.set_settings(settings);
        let serve_state = state.clone();
        tokio::spawn(async move {
            axum::serve(
                public_listener,
                build_public_router(serve_state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let client = reqwest::Client::new();
        let real_sub_url = format!("http://{sub_addr}/sub?token=real-sub-token");
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", "clash")
            .append_pair("url", &real_sub_url)
            .finish();
        let response = client
            .get(format!("http://{public_addr}/sub?{query}"))
            .header("referer", format!("http://{public_addr}/sub?{query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("x-subgate-node-mask").and_then(|v| v.to_str().ok()),
            Some("applied")
        );
        let userinfo = response
            .headers()
            .get("subscription-userinfo")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        assert!(userinfo.contains("total=100"));
        let body = response.text().await.unwrap();
        assert!(body.contains("real-node.example.com"));
        assert!(body.contains("real-secret-pass"));
        assert!(body.contains("tls.real-node.example.com"));
        assert!(body.contains("/secret-ws"));
        assert!(body.contains("cdn.real-node.example.com"));
        assert!(!body.contains(".invalid"));
        assert!(!body.contains("sgm"));

        let (callback_url, fake_body, referer) = seen.lock().unwrap().clone();
        assert!(referer.is_empty(), "backend received referer: {referer}");
        assert!(fake_body.starts_with("proxies:"));
        assert!(callback_url.contains(MASK_CALLBACK_PREFIX));
        assert!(!callback_url.contains("real-sub-token"));
        assert!(!fake_body.contains("real-node.example.com"));
        assert!(!fake_body.contains("real-secret-pass"));
        assert!(!fake_body.contains("tls.real-node.example.com"));
        assert!(!fake_body.contains("secret-ws"));
        assert!(!fake_body.contains("cdn.real-node.example.com"));
        assert!(fake_body.contains("HK 01"));
        assert_eq!(sub_hits.load(Ordering::SeqCst), 1);

        let after = client.get(&callback_url).send().await.unwrap();
        assert_eq!(after.status(), StatusCode::NOT_FOUND);

        let status = state.node_mask.status_json(&state.get_settings());
        assert_eq!(status["stats"]["succeeded"], 1);
        assert_eq!(status["stats"]["failed"], 0);
        assert!(status["stats"].get("nodesMasked").is_none());
        assert_eq!(status["stats"]["tokensActive"], 0);
        assert!(status["stats"]["callbackHits"].as_u64().unwrap() >= 1);
        let recent = status["recent"].as_array().unwrap();
        assert_eq!(recent[0]["status"], "success");
        assert!(recent[0].get("nodeCount").is_none());
        let events = recent[0]["events"].as_array().unwrap();
        assert!(events.iter().any(|event| event["stage"] == "restore"));
        assert!(events.iter().any(|event| event["stage"] == "done"));
        let summary = &recent[0]["detailSummary"];
        assert_eq!(summary["verified"], true);
        assert!(summary["uniqueValues"].as_u64().unwrap() >= 4);
        assert!(summary["usedValues"].as_u64().unwrap() >= 4);
        assert!(summary["replacedTotal"].as_u64().unwrap() >= 1);
        assert!(recent[0].get("details").is_none());
        let task_id = recent[0]["id"].as_u64().unwrap();
        let detail_json = state.node_mask.task_json(task_id).expect("task detail");
        let details = detail_json["details"].as_array().unwrap();
        assert!(!details.is_empty());
        let host = details
            .iter()
            .find(|item| item["kind"] == "host")
            .expect("host detail");
        assert_eq!(host["hint"], "r");
        assert_eq!(host["length"], "real-node.example.com".len() as u64);
        assert!(host["occurrences"].as_u64().unwrap() >= 1);
        assert!(host["restored"].as_u64().unwrap() >= 1);
        let port = details
            .iter()
            .find(|item| item["kind"] == "port")
            .expect("port detail");
        assert_eq!(port["hint"], "4");
        assert_eq!(port["length"], 3);
        assert!(port["occurrences"].as_u64().unwrap() >= 1);
        assert!(details.iter().all(|item| {
            let placeholder = item["placeholder"].as_str().unwrap_or("");
            let trimmed = placeholder.trim_start_matches('/');
            trimmed.starts_with(&format!("{MASK_PLACEHOLDER_PREFIX}-"))
                || trimmed.starts_with(UUID_MARKER_PREFIX)
                || trimmed.chars().all(|c| c.is_ascii_digit())
        }));
        assert!(details
            .iter()
            .all(|item| !item.to_string().contains("real-node.example.com")));
        let path = details
            .iter()
            .find(|item| item["kind"] == "path")
            .expect("path detail");
        assert_eq!(path["hint"], "s");
        assert!(path["restored"].as_u64().unwrap() >= 1);
        let credential = details
            .iter()
            .find(|item| item["kind"] == "credential")
            .expect("credential detail");
        assert!(credential["restored"].as_u64().unwrap() >= 1);
        assert!(state.node_mask.task_json(u64::MAX).is_none());

        let loop_url = format!("http://{public_addr}/d/loop12345");
        let nested_query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", "clash")
            .append_pair("url", &loop_url)
            .finish();
        let loop_target = format!("/sub?{nested_query}");
        let now = crate::db::now_ms();
        state
            .db
            .insert_short_link(
                "loop12345",
                &loop_target,
                "cycle",
                90,
                now + 86_400_000,
                now,
            )
            .unwrap();
        let nested = client
            .get(format!("http://{public_addr}/sub?{nested_query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(nested.status(), StatusCode::BAD_REQUEST);
        assert!(nested.text().await.unwrap().contains("循环嵌套"));

        let legacy_hop = client
            .get(format!("http://{public_addr}/sub?{query}"))
            .header("x-subgate-hop", "1")
            .send()
            .await
            .unwrap();
        assert_eq!(legacy_hop.status(), StatusCode::OK);
        assert_eq!(sub_hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn placeholders_use_unified_prefix_and_report_residual_location() {
        let real_uuid = "11111111-2222-3333-4444-555555555555";
        let mut sanitizer = Sanitizer::new();
        let host = sanitizer.fake_host("real-node.example.com");
        let port = sanitizer.fake_port(443);
        let uuid = sanitizer.fake_uuid(real_uuid);
        let secret = sanitizer.fake_generic("real-secret-pass");
        let path = sanitizer.fake_path("/secret-ws");
        sanitizer.record_node(Some(&host), Some(port)).unwrap();
        let prefix = format!("{MASK_PLACEHOLDER_PREFIX}-");
        assert!(host.starts_with(&prefix), "host {host}");
        assert!(secret.starts_with(&prefix), "secret {secret}");
        assert!(path.starts_with(&format!("/{prefix}")), "path {path}");
        assert!(uuid.starts_with(UUID_MARKER_PREFIX), "uuid {uuid}");
        assert_eq!(uuid.len(), 36);
        assert_eq!(uuid.as_bytes()[8], b'-');
        assert_eq!(uuid.as_bytes()[13], b'-');
        assert_eq!(uuid.as_bytes()[18], b'-');
        assert_eq!(uuid.as_bytes()[23], b'-');
        let (_, map) = sanitizer.finish_map().unwrap();
        let nonce = map.nonce.clone();
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let fake_body = format!(
            "proxies:\n  - name: A\n    server: {host}\n    port: {port}\n    uuid: {uuid}\n    auth: {secret}\n    path: {path}\n"
        );
        let restored = restorer.restore_text_body(fake_body.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("real-node.example.com"));
        assert!(restored_text.contains(real_uuid));
        assert!(restored_text.contains("real-secret-pass"));
        assert!(restored_text.contains("/secret-ws"));
        assert!(!restored_text.contains(&prefix));
        assert!(!restored_text.contains(UUID_MARKER_PREFIX));

        let leftover = format!("{prefix}{nonce}-unknown");
        let residual_body = format!("first line\n  server: {leftover}\n");
        let err = restorer
            .restore_text_body(residual_body.as_bytes())
            .expect_err("residual marker should fail closed");
        assert!(err.contains(&leftover), "error should contain residual token: {err}");
        assert!(err.contains("第 2 行"), "error should contain line: {err}");
        assert!(err.contains("第 11 列"), "error should contain column: {err}");

        let callback_token = ["callback", "token", "abc123"].concat();
        let mut callback_sanitizer = Sanitizer::new();
        let callback_host = callback_sanitizer.fake_host("callback.example.com");
        let callback_port = callback_sanitizer.fake_port(8443);
        callback_sanitizer
            .record_node(Some(&callback_host), Some(callback_port))
            .unwrap();
        let (_, callback_map) = callback_sanitizer.finish_map().unwrap();
        let callback_restorer = ResponseRestorer {
            map: callback_map,
            callback_replacements: vec![(
                format!("http://node-mask.invalid/__sg/f/{callback_token}"),
                "http://real.example.com/sub".into(),
            )],
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let callback_body = format!("first line\n  url: http://real.example.com/api/{callback_token}\n");
        let callback_err = callback_restorer
            .restore_text_body(callback_body.as_bytes())
            .expect_err("residual callback token should fail closed");
        assert!(callback_err.contains(&callback_token), "{callback_err}");
        assert!(callback_err.contains("第 2 行"), "{callback_err}");
        assert!(callback_err.contains("第 36 列"), "{callback_err}");
    }

    #[test]
    fn restore_handles_multi_port_same_host_and_utf8_uuid_boundary() {
        let mut sanitizer = Sanitizer::new();
        let fake_host = sanitizer.fake_host("relay.example.com");
        let fake_p1 = sanitizer.fake_port(10001);
        let fake_p2 = sanitizer.fake_port(10002);
        sanitizer.record_node(Some(&fake_host), Some(fake_p1)).unwrap();
        sanitizer.record_node(Some(&fake_host), Some(fake_p2)).unwrap();
        let (_, map) = sanitizer.finish_map().unwrap();
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
            stats: RefCell::new(RestoreStats::default()),
        };
        let input = format!(
            "A = ss, {fake_host}, {fake_p1}\nB = ss, {fake_host}, {fake_p2}\n"
        );
        let restored = String::from_utf8(
            restorer.restore_text_body(input.as_bytes()).unwrap(),
        )
        .unwrap();
        assert!(restored.contains("relay.example.com, 10001"), "{restored}");
        assert!(restored.contains("relay.example.com, 10002"), "{restored}");

        // Must not panic if UUID_MARKER_PREFIX is followed by multibyte UTF-8 text.
        let mut uuids = HashMap::new();
        uuids.insert(
            format!("{UUID_MARKER_PREFIX}-0000-0000-0000-000000000001"),
            "11111111-1111-1111-1111-111111111111".into(),
        );
        let mut stats = RestoreStats::default();
        let sample = format!("{UUID_MARKER_PREFIX}你好世界测试字符串补位");
        let out = replace_uuid_tokens(&sample, &uuids, &mut stats);
        assert_eq!(out, sample);
        assert!(find_residual_uuid(&sample, &uuids).is_none());
    }
}
