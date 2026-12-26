use std::env;
use std::path::PathBuf;

use crate::models::{
    DEFAULT_AGG_REFRESH_MINUTES, DEFAULT_TRUSTED_PROXIES, RuntimeSettings,
    default_remote_config_tag_palette, default_remote_configs,
};

/// Fixed fallback administrator password used when ADMIN_PASSWORD is unset in release/Docker builds.
pub const DEFAULT_ADMIN_PASSWORD: &str = "password";

#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Public listener: exposes vanilla subconverter public endpoints (+ /version, /healthz).
    pub host: String,
    pub port: u16,
    /// Internal admin listener: serves /admin UI, /api/admin APIs and /metrics.
    pub admin_host: String,
    pub admin_port: u16,
    /// Optional initial admin console password (env: ADMIN_PASSWORD). When unset, AppState
    /// uses the persisted DB hash, the debug default `pw`, or the fixed default `password`.
    pub admin_password: Option<String>,
    /// Admin session lifetime in hours (env: SESSION_TTL_HOURS).
    pub session_ttl_hours: u64,
    pub upstream_timeout_ms: u64,
    pub db_path: String,
    pub cleanup_interval_sec: u64,
    pub redirect_root_to_admin: bool,
    /// Optional Vite dev server origin (e.g. http://127.0.0.1:27102).
    /// When set, /admin requests on the admin listener are 302-redirected there.
    pub dev_frontend_url: Option<String>,
    /// Optional public-page Vite dev server origin (e.g. http://127.0.0.1:27103).
    /// When set, "/" and "/ui/*" on the public listener are proxied there (hot reload).
    pub dev_public_url: Option<String>,
    pub secret_key: Option<String>,
    pub alert_webhook_url: Option<String>,
    pub alert_cooldown_sec: u64,
    /// GitHub Star 验证使用的 OAuth App Client ID（env: GITHUB_CLIENT_ID）。
    /// Device Flow 不需要 client secret，client ID 本身是公开值。
    pub github_client_id: Option<String>,
    /// GitHub Star 验证的目标仓库 owner/repo（env: GITHUB_REPOSITORY）。
    pub github_repo: Option<String>,
    /// Allow subscription/aggregation/webhook outbound requests to resolve to
    /// loopback or private networks (metadata and link-local remain blocked).
    pub allow_private_outbound: bool,
    /// Docker Engine endpoint (env: DOCKER_API_URL, then DOCKER_HOST). Supports
    /// unix:///var/run/docker.sock, npipe:////./pipe/docker_engine, tcp://, http(s)://.
    /// Empty means auto-detect /var/run/docker.sock (or /run/docker.sock) on Unix.
    pub docker_api_url: String,
    /// Docker network joined by managed converter containers (empty = auto-detect).
    pub docker_network: String,
    /// Legacy process-mode directory; only used to stop/clean old local processes during upgrade.
    pub converters_dir: String,
    pub converter_auto_update_check_sec: u64,
    pub default_settings: RuntimeSettings,
}

