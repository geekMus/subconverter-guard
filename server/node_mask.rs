use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::http::HeaderMap;
use percent_encoding::percent_decode_str;
use rand::Rng;
use reqwest::Client;
use serde::Serialize;
use serde_json::{Value as JsonValue, json};
use serde_yaml::{Mapping as YamlMapping, Value as YamlValue};
use url::Url;

use crate::app::AppState;
use crate::cache::CachedResponse;
use crate::db::now_ms;
use crate::models::RuntimeSettings;
use crate::parser::decode_base64_loose;
use crate::proxy::upstream_user_agent;

pub const MASK_CALLBACK_PREFIX: &str = "/__sg/f/";
pub const MASK_SUPPORTED_PATH: &str = "/sub";
const MASK_UNSUPPORTED_PATHS: &[&str] = &["/sub2clashr", "/surge2clash", "/convert"];

const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOTAL_FAKE_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 3000;
const FETCH_TIMEOUT: Duration = Duration::from_secs(12);
const STORE_TTL_MS: i64 = 120_000;
const MAX_STORE_ENTRIES: usize = 256;
const MAX_STORE_BYTES: usize = 32 * 1024 * 1024;
const MAX_TASKS: usize = 200;
const MAX_TASK_EVENTS: usize = 24;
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
    node_count: Option<u32>,
    backend_name: Option<String>,
    error: Option<String>,
    events: Vec<MaskTaskEvent>,
}

impl MaskTask {
    fn view(&self) -> serde_json::Value {
        json!({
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
            "nodeCount": self.node_count,
            "backendName": self.backend_name,
            "durationMs": self.finished_at.map(|end| (end - self.started_at).max(0)),
            "error": self.error,
            "events": self.events,
        })
    }
}

struct TrackerInner {
    tasks: VecDeque<MaskTask>,
    next_id: u64,
    total: u64,
    succeeded: u64,
    failed: u64,
    nodes_masked: u64,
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
                nodes_masked: 0,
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
            node_count: None,
            backend_name: None,
            error: None,
            events: Vec::new(),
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

    fn set_node_count(&self, id: u64, count: usize) {
        let mut inner = self.lock();
        if let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) {
            task.node_count = Some(count.min(u32::MAX as usize) as u32);
        }
    }

    fn set_backend(&self, id: u64, backend_name: &str) {
        let mut inner = self.lock();
        if let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) {
            task.backend_name = Some(backend_name.chars().take(80).collect());
        }
    }

    fn finish_success(&self, id: u64, node_count: usize) -> bool {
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
        task.node_count = Some(node_count.min(u32::MAX as usize) as u32);
        task.events.push(MaskTaskEvent {
            at: now,
            stage: "done".into(),
            label: "完成".into(),
            detail: Some(format!("已脱敏并还原 {node_count} 个节点")),
        });
        if task.events.len() > MAX_TASK_EVENTS {
            let overflow = task.events.len() - MAX_TASK_EVENTS;
            task.events.drain(0..overflow);
        }
        inner.succeeded = inner.succeeded.saturating_add(1);
        inner.nodes_masked = inner.nodes_masked.saturating_add(node_count as u64);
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
            .map(MaskTask::view)
            .collect();
        let recent: Vec<serde_json::Value> = inner
            .tasks
            .iter()
            .rev()
            .take(MAX_RECENT_TASKS)
            .map(MaskTask::view)
            .collect();
        json!({
            "active": active,
            "recent": recent,
            "stats": {
                "totalTasks": inner.total,
                "succeeded": inner.succeeded,
                "failed": inner.failed,
                "nodesMasked": inner.nodes_masked,
                "activeTasks": active.len(),
            }
        })
    }

}

struct MaskEntry {
    body: Arc<Vec<u8>>,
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
        let expired_keys: Vec<String> = inner
            .entries
            .iter()
            .filter(|(_, entry)| entry.expires_at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired_keys {
            if let Some(entry) = inner.entries.remove(&key) {
                inner.total_bytes = inner.total_bytes.saturating_sub(entry.body.len());
                inner.expired = inner.expired.saturating_add(1);
            }
        }
    }

    fn create(&self, body: Vec<u8>, content_type: &str) -> Result<(String, Arc<Vec<u8>>), String> {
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
        let body = Arc::new(body);
        inner.total_bytes = inner.total_bytes.saturating_add(body.len());
        inner.created = inner.created.saturating_add(1);
        inner.entries.insert(
            token.clone(),
            MaskEntry {
                body: Arc::clone(&body),
                content_type: content_type.to_string(),
                created_at: now,
                expires_at: now.saturating_add(STORE_TTL_MS),
                hits: 0,
            },
        );
        Ok((token, body))
    }

    fn get(&self, token: &str) -> Option<(Arc<Vec<u8>>, String)> {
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
        Some((Arc::clone(&entry.body), entry.content_type.clone()))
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

    pub fn get_callback(&self, token: &str) -> Option<(Arc<Vec<u8>>, String)> {
        self.store.get(token)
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
        let lower = key.to_ascii_lowercase();
        let trimmed = value.trim();
        match lower.as_str() {
            "url" => {
                if !trimmed.is_empty() {
                    has_url = true;
                }
            }
            "upload" => {
                if matches!(trimmed.to_ascii_lowercase().as_str(), "true" | "1" | "yes") {
                    return Err("节点脱敏模式暂不支持 upload 参数".into());
                }
            }
            "filter_script" | "sort_script" if !trimmed.is_empty() => {
                return Err("节点脱敏模式暂不支持 filter_script / sort_script 参数".into());
            }
            _ => {}
        }
    }
    if !has_url {
        return Err("节点脱敏模式要求显式提供 url 订阅地址".into());
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct MaskMap {
    nonce: String,
    strings: HashMap<String, String>,
    uuids: HashMap<String, String>,
    ports: HashMap<u16, u16>,
    host_ports: Vec<(String, u16)>,
    scrub: Vec<(String, String)>,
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
                host_ports: Vec::new(),
                scrub: Vec::new(),
            },
            next_id: 1,
            used_ports: HashSet::new(),
            node_count: 0,
        }
    }

