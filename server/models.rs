use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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
    pub request_url: String,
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
    /// 请求经由本站短链时记录的短码
    pub short_code: Option<String>,
    /// 短链解析后的完整正常转换链接（仅在经由短链访问时记录）
    pub resolved_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewRequestLog {
    pub ts: i64,
    pub client_ip: String,
    pub user_agent: String,
    pub method: String,
    pub path: String,
    pub query_raw: String,
    pub request_url: String,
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
    pub short_code: Option<String>,
    pub resolved_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortLinkRecord {
    pub id: i64,
    pub code: String,
    pub target_path: String,
    pub note: String,
    pub ttl_days: i64,
    pub enabled: bool,
    pub expires_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_accessed_at: Option<i64>,
    pub access_count: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortLinkCreateInput {
    pub target_path: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub ttl_days: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortLinkPatch {
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub ttl_days: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicShortLinkCreateInput {
    pub target_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortLinkCreated {
    pub code: String,
    pub path: String,
    pub expires_at: i64,
    pub ttl_days: i64,
    /// true 表示复用了同一目标已存在的有效短链
    pub reused: bool,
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
    pub purged_cache_entries: i64,
    pub reclaimed_bytes: i64,
    pub vacuumed: bool,
    pub storage: StorageOverview,
}

pub const DEFAULT_TRUSTED_PROXIES: &str = "127.0.0.1,::1";
pub const MAX_REMOTE_CONFIGS: usize = 300;
pub const MAX_REMOTE_CONFIG_GROUP_CHARS: usize = 40;
pub const MAX_REMOTE_CONFIG_LABEL_CHARS: usize = 200;
pub const MAX_REMOTE_CONFIG_URL_CHARS: usize = 1024;
pub const MAX_REMOTE_CONFIG_TAGS: usize = 4;
pub const MAX_REMOTE_CONFIG_TAG_TEXT_CHARS: usize = 16;
pub const MAX_REMOTE_CONFIG_TAG_PALETTE: usize = 12;
pub const DEFAULT_REMOTE_CONFIG_TAG_PALETTE: &[&str] = &[
    "#2563eb",
    "#0d9488",
    "#16a34a",
    "#d97706",
    "#dc2626",
    "#7c3aed",
    "#db2777",
    "#64748b",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConfigTag {
    pub text: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConfigItem {
    pub group: String,
    pub label: String,
    pub url: String,
    #[serde(default)]
    pub tags: Vec<RemoteConfigTag>,
    /// 显式标记公开页默认配置；未标记任何项时回退到列表首项
    #[serde(default)]
    pub is_default: bool,
    /// 内置规则标识；存在时 URL 由服务端生成且不可手动修改或删除
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_id: Option<String>,
    /// 规则标识；存在时 URL 由服务端生成并指向规则路由
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_rule_id: Option<String>,
}

/// Default preset palette shown in rule-config tag color pickers.
pub fn default_remote_config_tag_palette() -> Vec<String> {
    DEFAULT_REMOTE_CONFIG_TAG_PALETTE
        .iter()
        .map(|color| (*color).to_string())
        .collect()
}

/// Normalize a #RGB / #RRGGBB color to lowercase #rrggbb.
pub fn normalize_hex_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#')?;
    let expanded = match hex.len() {
        3 => hex
            .chars()
            .flat_map(|ch| [ch.to_ascii_lowercase(), ch.to_ascii_lowercase()])
            .collect::<String>(),
        6 => hex.to_ascii_lowercase(),
        _ => return None,
    };
    if !expanded.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{expanded}"))
}

/// Trim, validate and de-duplicate the preset color palette for tag color pickers.
pub fn normalize_remote_config_tag_palette(colors: Vec<String>) -> Result<Vec<String>, String> {
    if colors.len() > MAX_REMOTE_CONFIG_TAG_PALETTE {
        return Err(format!(
            "标签预设色板最多 {MAX_REMOTE_CONFIG_TAG_PALETTE} 个颜色"
        ));
    }
    let mut normalized = Vec::with_capacity(colors.len());
    for (index, raw) in colors.into_iter().enumerate() {
        let Some(color) = normalize_hex_color(&raw) else {
            return Err(format!(
                "标签预设色板第 {} 个颜色无效，请使用 #RRGGBB 格式",
                index + 1
            ));
        };
        if !normalized.contains(&color) {
            normalized.push(color);
        }
    }
    if normalized.is_empty() {
        Ok(default_remote_config_tag_palette())
    } else {
        Ok(normalized)
    }
}

/// Built-in rule-config presets imported from sub-web-modify. Used when the
/// settings store has no saved remoteConfigs entry yet.
pub fn default_remote_configs() -> Vec<RemoteConfigItem> {
    serde_json::from_str(include_str!("default_remote_configs.json")).unwrap_or_default()
}

/// Trim and validate administrator-managed rule-config entries while
/// preserving their order. An explicit default flag may appear on any entry
/// (only the first flagged entry is kept); when none is flagged, the first
/// entry remains the public page fallback default.
pub fn normalize_remote_configs(
    items: Vec<RemoteConfigItem>,
) -> Result<Vec<RemoteConfigItem>, String> {
    if items.len() > MAX_REMOTE_CONFIGS {
        return Err(format!("规则配置最多 {MAX_REMOTE_CONFIGS} 项"));
    }
    let mut normalized = Vec::with_capacity(items.len());
    let mut default_seen = false;
    let mut builtin_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut dynamic_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (index, item) in items.into_iter().enumerate() {
        let number = index + 1;
        let is_default = item.is_default && !default_seen;
        if is_default {
            default_seen = true;
        }
        let group = item.group.trim();
        let label = item.label.trim();
        let builtin_id = item
            .builtin_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let dynamic_raw = item
            .dynamic_rule_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty());
        if builtin_id.is_some() && dynamic_raw.is_some() {
            return Err(format!(
                "规则配置第 {number} 项：内置规则与规则库规则不能同时指定"
            ));
        }
        let builtin_rule = match builtin_id {
            Some(id) => match crate::builtin_rules::rule_by_id(id) {
                Some(rule) => {
                    if !builtin_seen.insert(rule.id.to_string()) {
                        return Err(format!("规则配置第 {number} 项：内置规则不能重复添加"));
                    }
                    Some(rule)
                }
                None => {
                    return Err(format!("规则配置第 {number} 项：未知的内置规则"));
                }
            },
            None => None,
        };
        let dynamic_rule_id = match dynamic_raw {
            Some(id) => {
                if !crate::rule_center::is_valid_rule_id(id) {
                    return Err(format!("规则配置第 {number} 项：规则标识无效"));
                }
                if !dynamic_seen.insert(id.to_string()) {
                    return Err(format!("规则配置第 {number} 项：规则不能重复添加"));
                }
                Some(id.to_string())
            }
            None => None,
        };
        let url = match (builtin_rule, dynamic_rule_id.as_deref()) {
            (Some(rule), _) => rule.canonical_config_url(),
            (None, Some(id)) => crate::rule_center::dynamic_rule_canonical_url(id),
            _ => item.url.trim().to_string(),
        };
        let url = url.trim();
        if group.is_empty() {
            return Err(format!("规则配置第 {number} 项：请填写分组名称"));
        }
        if group.chars().count() > MAX_REMOTE_CONFIG_GROUP_CHARS {
            return Err(format!(
                "规则配置第 {number} 项：分组名称不能超过 {MAX_REMOTE_CONFIG_GROUP_CHARS} 个字符"
            ));
        }
        if group.chars().any(char::is_control) {
            return Err(format!("规则配置第 {number} 项：分组名称不能包含控制字符"));
        }
        if label.is_empty() {
            return Err(format!("规则配置第 {number} 项：请填写规则配置名称"));
        }
        if label.chars().count() > MAX_REMOTE_CONFIG_LABEL_CHARS {
            return Err(format!(
                "规则配置第 {number} 项：规则配置名称不能超过 {MAX_REMOTE_CONFIG_LABEL_CHARS} 个字符"
            ));
        }
        if label.chars().any(char::is_control) {
            return Err(format!("规则配置第 {number} 项：规则配置名称不能包含控制字符"));
        }
        if url.is_empty() {
            return Err(format!("规则配置第 {number} 项：请填写规则地址"));
        }
        if url.chars().count() > MAX_REMOTE_CONFIG_URL_CHARS {
            return Err(format!(
                "规则配置第 {number} 项：规则地址不能超过 {MAX_REMOTE_CONFIG_URL_CHARS} 个字符"
            ));
        }
        if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(format!(
                "规则配置第 {number} 项：规则地址中不能包含空格或控制字符"
            ));
        }
        let valid_url = url::Url::parse(url).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        });
        if !valid_url {
            return Err(format!(
                "规则配置第 {number} 项：规则地址需为有效的 http(s) 链接"
            ));
        }
        let mut tags = Vec::new();
        for tag in item.tags {
            let text = tag.text.trim();
            let color = tag.color.trim();
            if text.is_empty() && color.is_empty() {
                continue;
            }
            if tags.len() >= MAX_REMOTE_CONFIG_TAGS {
                return Err(format!(
                    "规则配置第 {number} 项：标签最多 {MAX_REMOTE_CONFIG_TAGS} 个"
                ));
            }
            if text.is_empty() {
                return Err(format!("规则配置第 {number} 项：标签文字不能为空"));
            }
            if text.chars().count() > MAX_REMOTE_CONFIG_TAG_TEXT_CHARS {
                return Err(format!(
                    "规则配置第 {number} 项：标签文字不能超过 {MAX_REMOTE_CONFIG_TAG_TEXT_CHARS} 个字符"
                ));
            }
            if text.chars().any(char::is_control) {
                return Err(format!(
                    "规则配置第 {number} 项：标签文字不能包含控制字符"
                ));
            }
            let Some(color) = normalize_hex_color(color) else {
                return Err(format!(
                    "规则配置第 {number} 项：标签颜色需为 #RRGGBB 格式"
                ));
            };
            if tags.iter().any(|existing: &RemoteConfigTag| existing.text == text) {
                continue;
            }
            tags.push(RemoteConfigTag {
                text: text.to_owned(),
                color,
            });
        }
        normalized.push(RemoteConfigItem {
            group: group.to_owned(),
            label: label.to_owned(),
            url: url.to_owned(),
            tags,
            is_default,
            builtin_id: builtin_rule.map(|rule| rule.id.to_string()),
            dynamic_rule_id,
        });
    }
    Ok(normalized)
}

/// Normalize rule-config entries and verify that any referenced rule
/// exists and is currently published.
pub fn normalize_remote_configs_with_rules(
    items: Vec<RemoteConfigItem>,
    dynamic_rules: &[crate::rule_center::DynamicRule],
) -> Result<Vec<RemoteConfigItem>, String> {
    let items = normalize_remote_configs(items)?;
    for (index, item) in items.iter().enumerate() {
        if let Some(id) = item.dynamic_rule_id.as_deref() {
            let exists = dynamic_rules
                .iter()
                .any(|rule| rule.id == id && rule.status == "published");
            if !exists {
                return Err(format!(
                    "规则配置第 {} 项：规则不存在或尚未发布",
                    index + 1
                ));
            }
        }
    }
    Ok(items)
}

pub const MAX_ANNOUNCEMENTS: usize = 20;
pub const MAX_ANNOUNCEMENT_TITLE_CHARS: usize = 120;
pub const MAX_ANNOUNCEMENT_CONTENT_CHARS: usize = 4_000;

/// 公开页公告。`revision` 不入库：公开接口按内容计算，供前端记住“已关闭”状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AnnouncementItem {
    pub id: String,
    pub title: String,
    pub content: String,
    /// info / success / warning / danger
    pub level: String,
    pub enabled: bool,
    pub dismissible: bool,
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
    pub updated_at: i64,
}

impl Default for AnnouncementItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            content: String::new(),
            level: "info".into(),
            enabled: true,
            dismissible: true,
            start_at: None,
            end_at: None,
            updated_at: 0,
        }
    }
}

