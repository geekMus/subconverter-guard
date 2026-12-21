use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlacklistType {
    Ip,
    Cidr,
    Domain,
    Url,
    SubId,
    Ua,
}

impl BlacklistType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ip => "ip",
            Self::Cidr => "cidr",
            Self::Domain => "domain",
            Self::Url => "url",
            Self::SubId => "sub_id",
            Self::Ua => "ua",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ip" => Some(Self::Ip),
            "cidr" => Some(Self::Cidr),
            "domain" => Some(Self::Domain),
            "url" => Some(Self::Url),
            "sub_id" => Some(Self::SubId),
            "ua" => Some(Self::Ua),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestAction {
    Allow,
    Block,
    Ratelimit,
    Error,
}

impl RequestAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Block => "block",
            Self::Ratelimit => "ratelimit",
            Self::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "allow" => Self::Allow,
            "block" => Self::Block,
            "ratelimit" => Self::Ratelimit,
            _ => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendAction {
    Readconf,
    Refreshrules,
    Flushcache,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionUserInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expire: Option<u64>,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttemptRecord {
    pub backend_id: i64,
    pub backend_name: String,
    pub status: Option<u16>,
    pub latency_ms: u64,
    pub outcome: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestLogRecord {
    pub id: i64,
    pub ts: i64,
    pub client_ip: String,
    pub user_agent: String,
    pub method: String,
    pub path: String,
    pub query_raw: String,
    pub target: String,
    pub config_url: String,
    pub sub_urls: Vec<String>,
    pub sub_domains: Vec<String>,
    pub sub_ids: Vec<String>,
    pub status_code: u16,
    pub upstream_status: Option<u16>,
    pub latency_ms: u64,
    pub response_bytes: u64,
    pub action: RequestAction,
    pub matched_rule_id: Option<i64>,
    pub matched_rule_type: Option<BlacklistType>,
    pub matched_rule_value: Option<String>,
    pub error_message: Option<String>,
    pub userinfo: Option<SubscriptionUserInfo>,
    /// 后端响应是否为订阅配置："subscription" / "other"；无后端响应时为空
    pub response_kind: Option<String>,
    /// 后端订阅响应中的节点数量；非订阅响应或无法识别格式时为空
    pub node_count: Option<u32>,
    pub backend_id: Option<i64>,
    pub backend_name: Option<String>,
    pub attempt_count: i64,
    pub failover: bool,
    pub attempts: Vec<AttemptRecord>,
    pub cache_status: Option<String>,
    /// 命中的能力路由规则名称；未命中为空
    pub route_rule: Option<String>,
    /// 路由选择/降级原因摘要
    pub route_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewRequestLog {
    pub ts: i64,
    pub client_ip: String,
    pub user_agent: String,
    pub method: String,
    pub path: String,
    pub query_raw: String,
    pub target: String,
    pub config_url: String,
    pub sub_urls: Vec<String>,
    pub sub_domains: Vec<String>,
    pub sub_ids: Vec<String>,
    pub status_code: u16,
    pub upstream_status: Option<u16>,
    pub latency_ms: u64,
    pub response_bytes: u64,
    pub action: RequestAction,
    pub matched_rule_id: Option<i64>,
    pub matched_rule_type: Option<BlacklistType>,
    pub matched_rule_value: Option<String>,
    pub error_message: Option<String>,
    pub userinfo: Option<SubscriptionUserInfo>,
    /// 后端响应是否为订阅配置："subscription" / "other"；无后端响应时为空
    pub response_kind: Option<String>,
    /// 后端订阅响应中的节点数量；非订阅响应或无法识别格式时为空
    pub node_count: Option<u32>,
    pub backend_id: Option<i64>,
    pub backend_name: Option<String>,
    pub attempt_count: i64,
    pub failover: bool,
    pub attempts: Vec<AttemptRecord>,
    pub cache_status: Option<String>,
    pub route_rule: Option<String>,
    pub route_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlacklistEntry {
    pub id: i64,
    #[serde(rename = "type")]
    pub rule_type: BlacklistType,
    pub pattern: String,
    pub reason: String,
    pub enabled: bool,
    pub hit_count: i64,
    pub last_hit_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub created_by: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlacklistInput {
    #[serde(rename = "type")]
    pub rule_type: BlacklistType,
    pub pattern: String,
    pub reason: Option<String>,
    pub enabled: Option<bool>,
    pub expires_in_minutes: Option<i64>,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlacklistPatch {
    pub pattern: Option<String>,
    pub reason: Option<String>,
    pub enabled: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub expires_at: Option<Option<i64>>,
}

fn deserialize_double_option<'de, D>(deserializer: D) -> Result<Option<Option<i64>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeBucket {
    pub bucket_ts: i64,
    pub label: String,
    pub total: i64,
    pub blocked: i64,
    pub errors: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopItem {
    pub value: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardStats {
    pub window_hours: i64,
    pub total_requests: i64,
    pub today_requests: i64,
    pub blocked_requests: i64,
    pub ratelimited_requests: i64,
    pub error_requests: i64,
    pub unique_ips: i64,
    pub active_blacklist_rules: i64,
    pub avg_latency_ms: i64,
    pub failover_requests: i64,
    pub cache_hits: i64,
    pub timeline: Vec<TimeBucket>,
    pub top_domains: Vec<TopItem>,
    pub top_sub_ids: Vec<TopItem>,
    pub top_ips: Vec<TopItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStorageStats {
    pub total_logs: i64,
    pub oldest_ts: Option<i64>,
    pub newest_ts: Option<i64>,
    pub retention_days: i64,
    pub max_rows: i64,
    pub cleanup_interval_sec: u64,
    pub expired_logs: i64,
    pub over_limit_logs: i64,
    pub database_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageTableStat {
    pub key: String,
    pub rows: i64,
    pub bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageOverview {
    pub tables: Vec<StorageTableStat>,
    pub logical_bytes: i64,
    pub db_file_bytes: i64,
    pub wal_bytes: i64,
    pub shm_bytes: i64,
    pub disk_bytes: i64,
    pub free_bytes: i64,
    pub in_memory: bool,
    pub log_storage: LogStorageStats,
    pub cache_enabled: bool,
    pub cache_entries: i64,
    pub cache_max_entries: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageCleanupResult {
    pub cleared_request_logs: i64,
    pub cleared_audit_logs: i64,
    pub cleared_ip_geo: i64,
    pub cleared_snapshots: i64,
    pub purged_cache_entries: i64,
    pub reclaimed_bytes: i64,
    pub vacuumed: bool,
    pub storage: StorageOverview,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionSnapshotSummary {
    pub id: i64,
    pub sub_key: String,
    pub sub_id: String,
    pub sub_ids: Vec<String>,
    pub sub_domain: String,
    pub target: String,
    pub content_type: String,
    pub status_code: u16,
    pub backend_name: Option<String>,
    pub log_id: Option<i64>,
    pub sha256: String,
    pub original_bytes: i64,
    pub stored_bytes: i64,
    pub encoding: String,
    pub node_count: i64,
    pub parse_status: String,
    pub parser_error: Option<String>,
    pub parser_format: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub seen_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionNodeRecord {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: Option<u16>,
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionSnapshotDetail {
    pub snapshot: SubscriptionSnapshotSummary,
    pub nodes: Vec<SubscriptionNodeRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDiffSummary {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub unchanged: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotNodeChange {
    pub name: String,
    pub fields: Vec<String>,
    pub before: SubscriptionNodeRecord,
    pub after: SubscriptionNodeRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionSnapshotDiff {
    pub available: bool,
    pub message: String,
    pub current: SubscriptionSnapshotSummary,
    pub base: Option<SubscriptionSnapshotSummary>,
    pub summary: SnapshotDiffSummary,
    pub added: Vec<SubscriptionNodeRecord>,
    pub removed: Vec<SubscriptionNodeRecord>,
    pub changed: Vec<SnapshotNodeChange>,
}

pub const DEFAULT_TRUSTED_PROXIES: &str = "127.0.0.1,::1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuntimeSettings {
    pub rate_limit_enabled: bool,
    pub rate_limit_max: u32,
    pub rate_limit_window_sec: u64,
    pub auto_ban_enabled: bool,
    pub auto_ban_threshold: u32,
    pub auto_ban_duration_min: i64,
    pub log_retention_days: i64,
    pub log_max_rows: i64,
    pub sub_id_rate_limit_enabled: bool,
    pub sub_id_rate_limit_max: u32,
    pub sub_id_rate_limit_window_sec: u64,
    pub trust_proxy: bool,
    pub trusted_proxies: String,
    pub version_provider: String,
    /// 归属地查询模式：online（在线接口）/ local（仅本地 MMDB）/ auto（本地优先，在线回退）/ off（仅显示已缓存数据）
    pub geo_mode: String,
    /// 本地 MaxMind MMDB 文件路径（GeoIP2 / GeoLite2 City 等）
    pub geo_local_db_path: String,
    /// 是否自动保存可识别的订阅响应原文并解析节点
    pub snapshot_enabled: bool,
    /// 订阅快照最长保留天数
    pub snapshot_retention_days: i64,
    /// 订阅快照最大保留条数
    pub snapshot_max_count: i64,
    /// 订阅快照压缩存储总容量上限（MB）
    pub snapshot_max_total_mb: i64,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            rate_limit_enabled: true,
            rate_limit_max: 60,
            rate_limit_window_sec: 60,
            auto_ban_enabled: false,
            auto_ban_threshold: 120,
            auto_ban_duration_min: 60,
            log_retention_days: 30,
            log_max_rows: 200_000,
            sub_id_rate_limit_enabled: false,
            sub_id_rate_limit_max: 120,
            sub_id_rate_limit_window_sec: 60,
            trust_proxy: false,
            trusted_proxies: DEFAULT_TRUSTED_PROXIES.to_string(),
            version_provider: String::new(),
            geo_mode: "online".into(),
            geo_local_db_path: String::new(),
            snapshot_enabled: true,
            snapshot_retention_days: 30,
            snapshot_max_count: 1000,
            snapshot_max_total_mb: 200,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendStatus {
    pub online: bool,
    pub upstream_url: String,
    pub version: Option<String>,
    pub latency_ms: Option<u64>,
    pub has_upstream_token: bool,
    pub error: Option<String>,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginatedResponse<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthState {
    pub authenticated: bool,
    pub auth_required: bool,
    pub expires_at: Option<i64>,
    pub version: String,
}

// ---------------------------------------------------------------------------
// Multi-backend upstream pool
// ---------------------------------------------------------------------------

fn normalize_cap_tokens(list: Vec<String>, max_items: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in list {
        let cleaned: String = raw
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '*' | '&' | '=' | '+' | ':'))
            .take(48)
            .collect();
        if cleaned.is_empty() || out.contains(&cleaned) {
            continue;
        }
        out.push(cleaned);
        if out.len() >= max_items {
            break;
        }
    }
    out
}

/// 后端转换能力画像；targets/features 为空表示未配置能力（兼容旧后端）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BackendCapabilities {
    pub targets: Vec<String>,
    pub features: Vec<String>,
    pub verified: bool,
    /// manual | catalog | adapter | probe
    pub source: String,
}

impl BackendCapabilities {
    pub fn normalized(mut self) -> Self {
        self.targets = normalize_cap_tokens(self.targets, 32);
        self.features = normalize_cap_tokens(self.features, 64);
        self.source = self.source.trim().to_ascii_lowercase();
        if !matches!(self.source.as_str(), "manual" | "catalog" | "adapter" | "probe") {
            self.source = "manual".into();
        }
        self
    }

    pub fn is_unconfigured(&self) -> bool {
        self.targets.is_empty() && self.features.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct QueryPairMatch {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingRuleMatch {
    pub targets: Vec<String>,
    pub path_prefix: String,
    pub query_keys: Vec<String>,
    pub query_contains: Vec<QueryPairMatch>,
    pub sub_id_contains: String,
    pub domain_contains: String,
    pub user_agent_contains: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingRuleAction {
    /// 严格匹配能力中的 target（未配置能力的后端需要 allowUnconfigured）
    pub require_target: bool,
    pub require_features: Vec<String>,
    pub allowed_backends: Vec<i64>,
    pub required_tags: Vec<String>,
    /// 是否允许未配置能力画像的后端满足该规则
    pub allow_unconfigured: bool,
    /// 规则没有可用后端时是否退回其他普通候选后端
    pub fallback_any: bool,
}

impl Default for RoutingRuleAction {
    fn default() -> Self {
        Self {
            require_target: false,
            require_features: Vec::new(),
            allowed_backends: Vec::new(),
            required_tags: Vec::new(),
            allow_unconfigured: false,
            fallback_any: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(rename = "match")]
    pub matcher: RoutingRuleMatch,
    pub action: RoutingRuleAction,
}

impl Default for RoutingRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            matcher: RoutingRuleMatch::default(),
            action: RoutingRuleAction::default(),
        }
    }
}

impl RoutingRule {
    pub fn normalized(mut self, index: usize) -> Self {
        self.id = self.id.trim().chars().take(64).collect();
        if self.id.is_empty() {
            self.id = format!("rule-{}", index + 1);
        }
        self.name = self.name.trim().chars().take(80).collect();
        if self.name.is_empty() {
            self.name = format!("规则 {}", index + 1);
        }
        self.matcher.targets = normalize_cap_tokens(self.matcher.targets, 32);
        self.matcher.path_prefix = self.matcher.path_prefix.trim().chars().take(120).collect();
        self.matcher.query_keys = normalize_cap_tokens(self.matcher.query_keys, 32);
        self.matcher.query_contains = self
            .matcher
            .query_contains
            .into_iter()
            .filter_map(|item| {
                let key = item.key.trim().to_ascii_lowercase();
                let value = item.value.trim().chars().take(200).collect::<String>();
                (!key.is_empty()).then_some(QueryPairMatch { key, value })
            })
            .take(32)
            .collect();
        self.matcher.sub_id_contains = self.matcher.sub_id_contains.trim().chars().take(120).collect();
        self.matcher.domain_contains = self.matcher.domain_contains.trim().to_ascii_lowercase().chars().take(120).collect();
        self.matcher.user_agent_contains = self.matcher.user_agent_contains.trim().chars().take(160).collect();
        self.action.require_features = normalize_cap_tokens(self.action.require_features, 32);
        self.action.allowed_backends = self.action.allowed_backends.into_iter().filter(|id| *id > 0).take(64).collect();
        self.action.required_tags = normalize_cap_tokens(self.action.required_tags, 16);
        self
    }
}

#[derive(Debug, Clone)]
pub struct BackendRecord {
    pub id: i64,
    pub name: String,
    pub url: String,
    /// Raw stored token (may be encrypted with "enc:v1:" prefix).
    pub token: String,
    pub weight: u32,
    pub enabled: bool,
    pub drain: bool,
    pub timeout_ms: Option<u64>,
    pub tags: String,
    pub engine: String,
    pub capabilities: BackendCapabilities,
    /// manual | managed
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendUpsert {
    pub name: Option<String>,
    pub url: Option<String>,
    pub token: Option<String>,
    pub weight: Option<u32>,
    pub enabled: Option<bool>,
    pub drain: Option<bool>,
    pub timeout_ms: Option<u64>,
    pub tags: Option<String>,
    pub engine: Option<String>,
    pub capabilities: Option<BackendCapabilities>,
}

/// Backend as exposed to the admin UI. Tokens are never returned.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendView {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub has_token: bool,
    pub weight: u32,
    pub enabled: bool,
    pub drain: bool,
    pub timeout_ms: Option<u64>,
    pub tags: String,
    pub engine: String,
    pub capabilities: BackendCapabilities,
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub online: bool,
    pub circuit: String,
    pub version: Option<String>,
    pub probe_latency_ms: Option<u64>,
    pub ewma_latency_ms: Option<u64>,
    pub consecutive_failures: u32,
    pub last_error: Option<String>,
    pub checked_at: Option<i64>,
    pub active_requests: u64,
    pub requests: u64,
    pub successes: u64,
    pub failures: u64,
    pub failovers_out: u64,
    pub failovers_in: u64,
    pub hourly: Vec<BackendHourBucket>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendHourBucket {
    pub ts: i64,
    pub requests: u64,
    pub failures: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolSummary {
    pub total: usize,
    pub enabled: usize,
    pub healthy: usize,
    pub open_circuit: usize,
    pub draining: usize,
    pub active_requests: u64,
    pub strategy: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendListResponse {
    pub items: Vec<BackendView>,
    pub summary: PoolSummary,
    pub routing: RoutingSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingSettings {
    /// weighted_rr | least_latency | sticky
    pub strategy: String,
    pub max_attempts: u32,
    pub attempt_timeout_ms: u64,
    pub total_timeout_ms: u64,
    pub probe_interval_sec: u64,
    pub failure_threshold: u32,
    pub cooldown_sec: u64,
    /// sub_id | url | ip
    pub sticky_key: String,
    pub canary_backend_id: Option<i64>,
    pub canary_percent: u8,
    pub cache_enabled: bool,
    pub cache_ttl_sec: u64,
    pub cache_max_entries: u32,
    pub cache_max_body_bytes: u64,
    pub cache_stale_if_error: bool,
    /// 是否启用基于后端能力画像的候选过滤
    pub capability_filter_enabled: bool,
    /// 有序路由规则（先匹配先生效）
    pub rules: Vec<RoutingRule>,
}

impl Default for RoutingSettings {
    fn default() -> Self {
        Self {
            strategy: "weighted_rr".into(),
            max_attempts: 2,
            attempt_timeout_ms: 10_000,
            total_timeout_ms: 25_000,
            probe_interval_sec: 15,
            failure_threshold: 3,
            cooldown_sec: 30,
            sticky_key: "sub_id".into(),
            canary_backend_id: None,
            canary_percent: 0,
            cache_enabled: false,
            cache_ttl_sec: 60,
            cache_max_entries: 512,
            cache_max_body_bytes: 2 * 1024 * 1024,
            cache_stale_if_error: true,
            capability_filter_enabled: true,
            rules: Vec::new(),
        }
    }
}

impl RoutingSettings {
    pub fn normalized(mut self) -> Self {
        if !matches!(
            self.strategy.as_str(),
            "weighted_rr" | "least_latency" | "sticky"
        ) {
            self.strategy = "weighted_rr".into();
        }
        if !matches!(self.sticky_key.as_str(), "sub_id" | "url" | "ip") {
            self.sticky_key = "sub_id".into();
        }
        self.max_attempts = self.max_attempts.clamp(1, 5);
        self.attempt_timeout_ms = self.attempt_timeout_ms.clamp(500, 120_000);
        self.total_timeout_ms = self
            .total_timeout_ms
            .clamp(self.attempt_timeout_ms, 600_000);
        self.probe_interval_sec = self.probe_interval_sec.clamp(5, 3600);
        self.failure_threshold = self.failure_threshold.clamp(1, 100);
        self.cooldown_sec = self.cooldown_sec.clamp(1, 3600);
        self.canary_percent = self.canary_percent.min(100);
        self.cache_ttl_sec = self.cache_ttl_sec.clamp(1, 86_400);
        self.cache_max_entries = self.cache_max_entries.clamp(1, 10_000);
        self.cache_max_body_bytes = self.cache_max_body_bytes.clamp(1024, 64 * 1024 * 1024);
        let normalized: Vec<RoutingRule> = self
            .rules
            .into_iter()
            .take(64)
            .enumerate()
            .map(|(index, rule)| rule.normalized(index))
            .collect();
        let mut seen_ids = std::collections::HashSet::new();
        let mut rules = Vec::with_capacity(normalized.len());
        for (index, mut rule) in normalized.into_iter().enumerate() {
            if !seen_ids.insert(rule.id.clone()) {
                rule.id = format!("{}-{}", rule.id, index + 1);
                seen_ids.insert(rule.id.clone());
            }
            rules.push(rule);
        }
        self.rules = rules;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RouteDemand {
    pub target: String,
    pub path: String,
    pub derived_features: Vec<String>,
    pub query_keys: Vec<String>,
    pub query: std::collections::BTreeMap<String, Vec<String>>,
    pub sub_id: Option<String>,
    pub domains: Vec<String>,
    pub user_agent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteSimulationCandidate {
    pub backend_id: i64,
    pub name: String,
    pub engine: String,
    pub enabled: bool,
    pub drain: bool,
    pub online: bool,
    pub eligible: bool,
    pub reasons: Vec<String>,
    pub capabilities: BackendCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteSimulationResult {
    pub demand: RouteDemand,
    pub matched_rule: Option<RoutingRule>,
    pub rule_fallback: bool,
    pub selected_backend_id: Option<i64>,
    pub selected_backend_name: Option<String>,
    pub candidates: Vec<RouteSimulationCandidate>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub enabled: bool,
    pub entries: usize,
    pub max_entries: u32,
    pub hits: u64,
    pub misses: u64,
    pub coalesced: u64,
    pub stale_hits: u64,
    pub evictions: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IpGeoInfo {
    pub ip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asn: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postal_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub special: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogRecord {
    pub id: i64,
    pub ts: i64,
    pub actor: String,
    pub ip: String,
    pub action: String,
    pub target: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionInsight {
    pub sub_id: String,
    pub sub_urls: Vec<String>,
    pub requests: i64,
    pub node_count: Option<u32>,
    pub latest_log_id: i64,
    pub first_seen: i64,
    pub last_seen: i64,
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<u64>,
    pub domains: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertTestBody {
    pub url: String,
    pub target: Option<String>,
    pub config: Option<String>,
    pub backend_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertTestResponse {
    pub ok: bool,
    pub status: u16,
    pub latency_ms: u64,
    pub backend_id: Option<i64>,
    pub backend_name: Option<String>,
    pub attempts: Vec<AttemptRecord>,
    pub content_type: Option<String>,
    pub body_bytes: usize,
    pub preview: String,
}

#[cfg(test)]
mod tests {
    use super::RoutingSettings;

    #[test]
    fn routing_timeout_limits_allow_two_minutes_attempt_and_ten_minutes_total() {
        let routing = RoutingSettings {
            attempt_timeout_ms: 120_000,
            total_timeout_ms: 600_000,
            ..RoutingSettings::default()
        }
        .normalized();
        assert_eq!(routing.attempt_timeout_ms, 120_000);
        assert_eq!(routing.total_timeout_ms, 600_000);

        let clamped = RoutingSettings {
            attempt_timeout_ms: 999_999,
            total_timeout_ms: 999_999,
            ..RoutingSettings::default()
        }
        .normalized();
        assert_eq!(clamped.attempt_timeout_ms, 120_000);
        assert_eq!(clamped.total_timeout_ms, 600_000);
    }
}