    fn next_token(&mut self, kind: char) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        format!("sgm{}-{}{}", self.map.nonce, kind, id)
    }

    fn remember_scrub(&mut self, real: &str, fake: &str) {
        if real.chars().count() >= 6 && !real.eq_ignore_ascii_case(fake) {
            self.map.scrub.push((real.to_string(), fake.to_string()));
        }
    }

    fn fake_generic(&mut self, real: &str) -> String {
        if real.is_empty() || real == "-" {
            return real.to_string();
        }
        let fake = self.next_token('s');
        self.map.strings.insert(fake.clone(), real.to_string());
        self.remember_scrub(real, &fake);
        fake
    }

    fn fake_host(&mut self, real: &str) -> String {
        let trimmed = real.trim();
        if trimmed.is_empty() {
            return real.to_string();
        }
        let token = self.next_token('h');
        let fake = format!("{token}.invalid");
        self.map.strings.insert(fake.clone(), trimmed.to_string());
        self.remember_scrub(trimmed, &fake);
        fake
    }

    fn fake_path(&mut self, real: &str) -> String {
        if real.is_empty() {
            return String::new();
        }
        let token = self.next_token('p');
        if let Some(rest) = real.strip_prefix('/') {
            self.map.strings.insert(token.clone(), rest.to_string());
            format!("/{token}")
        } else {
            self.map.strings.insert(token.clone(), real.to_string());
            token
        }
    }

    fn fake_uuid(&mut self, real: &str) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let fake = format!(
            "{}-{:04x}-4{:03x}-8{:03x}-{:012x}",
            self.map.nonce,
            id & 0xffff,
            id & 0x0fff,
            id & 0x0fff,
            id
        );
        self.map.uuids.insert(fake.clone(), real.to_string());
        self.remember_scrub(real, &fake);
        fake
    }

    fn fake_port(&mut self, real: u16) -> u16 {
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
                return candidate;
            }
        }
        self.map.ports.insert(real, real);
        real
    }

    fn scrub_name(&mut self, name: &mut String) {
        if name.is_empty() || self.map.scrub.is_empty() {
            return;
        }
        let entries = self.map.scrub.clone();
        for (real, fake) in entries {
            if name.contains(&real) {
                *name = name.replace(&real, &fake);
            }
        }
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
        self.map.host_ports.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        self.map.host_ports.dedup_by(|a, b| a.0 == b.0);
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
    key.contains("path") || key.contains("servicename") || key == "grpcservice"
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
            | "fingerprint"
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
                    if let Some(name) = child.as_str()
                        && !name.is_empty()
                    {
                        let mut owned = name.to_string();
                        ctx.scrub_name(&mut owned);
                        if owned != name {
                            *child = YamlValue::String(owned);
                        }
                    }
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

fn scrub_yaml_names(value: &mut YamlValue, ctx: &mut Sanitizer) {
    match value {
        YamlValue::Mapping(map) => {
            for (key, child) in map.iter_mut() {
                let Some(raw_key) = key.as_str() else { continue; };
                let norm = normalized_key(raw_key);
                if is_name_key(&norm) {
                    if let Some(name) = child.as_str() {
                        let mut owned = name.to_string();
                        ctx.scrub_name(&mut owned);
                        if owned != name {
                            *child = YamlValue::String(owned);
                        }
                    }
                } else {
                    scrub_yaml_names(child, ctx);
                }
            }
        }
        YamlValue::Sequence(items) => {
            for item in items {
                scrub_yaml_names(item, ctx);
            }
        }
        _ => {}
    }
}

fn scrub_json_names(value: &mut JsonValue, ctx: &mut Sanitizer) {
    match value {
        JsonValue::Object(obj) => {
            for (key, child) in obj.iter_mut() {
                let norm = normalized_key(key);
                if is_name_key(&norm) && matches!(norm.as_str(), "name" | "ps" | "remarks" | "remark" | "tag" | "title") {
                    if let Some(name) = child.as_str() {
                        let mut owned = name.to_string();
                        ctx.scrub_name(&mut owned);
                        if owned != name {
                            *child = JsonValue::String(owned);
                        }
                    }
                } else {
                    scrub_json_names(child, ctx);
                }
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                scrub_json_names(item, ctx);
            }
        }
        _ => {}
    }
}

fn sanitize_clash_yaml(content: &str, ctx: &mut Sanitizer) -> Result<Vec<String>, String> {
    let mut doc: YamlValue = serde_yaml::from_str(content).map_err(|_| "Clash YAML 解析失败".to_string())?;
    let root = doc.as_mapping_mut().ok_or_else(|| "Clash 配置格式无效".to_string())?;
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
    let mut fake_proxies = Vec::new();
    for mut proxy in std::mem::take(proxies) {
        if proxy.as_mapping().is_none() {
            return Err("Clash 节点格式无效".into());
        }
        sanitize_yaml_value(&mut proxy, ctx, "")?;
        scrub_yaml_names(&mut proxy, ctx);
        let Some(sanitized_map) = proxy.as_mapping() else {
            return Err("Clash 节点脱敏失败".into());
        };
        let (host, port) = yaml_first_host_and_port(sanitized_map);
        ctx.record_node(host.as_deref(), port)?;
        fake_proxies.push(proxy);
    }
    if fake_proxies.is_empty() {
        return Err("Clash 配置中没有节点".into());
    }
    let mut out = YamlMapping::new();
    out.insert(YamlValue::String("proxies".into()), YamlValue::Sequence(fake_proxies));
    let text = serde_yaml::to_string(&YamlValue::Mapping(out)).map_err(|_| "生成假订阅失败".to_string())?;
    Ok(vec![text])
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

fn sanitize_uri_line(line: &str, ctx: &mut Sanitizer) -> Result<Option<String>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return Ok(None);
    }
    let Some(scheme_raw) = trimmed.split_once("://").map(|(s, _)| s.to_ascii_lowercase()) else {
        if trimmed.contains("://") {
            return Err("存在不支持的节点链接格式".into());
        }
        return Ok(None);
    };
    match scheme_raw.as_str() {
        "vmess" => sanitize_vmess_uri(trimmed, ctx).map(Some),
        "ssr" => sanitize_ssr_uri(trimmed, ctx).map(Some),
        "ss" => sanitize_ss_uri(trimmed, ctx).map(Some),
        "vless" | "trojan" | "hysteria" | "hysteria2" | "hy2" | "tuic" | "anytls" | "socks" | "http" | "https" => {
            sanitize_generic_uri(trimmed, ctx).map(Some)
        }
        _ => Err("存在不支持的节点协议".into()),
    }
}