fn announcement_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn announcement_level_rank(level: &str) -> u8 {
    match level {
        "danger" => 0,
        "warning" => 1,
        "success" => 3,
        _ => 2,
    }
}

/// 校验并规范化公告：丢弃完全空白的编辑行，补齐 id / 时间戳，限制级别与长度。
pub fn normalize_announcements(
    items: Vec<AnnouncementItem>,
) -> Result<Vec<AnnouncementItem>, String> {
    if items.len() > MAX_ANNOUNCEMENTS {
        return Err(format!("公告最多 {MAX_ANNOUNCEMENTS} 条"));
    }
    let now = announcement_now_ms();
    let mut normalized = Vec::with_capacity(items.len());
    let mut seen = std::collections::HashSet::new();
    for (index, item) in items.into_iter().enumerate() {
        let title = item.title.trim().to_string();
        let content = item.content.replace("\r\n", "\n").replace('\r', "\n");
        let content = content.trim().to_string();
        if title.is_empty() && content.is_empty() {
            continue;
        }
        if title.is_empty() {
            return Err("请填写公告标题".into());
        }
        if title.chars().count() > MAX_ANNOUNCEMENT_TITLE_CHARS {
            return Err(format!(
                "公告标题不能超过 {MAX_ANNOUNCEMENT_TITLE_CHARS} 个字符"
            ));
        }
        if title.chars().any(char::is_control) {
            return Err("公告标题不能包含控制字符".into());
        }
        if content.chars().count() > MAX_ANNOUNCEMENT_CONTENT_CHARS {
            return Err(format!(
                "公告内容不能超过 {MAX_ANNOUNCEMENT_CONTENT_CHARS} 个字符"
            ));
        }
        if content
            .chars()
            .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
        {
            return Err("公告内容不能包含控制字符".into());
        }
        let level = item.level.trim().to_ascii_lowercase();
        let level = if level.is_empty() {
            "info".to_string()
        } else if matches!(level.as_str(), "info" | "success" | "warning" | "danger") {
            level
        } else {
            return Err("公告级别无效（支持 info / success / warning / danger）".into());
        };
        if item.start_at.is_some_and(|ts| ts < 0) {
            return Err("公告开始时间无效".into());
        }
        if item.end_at.is_some_and(|ts| ts < 0) {
            return Err("公告结束时间无效".into());
        }
        if let (Some(start), Some(end)) = (item.start_at, item.end_at)
            && end <= start
        {
            return Err("公告结束时间必须晚于开始时间".into());
        }
        if !item.dismissible && item.end_at.is_none() {
            return Err("不可关闭的公告必须设置结束时间".into());
        }
        let mut id = item.id.trim().to_string();
        if id.is_empty()
            || id.chars().count() > 64
            || !id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            id = format!("ann-{now}-{}", index + 1);
        }
        let base = id.chars().take(48).collect::<String>();
        let mut suffix = 2;
        while !seen.insert(id.clone()) {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }
        normalized.push(AnnouncementItem {
            id,
            title,
            content,
            level,
            enabled: item.enabled,
            dismissible: item.dismissible,
            start_at: item.start_at,
            end_at: item.end_at,
            updated_at: if item.updated_at > 0 { item.updated_at } else { now },
        });
    }
    Ok(normalized)
}

