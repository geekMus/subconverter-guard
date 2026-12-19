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
    pub timeline: Vec<TimeBucket>,
    pub top_domains: Vec<TopItem>,
    pub top_sub_ids: Vec<TopItem>,
    pub top_ips: Vec<TopItem>,
    pub top_targets: Vec<TopItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSettings {
    pub rate_limit_enabled: bool,
    pub rate_limit_max: u32,
    pub rate_limit_window_sec: u64,
    pub auto_ban_enabled: bool,
    pub auto_ban_threshold: u32,
    pub auto_ban_duration_min: i64,
    pub log_retention_days: i64,
    pub sub_id_params: Vec<String>,
    pub sub_id_regex: String,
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
}