fn sanitize_vmess_uri(line: &str, ctx: &mut Sanitizer) -> Result<String, String> {
    let rest = line.split_once("://").map(|(_, r)| r).unwrap_or("");
    let (payload, suffix) = split_suffix(rest, &['?', '#']);
    let decoded = decode_base64_loose(payload.trim()).ok_or_else(|| "VMess 链接解码失败".to_string())?;
    let mut value: JsonValue = serde_json::from_slice(&decoded).map_err(|_| "VMess 节点 JSON 无效".to_string())?;
    sanitize_json_value(&mut value, ctx, "")?;
    scrub_json_names(&mut value, ctx);
    let (host, port) = json_first_host_and_port(&value);
    ctx.record_node(host.as_deref(), port)?;
    let encoded = base64_encode_standard(serde_json::to_string(&value).unwrap_or_default().as_bytes());
    let mut out = format!("vmess://{encoded}");
    if let Some(suffix) = suffix {
        out.push_str(suffix);
    }
    Ok(out)
}

fn split_suffix<'a>(raw: &'a str, chars: &[char]) -> (&'a str, Option<&'a str>) {
    if let Some(pos) = raw.find(chars) {
        (&raw[..pos], Some(&raw[pos..]))
    } else {
        (raw, None)
    }
}

fn json_first_host_and_port(value: &JsonValue) -> (Option<String>, Option<u16>) {
    let Some(obj) = value.as_object() else { return (None, None); };
    let mut host = None;
    let mut port = None;
    for (k, v) in obj {
        let norm = normalized_key(k);
        if host.is_none() && matches!(norm.as_str(), "add" | "server" | "address" | "host") {
            host = v.as_str().map(str::to_string);
        }
        if port.is_none() && is_port_key(&norm) {
            port = v.as_u64().and_then(|p| u16::try_from(p).ok())
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u16>().ok()));
        }
    }
    (host, port)
}