/// 公开接口只暴露启用且在展示时间窗内的公告，并按严重级别排序。
pub fn active_announcements(
    items: &[AnnouncementItem],
    now: i64,
) -> Vec<&AnnouncementItem> {
    let mut active: Vec<&AnnouncementItem> = items
        .iter()
        .filter(|item| {
            item.enabled
                && item.start_at.is_none_or(|start| start <= now)
                && item.end_at.is_none_or(|end| end > now)
        })
        .collect();
    active.sort_by_key(|item| {
        (
            announcement_level_rank(&item.level),
            item.start_at.unwrap_or(0),
            item.updated_at,
        )
    });
    active
}

/// 公告内容指纹：内容或级别变化后，前端会重新展示已被关闭的同一条公告。
pub fn announcement_revision(item: &AnnouncementItem) -> String {
    let mut hasher = Sha256::new();
    hasher.update(item.title.as_bytes());
    hasher.update([0]);
    hasher.update(item.content.as_bytes());
    hasher.update([0]);
    hasher.update(item.level.as_bytes());
    hasher.update([0]);
    hasher.update([u8::from(item.dismissible)]);
    hasher.update(item.start_at.unwrap_or(-1).to_le_bytes());
    hasher.update(item.end_at.unwrap_or(-1).to_le_bytes());
    hex::encode(hasher.finalize())[..16].to_string()
}

