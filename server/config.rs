use std::env;
use std::path::PathBuf;

use crate::models::RuntimeSettings;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub upstream_url: String,
    pub upstream_token: String,
    pub upstream_timeout_ms: u64,
    pub admin_token: String,
    pub admin_auth_required: bool,
    pub session_ttl_hours: i64,
    pub db_path: String,
    pub trust_proxy: bool,
    pub trusted_proxies: Vec<String>,
    pub cleanup_interval_sec: u64,
    pub redirect_root_to_admin: bool,
    /// Optional Vite dev server origin (e.g. http://127.0.0.1:5173).
    /// When set, /admin requests are 302-redirected there instead of serving embedded assets.
    pub dev_frontend_url: Option<String>,
    pub default_settings: RuntimeSettings,
}

fn env_var(key: &str) -> Option<String> {
    env::var(key).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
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

fn parse_list(key: &str, fallback: &[&str]) -> Vec<String> {
    match env_var(key) {
        Some(v) => v
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        None => fallback.iter().map(|s| (*s).to_string()).collect(),
    }
}

impl ServerConfig {
    pub fn from_env() -> Self {
        let data_dir = env_var("DATA_DIR").unwrap_or_else(|| "data".to_string());
        let db_path = match env_var("DB_PATH") {
            Some(raw) if raw == ":memory:" => raw,
            Some(raw) => raw,
            None => PathBuf::from(&data_dir).join("guard.db").to_string_lossy().to_string(),
        };
        let admin_token = env_var("ADMIN_TOKEN").unwrap_or_default();

        let dev_frontend_url = env_var("DEV_FRONTEND_URL")
            .map(|v| v.trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());

        Self {
            host: env_var("HOST").unwrap_or_else(|| "0.0.0.0".to_string()),
            port: parse_u64("PORT", 8080, 0, 65535) as u16,
            upstream_url: env_var("UPSTREAM_URL")
                .unwrap_or_else(|| "http://127.0.0.1:25500".to_string())
                .trim_end_matches('/')
                .to_string(),
            upstream_token: env_var("UPSTREAM_TOKEN").unwrap_or_default(),
            upstream_timeout_ms: parse_u64("UPSTREAM_TIMEOUT_MS", 25_000, 1_000, 120_000),
            admin_auth_required: !admin_token.is_empty(),
            admin_token,
            session_ttl_hours: parse_i64("SESSION_TTL_HOURS", 24 * 7, 1, 24 * 90),
            db_path,
            trust_proxy: parse_bool("TRUST_PROXY", false),
            trusted_proxies: parse_list(
                "TRUSTED_PROXIES",
                &["127.0.0.1", "::1", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"],
            ),
            cleanup_interval_sec: parse_u64("CLEANUP_INTERVAL_SEC", 3600, 10, 86_400),
            redirect_root_to_admin: parse_bool("REDIRECT_ROOT_TO_ADMIN", true),
            dev_frontend_url,
            default_settings: RuntimeSettings {
                rate_limit_enabled: parse_bool("RATE_LIMIT_ENABLED", true),
                rate_limit_max: parse_u64("RATE_LIMIT_MAX", 60, 1, 100_000) as u32,
                rate_limit_window_sec: parse_u64("RATE_LIMIT_WINDOW_SEC", 60, 1, 3600),
                auto_ban_enabled: parse_bool("AUTO_BAN_ENABLED", false),
                auto_ban_threshold: parse_u64("AUTO_BAN_THRESHOLD", 120, 5, 100_000) as u32,
                auto_ban_duration_min: parse_i64("AUTO_BAN_DURATION_MIN", 60, 1, 60 * 24 * 365),
                log_retention_days: parse_i64("LOG_RETENTION_DAYS", 30, 1, 3650),
                sub_id_params: parse_list(
                    "SUB_ID_PARAMS",
                    &["id", "sub_id", "subid", "token", "sub", "key", "subscribe"],
                ),
                sub_id_regex: env_var("SUB_ID_REGEX").unwrap_or_default(),
            },
        }
    }
}