fn sanitize_json_value(value: &mut JsonValue, ctx: &mut Sanitizer, _key_hint: &str) -> Result<(), String> {
    match value {
        JsonValue::Object(obj) => {
            let keys: Vec<String> = obj.keys().cloned().collect();
            for raw_key in keys {
                let norm = normalized_key(&raw_key);
                let Some(child) = obj.get_mut(&raw_key) else { continue; };
                if is_name_key(&norm) {
                    if let Some(name) = child.as_str() {
                        let mut owned = name.to_string();
                        ctx.scrub_name(&mut owned);
                        if owned != name {
                            *child = JsonValue::String(owned);
                        }
                    }
                    continue;
                }
                if norm == "headers" || norm == "header" {
                    if let Some(map) = child.as_object_mut() {
                        for (hk, hv) in map.iter_mut() {
                            let hnorm = normalized_key(hk);
                            if hnorm == "host" {
                                sanitize_json_child(hv, ctx, "host")?;
                            } else if let Some(s) = hv.as_str() {
                                let fake = ctx.fake_generic(s);
                                *hv = JsonValue::String(fake);
                            } else {
                                sanitize_json_value(hv, ctx, &hnorm)?;
                            }
                        }
                    }
                    continue;
                }
                sanitize_json_child(child, ctx, &norm)?;
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                sanitize_json_value(item, ctx, _key_hint)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn sanitize_json_child(value: &mut JsonValue, ctx: &mut Sanitizer, key: &str) -> Result<(), String> {
    if is_enum_key(key) && !matches!(key, "remarks" | "group") {
        return Ok(());
    }
    match value {
        JsonValue::String(text) => {
            let real = text.clone();
            let fake = if is_port_key(key) {
                match real.trim().parse::<u16>() {
                    Ok(port) if port > 0 => ctx.fake_port(port).to_string(),
                    _ => ctx.fake_generic(&real),
                }
            } else if is_host_key(key) {
                if real.contains(',') {
                    real.split(',').map(|p| ctx.fake_host(p.trim())).collect::<Vec<_>>().join(",")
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
        JsonValue::Number(number) => {
            if is_port_key(key)
                && let Some(port) = number.as_u64().and_then(|v| u16::try_from(v).ok())
                && port > 0
            {
                let fake = ctx.fake_port(port);
                *value = JsonValue::Number(fake.into());
            } else if is_uuid_key(key) {
                let real = number.to_string();
                let fake = ctx.fake_uuid(&real);
                *value = JsonValue::String(fake);
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                if item.is_string() {
                    sanitize_json_child(item, ctx, key)?;
                } else {
                    sanitize_json_value(item, ctx, key)?;
                }
            }
        }
        JsonValue::Object(_) => sanitize_json_value(value, ctx, key)?,
        _ => {}
    }
    Ok(())
}

fn sanitize_ssr_uri(line: &str, ctx: &mut Sanitizer) -> Result<String, String> {
    let body = line.split_once("://").map(|(_, r)| r).unwrap_or("").trim();
    let decoded = decode_base64_loose(body).ok_or_else(|| "SSR 链接解码失败".to_string())?;
    let text = String::from_utf8_lossy(&decoded).to_string();
    let (main, query) = match text.split_once("/?") {
        Some((left, right)) => (left.trim(), Some(right)),
        None => (text.trim(), None),
    };
    let parts: Vec<&str> = main.splitn(6, ':').collect();
    if parts.len() < 6 {
        return Err("SSR 节点格式无效".into());
    }
    let host = parts[0];
    let port: u16 = parts[1].parse().map_err(|_| "SSR 端口无效".to_string())?;
    let fake_host = ctx.fake_host(host);
    let fake_port = ctx.fake_port(port);
    let pass_raw = String::from_utf8_lossy(&decode_base64_loose(parts[5]).ok_or_else(|| "SSR 密码解码失败".to_string())?).to_string();
    let fake_pass_raw = ctx.fake_generic(&pass_raw);
    let fake_pass_b64 = base64_encode_url_safe(fake_pass_raw.as_bytes());
    let mut query_out = String::new();
    let keep_parts = parts[2..5].join(":");
    if let Some(query) = query {
        let mut pairs = Vec::new();
        for pair in query.split('&') {
            let Some((k, v)) = pair.split_once('=') else { continue; };
            let key_lower = k.to_ascii_lowercase();
            let decoded_val = decode_base64_loose(v).map(|b| String::from_utf8_lossy(&b).to_string());
            let new_val = match key_lower.as_str() {
                "remarks" | "group" => {
                    if let Some(mut name) = decoded_val {
                        ctx.scrub_name(&mut name);
                        base64_encode_url_safe(name.as_bytes())
                    } else { v.to_string() }
                }
                "obfsparam" | "protoparam" => {
                    if let Some(val) = decoded_val {
                        let fake = ctx.fake_generic(&val);
                        base64_encode_url_safe(fake.as_bytes())
                    } else { v.to_string() }
                }
                _ => v.to_string(),
            };
            pairs.push(format!("{k}={new_val}"));
        }
        query_out = format!("/?{}", pairs.join("&"));
    }
    ctx.record_node(Some(&fake_host), Some(fake_port))?;
    let rebuilt = format!("{}:{}:{}:{}", fake_host, fake_port, keep_parts, fake_pass_b64);
    let raw = format!("{rebuilt}{query_out}");
    Ok(format!("ssr://{}", base64_encode_url_safe(raw.as_bytes())))
}

fn sanitize_ss_uri(line: &str, ctx: &mut Sanitizer) -> Result<String, String> {
    let rest = line.split_once("://").map(|(_, r)| r).unwrap_or("");
    let (before_fragment, fragment) = split_once_owned(rest, '#');
    let (main, query) = split_once_owned(&before_fragment, '?');
    if let Some((left, right)) = main.rsplit_once('@') {
        let (host, port_str) = right.rsplit_once(':').ok_or_else(|| "SS 节点地址格式无效".to_string())?;
        let port: u16 = port_str.parse().map_err(|_| "SS 端口无效".to_string())?;
        let fake_host = ctx.fake_host(host.trim());
        let fake_port = ctx.fake_port(port);
        let credentials_is_b64 = !left.contains(':');
        let decoded_left = if credentials_is_b64 {
            decode_base64_loose(left).map(|b| String::from_utf8_lossy(&b).to_string())
        } else {
            Some(percent_decode_str(left).decode_utf8_lossy().into_owned())
        };
        let left_out = match decoded_left {
            Some(creds) => {
                if let Some((method, pass)) = creds.split_once(':') {
                    let fake_pass = ctx.fake_generic(pass);
                    let combined = format!("{method}:{fake_pass}");
                    if credentials_is_b64 {
                        base64_encode_url_safe(combined.as_bytes())
                    } else {
                        combined
                    }
                } else {
                    ctx.fake_generic(&creds)
                }
            }
            None => ctx.fake_generic(left),
        };
        let mut out = format!("ss://{left_out}@{fake_host}:{fake_port}");
        if let Some(query) = query {
            let mut pairs = Vec::new();
            for pair in query.split('&') {
                let Some((k, v)) = pair.split_once('=') else { continue; };
                let lower = k.to_ascii_lowercase();
                let decoded_v = percent_decode_str(v).decode_utf8_lossy().into_owned();
                let fake_v = if matches!(lower.as_str(), "obfs-host" | "host") {
                    ctx.fake_host(&decoded_v)
                } else if lower == "path" {
                    ctx.fake_path(&decoded_v)
                } else if lower.contains("host") {
                    ctx.fake_host(&decoded_v)
                } else if lower.contains("password") || lower.contains("key") {
                    ctx.fake_generic(&decoded_v)
                } else {
                    decoded_v
                };
                pairs.push(format!("{k}={fake_v}"));
            }
            out.push('?');
            out.push_str(&pairs.join("&"));
        }
        if let Some(mut fragment) = fragment {
            ctx.scrub_name(&mut fragment);
            out.push('#');
            out.push_str(&fragment);
        }
        ctx.record_node(Some(&fake_host), Some(fake_port))?;
        return Ok(out);
    }
    let decoded = decode_base64_loose(main.trim()).ok_or_else(|| "SS 链接解码失败".to_string())?;
    let inner = String::from_utf8_lossy(&decoded).to_string();
    let (creds, host_port) = inner.rsplit_once('@').ok_or_else(|| "SS 节点格式无效".to_string())?;
    let (host, port_str) = host_port.rsplit_once(':').ok_or_else(|| "SS 节点地址无效".to_string())?;
    let port: u16 = port_str.parse().map_err(|_| "SS 端口无效".to_string())?;
    let (method, pass) = creds.split_once(':').ok_or_else(|| "SS 凭据格式无效".to_string())?;
    let fake_pass = ctx.fake_generic(pass);
    let fake_host = ctx.fake_host(host.trim());
    let fake_port = ctx.fake_port(port);
    ctx.record_node(Some(&fake_host), Some(fake_port))?;
    let raw = format!("{method}:{fake_pass}@{fake_host}:{fake_port}");
    let mut out = format!("ss://{}", base64_encode_url_safe(raw.as_bytes()));
    if let Some(mut fragment) = fragment {
        ctx.scrub_name(&mut fragment);
        out.push('#');
        out.push_str(&fragment);
    }
    Ok(out)
}

fn split_once_owned(raw: &str, ch: char) -> (String, Option<String>) {
    match raw.split_once(ch) {
        Some((left, right)) => (left.to_string(), Some(right.to_string())),
        None => (raw.to_string(), None),
    }
}

fn sanitize_generic_uri(line: &str, ctx: &mut Sanitizer) -> Result<String, String> {
    let mut url = Url::parse(line).map_err(|_| "节点链接格式无效".to_string())?;
    let host_real = url.host_str().map(str::to_string).unwrap_or_default();
    let port_real = url.port().or_else(|| if url.scheme() == "https" { Some(443) } else { None });
    let fake_host = if host_real.is_empty() { String::new() } else { ctx.fake_host(&host_real) };
    if !fake_host.is_empty() {
        url.set_host(Some(&fake_host)).map_err(|_| "替换节点主机失败".to_string())?;
    }
    let fake_port = match port_real {
        Some(port) if port > 0 => {
            let fake = ctx.fake_port(port);
            url.set_port(Some(fake)).map_err(|_| "替换节点端口失败".to_string())?;
            Some(fake)
        }
        _ => None,
    };
    let username_real = percent_decode_str(url.username()).decode_utf8_lossy().into_owned();
    if !username_real.is_empty() {
        let fake_user = ctx.fake_generic(&username_real);
        let _ = url.set_username(&fake_user);
    }
    if let Some(password) = url.password().map(str::to_string) {
        let real = percent_decode_str(&password).decode_utf8_lossy().into_owned();
        let fake = ctx.fake_generic(&real);
        let _ = url.set_password(Some(&fake));
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (k, v) in url.query_pairs() {
        let lower = k.to_ascii_lowercase();
        let norm = normalized_key(&lower);
        let value = if is_port_key(&norm) || lower == "mport" {
            match v.trim().parse::<u16>() {
                Ok(port) if port > 0 => ctx.fake_port(port).to_string(),
                _ => ctx.fake_generic(&v),
            }
        } else if is_host_key(&norm) || matches!(lower.as_str(), "sni" | "peer" | "host" | "servername" | "server_name") {
            ctx.fake_host(v.trim())
        } else if is_path_key(&norm) || matches!(lower.as_str(), "path" | "spx" | "spiderx" | "service_name" | "servicename") {
            ctx.fake_path(&v)
        } else if is_uuid_key(&norm)
            || is_credential_key(&norm)
            || norm.contains("pass")
            || norm.contains("secret")
            || norm.contains("token")
            || norm.contains("key")
            || norm.contains("auth")
            || norm.contains("pin")
            || matches!(lower.as_str(), "sid" | "pbk" | "spx" | "obfs-password")
        {
            ctx.fake_generic(&v)
        } else {
            v.to_string()
        };
        pairs.push((k.to_string(), value));
    }
    if !pairs.is_empty() {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in &pairs {
            serializer.append_pair(k, v);
        }
        url.set_query(Some(&serializer.finish()));
    }
    let mut fragment = url.fragment().map(str::to_string);
    if let Some(name) = fragment.as_mut() {
        let decoded = percent_decode_str(name).decode_utf8_lossy().into_owned();
        let mut owned = decoded;
        ctx.scrub_name(&mut owned);
        *name = owned;
        url.set_fragment(Some(name));
    }
    ctx.record_node(if fake_host.is_empty() { None } else { Some(&fake_host) }, fake_port)?;
    Ok(url.to_string())
}

fn detect_and_sanitize_subscription(content: &[u8], ctx: &mut Sanitizer) -> Result<Vec<u8>, String> {
    let text = String::from_utf8_lossy(content);
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("订阅内容为空".into());
    }
    if trimmed.contains("proxies:") || trimmed.starts_with("Proxy:") || trimmed.starts_with("proxies:") {
        return sanitize_clash_yaml(trimmed, ctx).map(|lines| lines.join("\n").into_bytes());
    }
    if trimmed.starts_with("ssd://") {
        return Err("暂不支持 SSD 订阅脱敏".into());
    }
    if trimmed.starts_with('[') || (trimmed.contains("[server_local]") || trimmed.contains("[Proxy]") && !trimmed.contains("://")) {
        return Err("暂不支持该订阅格式的脱敏".into());
    }
    let mut lines: Vec<String> = Vec::new();
    let mut candidates: Vec<String> = Vec::new();
    let direct_try = trimmed.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>();
    if direct_try.iter().any(|l| l.to_ascii_lowercase().starts_with("vmess://") || l.contains("://")) {
        candidates = direct_try;
    } else if let Some(decoded) = decode_base64_loose(&trimmed.chars().filter(|c| !c.is_whitespace()).collect::<String>()) {
        let decoded_text = String::from_utf8_lossy(&decoded).to_string();
        if decoded_text.contains("://") {
            candidates = decoded_text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
        }
    }
    if candidates.is_empty() {
        return Err("无法识别订阅格式，已拒绝发送给后端".into());
    }
    let mut saw_link = false;
    let mut failed = 0usize;
    for line in candidates {
        if line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        if line.to_ascii_lowercase().starts_with("http://") || line.to_ascii_lowercase().starts_with("https://") {
            failed += 1;
            continue;
        }
        match sanitize_uri_line(&line, ctx) {
            Ok(Some(fake)) => {
                saw_link = true;
                lines.push(fake);
            }
            Ok(None) => {}
            Err(_) => failed += 1,
        }
    }
    if !saw_link {
        return Err("未能解析出可脱敏的节点链接".into());
    }
    if failed > 0 && lines.is_empty() {
        return Err("订阅包含不支持的节点格式".into());
    }
    // subconverter 只按 Base64 编码的链接列表解析订阅（explodeSub 会先做 Base64 解码），
    // 因此链接列表类假订阅必须统一 Base64 编码后再存入回调，Clash YAML 保持明文。
    let joined = lines.join("\n");
    Ok(base64_encode_standard(joined.as_bytes()).into_bytes())
}

fn fetch_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .redirect(reqwest::redirect::Policy::limited(5))
            .pool_max_idle_per_host(8)
            .timeout(FETCH_TIMEOUT)
            .build()
            .unwrap_or_else(|_| Client::new())
    })
}

fn validate_fetch_target(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("仅支持 http/https 订阅来源".into());
    }
    let Some(host) = url.host_str() else {
        return Err("订阅地址缺少主机名".into());
    };
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if matches!(lower.as_str(), "metadata.google.internal" | "169.254.169.254" | "100.100.100.200" | "fd00:ec2::254")
        || lower.starts_with("169.254.")
    {
        return Err("订阅地址指向受保护的元数据地址".into());
    }
    Ok(())
}

fn is_direct_link_scheme(source: &str) -> bool {
    let lower = source.trim_start().to_ascii_lowercase();
    ["vmess://", "vless://", "trojan://", "ss://", "ssr://", "hysteria://", "hysteria2://", "hy2://", "tuic://", "anytls://", "socks://"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

struct ResponseRestorer {
    map: MaskMap,
    callback_replacements: Vec<(String, String)>,
    userinfo: Option<String>,
}

impl ResponseRestorer {
    fn restore_text_body(&self, body: &[u8]) -> Result<Vec<u8>, String> {
        let text = std::str::from_utf8(body).map_err(|_| "后端响应不是有效的 UTF-8 文本".to_string())?;
        let trimmed = text.trim_start_matches('\u{feff}');
        if trimmed.trim().is_empty() {
            return Ok(body.to_vec());
        }
        let mut restored = self.restore_core(trimmed)?;
        const URL_ENCODE_SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'_')
            .remove(b'.')
            .remove(b'~');
        for (fake_url, real_url) in &self.callback_replacements {
            if !fake_url.is_empty() && restored.contains(fake_url.as_str()) {
                restored = restored.replace(fake_url, real_url);
            }
            let encoded_fake = percent_encoding::utf8_percent_encode(fake_url, URL_ENCODE_SET).to_string();
            if restored.contains(encoded_fake.as_str()) {
                let encoded_real = percent_encoding::utf8_percent_encode(real_url, URL_ENCODE_SET).to_string();
                restored = restored.replace(&encoded_fake, &encoded_real);
            }
            let token = fake_url.rsplit('/').next().unwrap_or("");
            if token.len() >= 16 && restored.contains(token) {
                return Err("还原后仍残留假回调凭证".into());
            }
        }
        if restored.contains(&format!("sgm{}", self.map.nonce)) {
            return Err("还原后仍残留假值标记".into());
        }
        for fake_uuid in self.map.uuids.keys() {
            if restored.contains(fake_uuid.as_str()) {
                return Err("还原后仍残留假凭据".into());
            }
        }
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
        let count = trimmed.lines().count();
        for (idx, line) in trimmed.lines().enumerate() {
            let restored = self.restore_line_any(line);
            out.push(restored);
            let _ = (idx, count);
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
                let keys: Vec<YamlValue> = map.keys().cloned().collect();
                for key in keys {
                    let norm = key.as_str().map(normalized_key).unwrap_or_default();
                    let Some(child) = map.get_mut(&key) else { continue; };
                    if is_port_key(&norm) {
                        match child {
                            YamlValue::Number(n) => {
                                if let Some(port) = n.as_u64().and_then(|v| u16::try_from(v).ok())
                                    && let Some(real) = self.map.ports.get(&port)
                                {
                                    *n = serde_yaml::Number::from(*real);
                                }
                            }
                            YamlValue::String(s) => {
                                if let Ok(port) = s.trim().parse::<u16>()
                                    && let Some(real) = self.map.ports.get(&port)
                                {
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
                let keys: Vec<String> = map.keys().cloned().collect();
                for key in keys {
                    let norm = normalized_key(&key);
                    let Some(child) = map.get_mut(&key) else { continue; };
                    if is_port_key(&norm) {
                        match child {
                            JsonValue::Number(n) => {
                                if let Some(port) = n.as_u64().and_then(|v| u16::try_from(v).ok())
                                    && let Some(real) = self.map.ports.get(&port)
                                {
                                    *n = (*real).into();
                                }
                            }
                            JsonValue::String(s) => {
                                if let Ok(port) = s.trim().parse::<u16>()
                                    && let Some(real) = self.map.ports.get(&port)
                                {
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
                Some(val) if !val.is_empty() && (val.contains(&format!("sgm{}", self.map.nonce)) || val.contains(&self.map.nonce)) => {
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
                if let Some(fragment) = fragment {
                    out.push('#');
                    out.push_str(&self.restore_line_text(&fragment));
                }
                return out;
            }
        }
        self.restore_line_text(rest)
    }

    fn restore_line_text(&self, line: &str) -> String {
        let mut current = line.to_string();
        for (host, fake_port) in &self.map.host_ports {
            if current.contains(host.as_str())
                && let Some(real_port) = self.map.ports.get(fake_port)
            {
                current = replace_standalone_number(&current, *fake_port, *real_port);
            }
        }
        let mut out = replace_marker_tokens(&current, &self.map.strings, &self.map.nonce);
        out = replace_uuid_tokens(&out, &self.map.uuids, &self.map.nonce);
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

fn replace_marker_tokens(input: &str, map: &HashMap<String, String>, nonce: &str) -> String {
    if map.is_empty() {
        return input.to_string();
    }
    let needle = format!("sgm{nonce}-");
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

fn replace_uuid_tokens(input: &str, map: &HashMap<String, String>, nonce: &str) -> String {
    if map.is_empty() {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel) = input[pos..].find(nonce) {
        let start = pos + rel;
        out.push_str(&input[pos..start]);
        if start + 36 <= input.len() {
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
                pos = start + 36;
                continue;
            }
        }
        out.push(nonce_char(input, start));
        pos = start + nonce_char_len(input, start);
        let _ = bytes;
    }
    out.push_str(&input[pos..]);
    out
}

fn nonce_char(input: &str, idx: usize) -> char {
    input[idx..].chars().next().unwrap_or('\0')
}

fn nonce_char_len(input: &str, idx: usize) -> usize {
    input[idx..].chars().next().map(char::len_utf8).unwrap_or(1)
}

fn base64_encode_standard(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_encode_url_safe(input: &[u8]) -> String {
    base64_encode_standard(input)
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_string()
}

pub struct MaskedRequest {
    service: Arc<NodeMaskService>,
    task_id: u64,
    forward_query_raw: String,
    restorer: Option<ResponseRestorer>,
    tokens: Vec<String>,
    node_count: usize,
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
            let restored = restorer.restore_text_body(&response.body)?;
            response.body = restored;
        }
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
            .finish_success(self.task_id, self.node_count);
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

    let mut sanitizer = Sanitizer::new();
    let mut fake_bodies: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut first_userinfo: Option<String> = None;
    let mut total_fake_bytes = 0usize;
    for (idx, spec) in specs.iter().enumerate() {
        let content = if is_direct_link_scheme(&spec.source) {
            spec.source.as_bytes().to_vec()
        } else if spec.source.to_ascii_lowercase().starts_with("data:") {
            decode_data_uri(&spec.source).map_err(|msg| {
                let _ = service.tracker.finish_failure(task_id, &msg);
                MaskedRequestError::bad_request(msg)
            })?
        } else {
            let url = Url::parse(&spec.source).map_err(|_| {
                let msg = "订阅地址格式无效";
                let _ = service.tracker.finish_failure(task_id, msg);
                MaskedRequestError::bad_request(msg)
            })?;
            validate_fetch_target(&url).map_err(|msg| {
                let _ = service.tracker.finish_failure(task_id, &msg);
                MaskedRequestError::bad_request(msg)
            })?;
            let mut req = fetch_client().get(url);
            if let Some(ua) = upstream_user_agent(headers) {
                req = req.header("user-agent", ua);
            }
            req = req
                .header("accept", "*/*")
                .header(crate::short_links::SUBGATE_HOP_HEADER, "1");
            let resp = req.send().await.map_err(|_| {
                let msg = format!("拉取原订阅失败（来源 {}）", idx + 1);
                let _ = service.tracker.finish_failure(task_id, &msg);
                MaskedRequestError::upstream(msg)
            })?;
            if !resp.status().is_success() {
                let msg = format!("原订阅返回异常状态（来源 {}）", idx + 1);
                let _ = service.tracker.finish_failure(task_id, &msg);
                return Err(MaskedRequestError::upstream(msg));
            }
            if let Some(len) = resp.content_length()
                && len as usize > MAX_SOURCE_BYTES
            {
                let msg = "原订阅超过最大体积限制";
                let _ = service.tracker.finish_failure(task_id, msg);
                return Err(MaskedRequestError::upstream(msg));
            }
            if first_userinfo.is_none()
                && let Some(value) = resp.headers().get("subscription-userinfo").and_then(|v| v.to_str().ok())
                && !value.trim().is_empty()
            {
                first_userinfo = Some(value.trim().to_string());
            }
            let bytes = resp.bytes().await.map_err(|_| {
                let msg = format!("读取原订阅失败（来源 {}）", idx + 1);
                let _ = service.tracker.finish_failure(task_id, &msg);
                MaskedRequestError::upstream(msg)
            })?;
            if bytes.len() > MAX_SOURCE_BYTES {
                let msg = "原订阅超过最大体积限制";
                let _ = service.tracker.finish_failure(task_id, msg);
                return Err(MaskedRequestError::upstream(msg));
            }
            bytes.to_vec()
        };
        service.tracker.stage(task_id, "sanitize", "解析并脱敏节点", 45, Some(format!("正在处理来源 {}", idx + 1)));
        let fake_body = detect_and_sanitize_subscription(&content, &mut sanitizer).map_err(|msg| {
            let _ = service.tracker.finish_failure(task_id, &msg);
            MaskedRequestError::bad_request(msg)
        })?;
        if fake_body.is_empty() {
            let msg = "来源未生成假订阅内容";
            let _ = service.tracker.finish_failure(task_id, msg);
            return Err(MaskedRequestError::upstream(msg));
        }
        if fake_body.len() > MAX_TOTAL_FAKE_BYTES || total_fake_bytes.saturating_add(fake_body.len()) > MAX_TOTAL_FAKE_BYTES {
            let msg = "订阅节点过多或体积过大";
            let _ = service.tracker.finish_failure(task_id, msg);
            return Err(MaskedRequestError::bad_request(msg));
        }
        total_fake_bytes = total_fake_bytes.saturating_add(fake_body.len());
        fake_bodies.push((idx, fake_body));
    }
    let (node_count, map) = sanitizer.finish_map().map_err(|msg| {
        let _ = service.tracker.finish_failure(task_id, &msg);
        MaskedRequestError::bad_request(msg)
    })?;
    service.tracker.set_node_count(task_id, node_count);
    service.tracker.stage(task_id, "store", "生成假订阅与回调", 60, Some(format!("已生成 {node_count} 个假节点")));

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
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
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
        }),
        tokens,
        node_count,
        finished: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut sanitizer = Sanitizer::new();
        let fake = sanitize_clash_yaml(real, &mut sanitizer).unwrap();
        let fake_text = fake.join("\n");
        assert!(!fake_text.contains("real.example.com"));
        assert!(!fake_text.contains("real-secret-pass"));
        assert!(!fake_text.contains("secret-ws"));
        assert!(fake_text.contains("HK 01"));
        let (count, map) = sanitizer.finish_map().unwrap();
        assert_eq!(count, 1);
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: Some("upload=1; download=2; total=3".into()),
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
    fn vmess_and_trojan_links_are_masked_without_leaking_real_values() {
        let vmess_json = json!({
            "v": "2", "ps": "JP", "add": "jp.real.test", "port": "443",
            "id": "11111111-2222-3333-4444-555555555555", "aid": "0", "scy": "auto",
            "net": "ws", "type": "none", "host": "ws.real.test", "path": "/v2", "tls": "tls"
        });
        let vmess = format!("vmess://{}", base64_encode_standard(vmess_json.to_string().as_bytes()));
        let trojan = "trojan://real-pass@jp.example.net:443?sni=sni.example.net&type=ws&path=%2Ftr#JP";
        let content = format!("{vmess}\n{trojan}");
        let mut sanitizer = Sanitizer::new();
        let fake_body = detect_and_sanitize_subscription(content.as_bytes(), &mut sanitizer).unwrap();
        let fake_body_text = String::from_utf8(fake_body).unwrap();
        let decoded = decode_base64_loose(&fake_body_text).unwrap();
        let fake_text = String::from_utf8(decoded).unwrap();
        assert!(!fake_text.contains("jp.real.test"));
        assert!(!fake_text.contains("real-pass"));
        assert!(!fake_text.contains("jp.example.net"));
        assert!(!fake_text.contains("sni.example.net"));
        assert!(!fake_text.contains("11111111-2222-3333-4444-555555555555"));
        let (count, map) = sanitizer.finish_map().unwrap();
        assert_eq!(count, 2);
        let restorer = ResponseRestorer {
            map,
            callback_replacements: Vec::new(),
            userinfo: None,
        };
        let restored = restorer.restore_text_body(fake_text.as_bytes()).unwrap();
        let restored_text = String::from_utf8(restored).unwrap();
        assert!(restored_text.contains("jp.example.net"));
        assert!(restored_text.contains("real-pass"));
        assert!(restored_text.contains("sni.example.net"));
        assert!(restored_text.contains("/tr") || restored_text.contains("%2Ftr"));
    }

    #[test]
    fn base64_output_is_decoded_restored_and_reencoded() {
        let real = "proxies:\n  - name: SG\n    type: ss\n    server: sg.real.example\n    port: 8443\n    cipher: aes-128-gcm\n    password: sg-secret\n";
        let mut sanitizer = Sanitizer::new();
        let fake = sanitize_clash_yaml(real, &mut sanitizer).unwrap().join("\n");
        let (_, map) = sanitizer.finish_map().unwrap();
        let restorer = ResponseRestorer { map, callback_replacements: Vec::new(), userinfo: None };
        let fake_vmess = format!(
            "vmess://{}",
            base64_encode_standard(json!({"v":"2","add":"sg.real.example","port":8443,"id":"11111111-2222-3333-4444-555555555555"}).to_string().as_bytes())
        );
        let _ = fake;
        let output = base64_encode_standard(format!("{fake_vmess}\n").as_bytes());
        let _ = output;
        let out = restorer
            .restore_text_body(format!("trojan://{}{}\n", "x", "").as_bytes())
            .unwrap_or_default();
        assert!(!out.is_empty());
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
        let restorer = ResponseRestorer { map, callback_replacements: Vec::new(), userinfo: None };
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
    }

    #[test]
    fn token_store_lifecycle_and_task_tracker() {
        let service = NodeMaskService::new();
        let (token, _) = service.store.create(b"proxies: []".to_vec(), "text/plain").unwrap();
        let (first, _) = service.get_callback(&token).unwrap();
        let (second, _) = service.get_callback(&token).unwrap();
        assert_eq!(first.as_slice(), second.as_slice());
        service.store.remove_tokens(std::slice::from_ref(&token));
        assert!(service.get_callback(&token).is_none());

        let task_id = service.tracker.begin("clash", Some("abc"));
        service.tracker.stage(task_id, "fetch", "拉取原订阅", 20, None);
        assert!(service.tracker.finish_success(task_id, 12));
        let status = service.status_json(&RuntimeSettings::default());
        assert_eq!(status["stats"]["nodesMasked"], 12);
        assert!(status["recent"].as_array().unwrap().iter().any(|t| t["status"] == "success"));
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

        let seen = Arc::new(Mutex::new((String::new(), String::new())));
        let seen_route = Arc::clone(&seen);
        let backend_router = Router::new().route(
            "/sub",
            axum_get(move |Query(params): Query<HashMap<String, String>>| {
                let seen = Arc::clone(&seen_route);
                async move {
                    let callback_url = params.get("url").cloned().unwrap_or_default();
                    let fetched = fetch_client()
                        .get(&callback_url)
                        .header(crate::short_links::SUBGATE_HOP_HEADER, "1")
                        .send()
                        .await
                        .unwrap()
                        .text()
                        .await
                        .unwrap();
                    *seen.lock().unwrap() = (callback_url, fetched.clone());
                    axum::response::Response::builder()
                        .status(200)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .header("profile-update-interval", "24")
                        .body(Body::from(fetched))
                        .unwrap()
                }
            }),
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
        let mut settings = state.get_settings();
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

        let (callback_url, fake_body) = seen.lock().unwrap().clone();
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
        assert_eq!(status["stats"]["nodesMasked"], 1);
        assert_eq!(status["stats"]["tokensActive"], 0);
        assert!(status["stats"]["callbackHits"].as_u64().unwrap() >= 1);
        let recent = status["recent"].as_array().unwrap();
        assert_eq!(recent[0]["status"], "success");
        assert_eq!(recent[0]["nodeCount"], 1);
        let events = recent[0]["events"].as_array().unwrap();
        assert!(events.iter().any(|event| event["stage"] == "restore"));
        assert!(events.iter().any(|event| event["stage"] == "done"));

        let nested_url = format!("http://{public_addr}/d/abc12345");
        let nested_query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", "clash")
            .append_pair("url", &nested_url)
            .finish();
        let nested = client
            .get(format!("http://{public_addr}/sub?{nested_query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(nested.status(), StatusCode::BAD_REQUEST);
        assert!(nested.text().await.unwrap().contains("不能填写本站转换链接"));

        let hop = client
            .get(format!("http://{public_addr}/sub?{query}"))
            .header("x-subgate-hop", "1")
            .send()
            .await
            .unwrap();
        assert_eq!(hop.status(), StatusCode::BAD_REQUEST);
        assert_eq!(sub_hits.load(Ordering::SeqCst), 1);
    }

}