/// 公开接口输出的公告：只含展示需要的字段，revision 由内容指纹计算。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PublicAnnouncement {
    pub id: String,
    pub title: String,
    pub content: String,
    pub level: String,
    pub dismissible: bool,
    /// 内容指纹：公告被编辑后 revision 变化，访客会重新看到已关闭的同一条公告
    pub revision: String,
    /// 定时公告的结束时间（毫秒）；长期公告为 None
    pub ends_at: Option<i64>,
}

/// 公开页当前应展示的公告：启用、处于生效时间窗内，按级别从高到低排序。
pub fn active_public_announcements(
    items: &[AnnouncementItem],
    now: i64,
) -> Vec<PublicAnnouncement> {
    active_announcements(items, now)
        .into_iter()
        .map(|item| PublicAnnouncement {
            id: item.id.clone(),
            title: item.title.clone(),
            content: item.content.clone(),
            level: item.level.clone(),
            dismissible: item.dismissible,
            revision: announcement_revision(item),
            ends_at: item.end_at,
        })
        .collect()
}

pub const DEFAULT_AGG_REFRESH_MINUTES: i64 = 360;
pub const MIN_AGG_REFRESH_MINUTES: i64 = 1;
pub const MAX_AGG_REFRESH_MINUTES: i64 = 525_600;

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
    /// 站点品牌名称（显示在侧栏、登录页、浏览器标题）
    pub brand_name: String,
    /// 站点品牌图标（空字符串表示使用内置默认图标，否则为图片 data URL）
    pub brand_icon: String,
    /// 归属地查询模式：online（在线接口）/ local（仅本地 MMDB）/ auto（本地优先，在线回退）/ off（仅显示已缓存数据）
    pub geo_mode: String,
    /// 本地 MaxMind MMDB 文件路径（GeoIP2 / GeoLite2 City 等）
    pub geo_local_db_path: String,
    /// 对外公开访问基址（用于内置规则地址与短链等对外链接）
    pub public_base_url: String,
    /// 是否启用项目内置规则及其网关后处理
    pub builtin_rules_enabled: bool,
    /// 内置规则静态基座的拉取方式：auto / self_hosted / mirror
    pub builtin_fetch_mode: String,
    /// 节点名称无法判断地区时是否使用服务器 IP 归属地补位
    pub region_policy_geo_fallback: bool,
    /// 名称信号与服务器归属地冲突时的处理策略：name_first / geo_first
    pub region_policy_conflict: String,
    /// 动态地区分组输出优先级（ISO2 代码列表，空表示使用内置顺序）
    pub region_priority: Vec<String>,
    /// 项目级规则后处理方案（基座来源、命名、选择器策略、自定义识别词、追加规则等）
    pub rule_postprocess: crate::region_policy::RulePostprocessProfile,
    /// 规则管理中创建与发布的规则
    pub dynamic_rules: Vec<crate::rule_center::DynamicRule>,
    /// 是否启用本站短链生成与 /d/<code> 访问
    pub short_link_enabled: bool,
    /// 新建短链的默认有效期（天）
    pub short_link_default_ttl_days: i64,
    /// 有效访问时是否自动顺延有效期
    pub short_link_sliding_renewal: bool,
    /// 公开页面/短链的对外基础地址（后台复制完整短链使用，留空则使用相对路径）
    pub short_link_public_base_url: String,
    /// 公开创建短链口的每 IP 每分钟次数上限
    pub short_link_create_per_minute: u32,
    /// 是否允许访问公开页（/、/ui/* 与 /api/public/config）
    pub public_page_enabled: bool,
    /// 是否允许访问公开订阅转换接口（/sub、/convert 等及依赖转换的短链入口）
    pub public_convert_enabled: bool,
    /// 是否允许访问公开聚合订阅（/agg/<token>）
    pub public_aggregation_enabled: bool,
    /// 公开页规则配置选项（分组、名称、地址、标签；列表第一项为默认选中项）
    pub remote_configs: Vec<RemoteConfigItem>,
    /// 公开页规则配置标签颜色选择器的预设色板（#rrggbb）
    pub remote_config_tag_palette: Vec<String>,
    /// 公开页公告（按严重级别排序展示，支持启用、定时与访客关闭）
    pub announcements: Vec<AnnouncementItem>,
    /// 是否启用节点脱敏模式（网关代拉真订阅，后端只接触假订阅）
    pub node_mask_enabled: bool,
    /// 节点脱敏模式回调基础地址（必须是后端可访问的 http(s)://域名[:端口]）
    pub node_mask_public_base_url: String,
    /// 订阅源默认自动刷新间隔（分钟），默认 360（6 小时）
    pub agg_default_refresh_minutes: i64,
    /// 网络出口模式：system（跟随系统环境变量代理）/ direct（强制直连）/ proxy（使用自定义代理）
    pub proxy_mode: String,
    /// 全局代理地址，支持 http / https / socks5 / socks5h
    pub proxy_url: String,
    /// 不使用代理的地址列表（域名、IP、CIDR，逗号或换行分隔）
    pub proxy_bypass: String,
    /// GitHub Star 验证配置（Device Flow；受保护功能默认为空，不限制既有功能）
    pub star_gate: crate::star_gate::StarGateSettings,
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
            brand_name: "Subgate".into(),
            brand_icon: String::new(),
            geo_mode: "online".into(),
            geo_local_db_path: String::new(),
            public_base_url: String::new(),
            builtin_rules_enabled: true,
            builtin_fetch_mode: "auto".into(),
            region_policy_geo_fallback: true,
            region_policy_conflict: "name_first".into(),
            region_priority: Vec::new(),
            rule_postprocess: crate::region_policy::RulePostprocessProfile::default(),
            dynamic_rules: crate::rule_center::default_dynamic_rules(),
            short_link_enabled: true,
            short_link_default_ttl_days: 90,
            short_link_sliding_renewal: true,
            short_link_public_base_url: String::new(),
            short_link_create_per_minute: 10,
            public_page_enabled: true,
            public_convert_enabled: true,
            public_aggregation_enabled: true,
            remote_configs: default_remote_configs(),
            remote_config_tag_palette: default_remote_config_tag_palette(),
            announcements: Vec::new(),
            node_mask_enabled: false,
            node_mask_public_base_url: String::new(),
            agg_default_refresh_minutes: DEFAULT_AGG_REFRESH_MINUTES,
            proxy_mode: crate::net_proxy::PROXY_MODE_DIRECT.into(),
            proxy_url: String::new(),
            proxy_bypass: String::new(),
            star_gate: crate::star_gate::StarGateSettings::default(),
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
    pub using_default_password: bool,
    pub expires_at: Option<i64>,
    pub version: String,
    pub brand_name: String,
    pub brand_icon: String,
}