fn env_var(key: &str) -> Option<String> {
    env::var(key).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Debug/dev builds fall back to the well-known password `pw` when ADMIN_PASSWORD
/// is unset. Release builds (Docker/production) use `DEFAULT_ADMIN_PASSWORD` instead.
fn dev_default_admin_password() -> Option<String> {
    if cfg!(debug_assertions) {
        Some("pw".to_string())
    } else {
        None
    }
}

fn admin_password_from_env() -> Option<String> {
    env_var("ADMIN_PASSWORD").or_else(dev_default_admin_password)
}

fn parse_bool(key: &str, fallback: bool) -> bool {
    match env_var(key).map(|v| v.to_lowercase()).as_deref() {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => fallback,
    }
}

fn parse_u64(key: &str, fallback: u64, min: u64, max: u64) -> u64 {
    env_var(key)
        .and_then(|v| v.parse::<u64>().ok())
        .map(|n| n.clamp(min, max))
        .unwrap_or(fallback)
}

fn parse_i64(key: &str, fallback: i64, min: i64, max: i64) -> i64 {
    env_var(key)
        .and_then(|v| v.parse::<i64>().ok())
        .map(|n| n.clamp(min, max))
        .unwrap_or(fallback)
}

impl ServerConfig {
    pub fn outbound_policy(&self) -> crate::net_guard::OutboundPolicy {
        crate::net_guard::OutboundPolicy::from_allow_private(self.allow_private_outbound)
    }

    pub fn from_env() -> Self {
        let data_dir = env_var("DATA_DIR").unwrap_or_else(|| "data".to_string());
        let db_path = match env_var("DB_PATH") {
            Some(raw) if raw == ":memory:" => raw,
            Some(raw) => raw,
            None => PathBuf::from(&data_dir).join("subgate.db").to_string_lossy().to_string(),
        };

        let converters_dir = PathBuf::from(&data_dir)
            .join("converters")
            .to_string_lossy()
            .to_string();
        let dev_frontend_url = env_var("DEV_FRONTEND_URL")
            .map(|v| v.trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());
        let dev_public_url = env_var("DEV_PUBLIC_URL")
            .map(|v| v.trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());
        Self {
            host: env_var("HOST").unwrap_or_else(|| "0.0.0.0".to_string()),
            port: parse_u64("PORT", 27100, 0, 65535) as u16,
            admin_host: env_var("ADMIN_HOST").unwrap_or_else(|| "127.0.0.1".to_string()),
            admin_port: parse_u64("ADMIN_PORT", 27101, 1, 65535) as u16,
            admin_password: admin_password_from_env(),
            session_ttl_hours: parse_u64("SESSION_TTL_HOURS", 168, 1, 2160),
            upstream_timeout_ms: parse_u64("UPSTREAM_TIMEOUT_MS", 25_000, 1_000, 120_000),
            db_path,
            cleanup_interval_sec: parse_u64("CLEANUP_INTERVAL_SEC", 3600, 10, 86_400),
            redirect_root_to_admin: parse_bool("REDIRECT_ROOT_TO_ADMIN", true),
            dev_frontend_url,
            dev_public_url,
            secret_key: env_var("SUBGATE_SECRET_KEY"),
            alert_webhook_url: env_var("ALERT_WEBHOOK_URL"),
            alert_cooldown_sec: parse_u64("ALERT_COOLDOWN_SEC", 300, 10, 86_400),
            github_client_id: env_var("GITHUB_CLIENT_ID"),
            github_repo: env_var("GITHUB_REPOSITORY"),
            allow_private_outbound: parse_bool("SSRF_ALLOW_PRIVATE_NETWORKS", false),
            docker_api_url: env_var("DOCKER_API_URL")
                .or_else(|| env_var("DOCKER_HOST"))
                .unwrap_or_default(),
            docker_network: env_var("DOCKER_NETWORK").unwrap_or_default(),
            converters_dir,
            converter_auto_update_check_sec: parse_u64("CONVERTER_AUTO_UPDATE_CHECK_SEC", 60, 10, 3600),
            default_settings: RuntimeSettings {
                rate_limit_enabled: parse_bool("RATE_LIMIT_ENABLED", true),
                rate_limit_max: parse_u64("RATE_LIMIT_MAX", 60, 1, 100_000) as u32,
                rate_limit_window_sec: parse_u64("RATE_LIMIT_WINDOW_SEC", 60, 1, 3600),
                auto_ban_enabled: parse_bool("AUTO_BAN_ENABLED", false),
                auto_ban_threshold: parse_u64("AUTO_BAN_THRESHOLD", 120, 5, 100_000) as u32,
                auto_ban_duration_min: parse_i64("AUTO_BAN_DURATION_MIN", 60, 1, 60 * 24 * 365),
                log_retention_days: parse_i64("LOG_RETENTION_DAYS", 30, 1, 3650),
                log_max_rows: parse_i64("LOG_MAX_ROWS", 200_000, 1_000, 10_000_000),
                sub_id_rate_limit_enabled: parse_bool("SUB_ID_RATE_LIMIT_ENABLED", false),
                sub_id_rate_limit_max: parse_u64("SUB_ID_RATE_LIMIT_MAX", 120, 1, 100_000) as u32,
                sub_id_rate_limit_window_sec: parse_u64("SUB_ID_RATE_LIMIT_WINDOW_SEC", 60, 1, 3600),
                trust_proxy: false,
                trusted_proxies: DEFAULT_TRUSTED_PROXIES.to_string(),
                version_provider: env_var("VERSION_PROVIDER").unwrap_or_default(),
                brand_name: "Subgate".into(),
                brand_icon: String::new(),
                default_subscription_name: crate::naming::DEFAULT_TEMPLATE.into(),
                geo_mode: match env_var("GEO_MODE")
                    .unwrap_or_default()
                    .to_lowercase()
                    .as_str()
                {
                    "local" => "local",
                    "auto" => "auto",
                    "off" => "off",
                    _ => "online",
                }
                .into(),
                geo_local_db_path: env_var("GEO_LOCAL_DB_PATH").unwrap_or_default(),
                public_base_url: env_var("PUBLIC_BASE_URL").unwrap_or_default(),
                builtin_rules_enabled: parse_bool("BUILTIN_RULES_ENABLED", true),
                builtin_fetch_mode: match env_var("BUILTIN_FETCH_MODE")
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "self_hosted" => "self_hosted".into(),
                    "mirror" => "mirror".into(),
                    _ => "auto".into(),
                },
                region_policy_geo_fallback: parse_bool("REGION_POLICY_GEO_FALLBACK", true),
                region_policy_conflict: match env_var("REGION_POLICY_CONFLICT")
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "geo_first" => "geo_first".into(),
                    _ => "name_first".into(),
                },
                region_priority: env_var("REGION_PRIORITY")
                    .map(|raw| {
                        crate::regions::normalize_priority_codes(raw.split(','))
                            .unwrap_or_default()
                    })
                    .unwrap_or_default(),
                rule_postprocess: crate::region_policy::RulePostprocessProfile::default(),
                dynamic_rules: Vec::new(),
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
                node_mask_enabled: parse_bool("NODE_MASK_ENABLED", false),
                node_mask_public_base_url: env_var("NODE_MASK_PUBLIC_BASE_URL").unwrap_or_default(),
                agg_default_refresh_minutes: DEFAULT_AGG_REFRESH_MINUTES,
                proxy_mode: crate::net_proxy::PROXY_MODE_DIRECT.into(),
                proxy_url: String::new(),
                proxy_bypass: String::new(),
                mask_subscription_urls: true,
                star_gate: crate::star_gate::StarGateSettings {
                    client_id: env_var("GITHUB_CLIENT_ID").unwrap_or_default(),
                    repo: env_var("GITHUB_REPOSITORY").unwrap_or_default(),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_builds_use_pw_as_dev_admin_password() {
        assert_eq!(dev_default_admin_password(), Some("pw".into()));
    }

    #[test]
    fn release_default_admin_password_is_fixed() {
        assert_eq!(DEFAULT_ADMIN_PASSWORD, "password");
        assert!(DEFAULT_ADMIN_PASSWORD.len() >= 8);
    }
}