// ---------------------------------------------------------------------------
// Multi-backend upstream pool
// ---------------------------------------------------------------------------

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
    /// manual | managed
    pub source: String,
    /// Backend adapter key (default: subconverter)
    pub adapter: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendUpsert {
    pub name: Option<String>,
    pub url: Option<String>,
    pub token: Option<String>,
    pub adapter: Option<String>,
    pub weight: Option<u32>,
    pub enabled: Option<bool>,
    pub drain: Option<bool>,
    pub timeout_ms: Option<u64>,
    pub tags: Option<String>,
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
    pub source: String,
    pub adapter: String,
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
        self
    }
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
    pub key: String,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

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

    #[test]
    fn default_remote_configs_cover_sub_web_modify_presets_and_validate_entries() {
        let defaults = default_remote_configs();
        assert_eq!(defaults.len(), 97);
        let groups: HashSet<&str> = defaults.iter().map(|item| item.group.as_str()).collect();
        assert_eq!(groups.len(), 8);
        assert_eq!(defaults[0].group, "内置配置");
        assert!(defaults[0].is_default);
        assert_eq!(defaults[0].builtin_id, None);
        assert_eq!(
            defaults[0].dynamic_rule_id.as_deref(),
            Some(crate::rule_center::DEFAULT_RULE_ID)
        );
        assert!(defaults[0].url.contains("subgate-default.ini"));
        assert_eq!(defaults[1].group, "CM规则");
        assert!(defaults[1].url.contains("ACL4SSR_Online.ini"));

        let normalized = normalize_remote_configs(vec![RemoteConfigItem {
            group: " 自定义 ".into(),
            label: " 示例 ".into(),
            url: " https://example.com/a.ini ".into(),
            tags: vec![
                RemoteConfigTag {
                    text: " 推荐 ".into(),
                    color: " #2F6BFF ".into(),
                },
                RemoteConfigTag {
                    text: "".into(),
                    color: "".into(),
                },
                RemoteConfigTag {
                    text: "推荐".into(),
                    color: "#000".into(),
                },
            ],
            is_default: true,
            builtin_id: None,
            dynamic_rule_id: None,
        }])
        .unwrap();
        assert_eq!(normalized[0].group, "自定义");
        assert_eq!(normalized[0].label, "示例");
        assert_eq!(normalized[0].url, "https://example.com/a.ini");
        assert_eq!(normalized[0].tags.len(), 1);
        assert_eq!(normalized[0].tags[0].text, "推荐");
        assert_eq!(normalized[0].tags[0].color, "#2f6bff");
        assert!(normalized[0].is_default);

        let multi_default = normalize_remote_configs(vec![
            RemoteConfigItem {
                group: "A".into(),
                label: "a".into(),
                url: "https://example.com/a.ini".into(),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "B".into(),
                label: "b".into(),
                url: "https://example.com/b.ini".into(),
                tags: vec![],
                is_default: true,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "C".into(),
                label: "c".into(),
                url: "https://example.com/c.ini".into(),
                tags: vec![],
                is_default: true,
                builtin_id: None,
                dynamic_rule_id: None,
            },
        ])
        .unwrap();
        assert_eq!(multi_default.len(), 3);
        assert_eq!(multi_default[0].group, "A");
        assert_eq!(multi_default[1].group, "B");
        assert_eq!(multi_default[2].group, "C");
        assert!(!multi_default[0].is_default);
        assert!(multi_default[1].is_default);
        assert!(!multi_default[2].is_default);

        for bad in [
            RemoteConfigItem {
                group: "".into(),
                label: "x".into(),
                url: "https://example.com/a.ini".into(),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "".into(),
                url: "https://example.com/a.ini".into(),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "x".into(),
                url: "ftp://example.com/a.ini".into(),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "x".into(),
                url: "not-a-url".into(),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "x".into(),
                url: "https://example.com/a b.ini".into(),
                tags: vec![],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "x".into(),
                url: "https://example.com/a.ini".into(),
                tags: vec![RemoteConfigTag {
                    text: "推荐".into(),
                    color: "red".into(),
                }],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "x".into(),
                url: "https://example.com/a.ini".into(),
                tags: vec![RemoteConfigTag {
                    text: "  ".into(),
                    color: "#fff".into(),
                }],
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
            RemoteConfigItem {
                group: "g".into(),
                label: "x".into(),
                url: "https://example.com/a.ini".into(),
                tags: (0..MAX_REMOTE_CONFIG_TAGS + 1)
                    .map(|index| RemoteConfigTag {
                        text: format!("t{index}"),
                        color: "#2563eb".into(),
                    })
                    .collect(),
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: None,
            },
        ] {
            assert!(normalize_remote_configs(vec![bad]).is_err());
        }
    }

    #[test]
    fn builtin_remote_config_entries_are_server_managed_and_unique() {
        let rule = crate::builtin_rules::rule_by_id(crate::builtin_rules::SUBGATE_ONLINE_FULL_CF_ID).unwrap();
        let mut item = crate::builtin_rules::builtin_remote_config_item(rule);
        let canonical = rule.canonical_config_url();
        item.url = "https://evil.example/override.ini".into();
        item.tags = vec![RemoteConfigTag { text: "推荐".into(), color: "#2563eb".into() }];
        let normalized = normalize_remote_configs(vec![item.clone()]).unwrap();
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0].url, canonical);
        assert_eq!(normalized[0].builtin_id.as_deref(), Some(rule.id));

        let err = normalize_remote_configs(vec![item.clone(), item]).unwrap_err();
        assert!(err.contains("内置规则不能重复添加"), "{err}");

        let mut unknown = crate::builtin_rules::builtin_remote_config_item(rule);
        unknown.builtin_id = Some("missing-rule".into());
        assert!(normalize_remote_configs(vec![unknown]).unwrap_err().contains("未知的内置规则"));
    }

    #[test]
    fn remote_config_tag_palette_normalizes_and_falls_back() {
        assert_eq!(normalize_hex_color("#ABC"), Some("#aabbcc".into()));
        assert_eq!(normalize_hex_color(" #2563EB "), Some("#2563eb".into()));
        assert_eq!(normalize_hex_color("2563eb"), None);
        assert_eq!(normalize_hex_color("#12345"), None);

        let palette = normalize_remote_config_tag_palette(vec![
            " #2563EB ".into(),
            "#abc".into(),
            "#2563eb".into(),
        ])
        .unwrap();
        assert_eq!(palette, vec!["#2563eb".to_string(), "#aabbcc".to_string()]);
        assert_eq!(
            normalize_remote_config_tag_palette(vec![]).unwrap(),
            default_remote_config_tag_palette()
        );
        assert!(normalize_remote_config_tag_palette(vec!["red".into()]).is_err());
        assert!(
            normalize_remote_config_tag_palette(
                (0..MAX_REMOTE_CONFIG_TAG_PALETTE + 1)
                    .map(|_| "#2563eb".to_string())
                    .collect()
            )
            .is_err()
        );
    }

    #[test]
    fn announcements_normalize_filter_and_revision() {
        let first = AnnouncementItem {
            id: "notice".into(),
            title: " 维护通知 ".into(),
            content: "今晚 23:00 维护\r\n请提前保存配置。".into(),
            level: "WARNING".into(),
            enabled: true,
            dismissible: true,
            start_at: Some(100),
            end_at: Some(200),
            updated_at: 0,
        };
        let disabled = AnnouncementItem {
            id: "off".into(),
            title: "已停用".into(),
            enabled: false,
            ..AnnouncementItem::default()
        };
        let normalized = normalize_announcements(vec![
            first,
            AnnouncementItem::default(),
            disabled,
        ])
        .unwrap();
        assert_eq!(normalized.len(), 2);
        assert_eq!(normalized[0].title, "维护通知");
        assert_eq!(normalized[0].content, "今晚 23:00 维护\n请提前保存配置。");
        assert_eq!(normalized[0].level, "warning");
        assert!(normalized[0].updated_at > 0);

        let active = active_announcements(&normalized, 150);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, "notice");
        assert!(active_announcements(&normalized, 250).is_empty());

        let revision = announcement_revision(&normalized[0]);
        let mut changed = normalized[0].clone();
        changed.content.push('!');
        assert_ne!(revision, announcement_revision(&changed));

        assert!(normalize_announcements(vec![AnnouncementItem {
            title: "无结束时间".into(),
            dismissible: false,
            ..AnnouncementItem::default()
        }])
        .is_err());
        assert!(normalize_announcements(vec![AnnouncementItem {
            title: "时间".into(),
            start_at: Some(2),
            end_at: Some(1),
            ..AnnouncementItem::default()
        }])
        .is_err());
        assert!(normalize_announcements(vec![AnnouncementItem {
            title: "x".repeat(MAX_ANNOUNCEMENT_TITLE_CHARS + 1),
            ..AnnouncementItem::default()
        }])
        .is_err());

        let duplicates = normalize_announcements(vec![
            AnnouncementItem {
                id: "same".into(),
                title: "A".into(),
                ..AnnouncementItem::default()
            },
            AnnouncementItem {
                id: "same".into(),
                title: "B".into(),
                ..AnnouncementItem::default()
            },
        ])
        .unwrap();
        assert_ne!(duplicates[0].id, duplicates[1].id);
    }
}

