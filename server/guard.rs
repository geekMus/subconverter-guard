use std::collections::HashMap;
use std::net::IpAddr;
use std::str::FromStr;
use std::sync::{Arc, Mutex, RwLock};

use ipnet::IpNet;
use url::Url;

use crate::db::{now_ms, GuardDatabase};
use crate::ip::{is_valid_cidr, is_valid_ip, normalize_ip};
use crate::models::{BlacklistEntry, BlacklistInput, BlacklistType, RequestAction, RuntimeSettings};
use crate::parser::ParsedSubRequest;

#[derive(Debug)]
pub struct GuardDecision {
    pub allowed: bool,
    pub action: RequestAction,
    pub status_code: u16,
    pub message: &'static str,
    pub matched_rule: Option<BlacklistEntry>,
}

pub fn validate_blacklist_pattern(rule_type: BlacklistType, pattern: &str) -> Option<&'static str> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return Some("规则内容不能为空");
    }
    match rule_type {
        BlacklistType::Ip => (!is_valid_ip(trimmed)).then_some("IP 地址格式不正确"),
        BlacklistType::Cidr => {
            (!is_valid_cidr(trimmed)).then_some("CIDR 网段格式不正确（例如 1.2.3.0/24）")
        }
        BlacklistType::Domain => (trimmed.contains('/') || trimmed.contains(' '))
            .then_some("域名不应包含协议或路径"),
        BlacklistType::Url | BlacklistType::SubId | BlacklistType::Ua => {
            (trimmed.chars().count() > 512).then_some("规则长度不能超过 512 个字符")
        }
    }
}

fn window_ms(secs: u64) -> i64 {
    secs.max(1)
        .saturating_mul(1000)
        .min(i64::MAX as u64) as i64
}

/// 预编译黑名单规则：归一化 IP / CIDR 与关键字小写化只在加载或变更时执行一次，
/// 请求热路径不再为每条规则重复分配与解析。
struct CompiledRule {
    entry: BlacklistEntry,
    pattern: String,
    pattern_lower: String,
    ip_norm: String,
    cidr: Option<IpNet>,
}

fn compile_rule(entry: BlacklistEntry) -> CompiledRule {
    let pattern = entry.pattern.trim().to_string();
    let (pattern_lower, ip_norm, cidr) = match entry.rule_type {
        BlacklistType::Ip => (String::new(), normalize_ip(&pattern), None),
        BlacklistType::Cidr => (
            String::new(),
            String::new(),
            pattern.parse::<IpNet>().ok(),
        ),
        BlacklistType::Domain => (
            pattern.trim_end_matches('.').to_ascii_lowercase(),
            String::new(),
            None,
        ),
        BlacklistType::Url | BlacklistType::Ua => {
            (pattern.to_lowercase(), String::new(), None)
        }
        BlacklistType::SubId => (String::new(), String::new(), None),
    };
    CompiledRule {
        entry,
        pattern,
        pattern_lower,
        ip_norm,
        cidr,
    }
}

struct RuleSet {
    rules: Vec<CompiledRule>,
    has_domain: bool,
    has_url: bool,
    has_ua: bool,
}

impl RuleSet {
    fn from_entries(entries: Vec<BlacklistEntry>) -> Self {
        let mut has_domain = false;
        let mut has_url = false;
        let mut has_ua = false;
        let rules: Vec<CompiledRule> = entries
            .into_iter()
            .map(|entry| {
                if entry.enabled && !entry.pattern.trim().is_empty() {
                    match entry.rule_type {
                        BlacklistType::Domain => has_domain = true,
                        BlacklistType::Url => has_url = true,
                        BlacklistType::Ua => has_ua = true,
                        _ => {}
                    }
                }
                compile_rule(entry)
            })
            .collect();
        Self {
            rules,
            has_domain,
            has_url,
            has_ua,
        }
    }
}

fn push_bucket(
    map: &mut HashMap<String, Vec<i64>>,
    key: &str,
    cutoff: i64,
    now: i64,
) -> usize {
    if let Some(bucket) = map.get_mut(key) {
        bucket.retain(|&t| t > cutoff);
        bucket.push(now);
        return bucket.len();
    }
    map.insert(key.to_string(), vec![now]);
    1
}

pub struct GuardEngine {
    db: Arc<GuardDatabase>,
    rules: RwLock<RuleSet>,
    rate_buckets: Mutex<HashMap<String, Vec<i64>>>,
    sub_id_buckets: Mutex<HashMap<String, Vec<i64>>>,
    short_link_buckets: Mutex<HashMap<String, Vec<i64>>>,
    auto_ban_strikes: Mutex<HashMap<String, Vec<i64>>>,
}

struct RuleMatchContext<'a> {
    norm_ip: &'a str,
    parsed: &'a ParsedSubRequest,
    lower_ua: Option<&'a str>,
    config_host: Option<&'a str>,
    urls_lower: Option<&'a [String]>,
}

impl GuardEngine {
    pub fn new(db: Arc<GuardDatabase>) -> Self {
        let initial = RuleSet::from_entries(db.list_blacklist(None, false).unwrap_or_default());
        Self {
            db,
            rules: RwLock::new(initial),
            rate_buckets: Mutex::new(HashMap::new()),
            sub_id_buckets: Mutex::new(HashMap::new()),
            short_link_buckets: Mutex::new(HashMap::new()),
            auto_ban_strikes: Mutex::new(HashMap::new()),
        }
    }

    pub fn reload(&self) {
        if let Ok(fresh) = self.db.list_blacklist(None, false)
            && let Ok(mut guard) = self.rules.write()
        {
            *guard = RuleSet::from_entries(fresh);
        }
    }

    pub fn evaluate(
        &self,
        client_ip: &str,
        user_agent: &str,
        parsed: &ParsedSubRequest,
        settings: &RuntimeSettings,
    ) -> GuardDecision {
        let now = now_ms();
        let norm_ip = normalize_ip(client_ip);

        // 1. Check blacklist rules
        let matched = {
            let ruleset = self.rules.read().expect("rules rwlock poisoned");
            let lower_ua = ruleset
                .has_ua
                .then(|| user_agent.to_lowercase());
            let config_host = ruleset.has_domain.then(|| {
                let trimmed = parsed.config_url.trim();
                if trimmed.is_empty() {
                    return String::new();
                }
                Url::parse(trimmed)
                    .ok()
                    .and_then(|url| {
                        url.host_str()
                            .map(|host| host.trim_end_matches('.').to_ascii_lowercase())
                    })
                    .unwrap_or_default()
            });
            let urls_lower = ruleset.has_url.then(|| {
                let mut urls: Vec<String> = parsed
                    .sub_urls
                    .iter()
                    .map(|url| url.to_lowercase())
                    .collect();
                urls.push(parsed.config_url.to_lowercase());
                urls
            });
            let ctx = RuleMatchContext {
                norm_ip: &norm_ip,
                parsed,
                lower_ua: lower_ua.as_deref(),
                config_host: config_host.as_deref(),
                urls_lower: urls_lower.as_deref(),
            };
            ruleset
                .rules
                .iter()
                .find(|rule| {
                    rule.entry.enabled
                        && rule.entry.expires_at.map(|e| e > now).unwrap_or(true)
                        && matches_rule(rule, &ctx)
                })
                .map(|rule| rule.entry.clone())
        };

        if let Some(rule) = matched {
            self.db.record_blacklist_hit(rule.id);
            return GuardDecision {
                allowed: false,
                action: RequestAction::Block,
                status_code: 403,
                message: "Forbidden by subgate blacklist",
                matched_rule: Some(rule),
            };
        }

        // 2. Sliding-window rate limiting
        if settings.rate_limit_enabled && !norm_ip.is_empty() && norm_ip != "unknown" {
            let window_ms = window_ms(settings.rate_limit_window_sec);
            let cutoff = now.saturating_sub(window_ms);
            let over_limit = {
                let mut map = self.rate_buckets.lock().expect("rate mutex poisoned");
                push_bucket(&mut map, &norm_ip, cutoff, now) as u32 > settings.rate_limit_max
            };

            if over_limit {
                if settings.auto_ban_enabled {
                    self.record_auto_ban_strike(&norm_ip, window_ms, now, settings);
                }
                return GuardDecision {
                    allowed: false,
                    action: RequestAction::Ratelimit,
                    status_code: 429,
                    message: "Too many requests",
                    matched_rule: None,
                };
            }
        }

        // 3. Per-subscription-ID sliding-window rate limiting
        if settings.sub_id_rate_limit_enabled && !parsed.sub_ids.is_empty() {
            let window_ms = window_ms(settings.sub_id_rate_limit_window_sec);
            let cutoff = now.saturating_sub(window_ms);
            let mut over_limit = false;
            if let Ok(mut map) = self.sub_id_buckets.lock() {
                for sub_id in &parsed.sub_ids {
                    if push_bucket(&mut map, sub_id, cutoff, now) as u32
                        > settings.sub_id_rate_limit_max
                    {
                        over_limit = true;
                    }
                }
            }
            if over_limit {
                return GuardDecision {
                    allowed: false,
                    action: RequestAction::Ratelimit,
                    status_code: 429,
                    message: "Too many requests for this subscription",
                    matched_rule: None,
                };
            }
        }

        GuardDecision {
            allowed: true,
            action: RequestAction::Allow,
            status_code: 200,
            message: "OK",
            matched_rule: None,
        }
    }

    /// Dedicated per-IP rate limit for public short link creation.
    pub fn allow_short_link_create(&self, client_ip: &str, settings: &RuntimeSettings) -> bool {
        let limit = settings.short_link_create_per_minute.max(1) as usize;
        let norm_ip = normalize_ip(client_ip);
        let key = if norm_ip.is_empty() || norm_ip == "unknown" {
            "unknown"
        } else {
            norm_ip.as_str()
        };
        let now = now_ms();
        let cutoff = now.saturating_sub(60_000);
        let mut map = self
            .short_link_buckets
            .lock()
            .expect("short link rate mutex poisoned");
        push_bucket(&mut map, key, cutoff, now) <= limit
    }

    fn record_auto_ban_strike(
        &self,
        norm_ip: &str,
        window_ms: i64,
        now: i64,
        settings: &RuntimeSettings,
    ) {
        let cutoff = now.saturating_sub(window_ms.max(600_000));
        let should_ban = {
            let mut map = self.auto_ban_strikes.lock().expect("strike mutex poisoned");
            let count = push_bucket(&mut map, norm_ip, cutoff, now);
            let triggered = count as u32 >= settings.auto_ban_threshold;
            if triggered {
                map.remove(norm_ip);
            }
            triggered
        };

        if should_ban && is_valid_ip(norm_ip) {
            let _ = self.db.upsert_blacklist(
                &BlacklistInput {
                    rule_type: BlacklistType::Ip,
                    pattern: norm_ip.to_string(),
                    reason: Some(format!(
                        "触发自动封禁（连续 {} 次触发频率限制）",
                        settings.auto_ban_threshold
                    )),
                    enabled: Some(true),
                    expires_in_minutes: Some(settings.auto_ban_duration_min),
                    expires_at: None,
                },
                "auto",
            );
            self.reload();
        }
    }

    pub fn prune_memory_buckets(&self, rate_window_sec: u64, sub_id_window_sec: u64) {
        let now = now_ms();
        let rate_cutoff = now.saturating_sub(window_ms(rate_window_sec));
        if let Ok(mut map) = self.rate_buckets.lock() {
            map.retain(|_, hits| {
                hits.retain(|&t| t > rate_cutoff);
                !hits.is_empty()
            });
        }
        let sub_id_cutoff = now.saturating_sub(window_ms(sub_id_window_sec));
        if let Ok(mut map) = self.sub_id_buckets.lock() {
            map.retain(|_, hits| {
                hits.retain(|&t| t > sub_id_cutoff);
                !hits.is_empty()
            });
        }
        if let Ok(mut map) = self.short_link_buckets.lock() {
            map.retain(|_, hits| {
                hits.retain(|&t| t > now.saturating_sub(60_000));
                !hits.is_empty()
            });
        }
        let strike_cutoff = now.saturating_sub(window_ms(rate_window_sec).max(600_000));
        if let Ok(mut map) = self.auto_ban_strikes.lock() {
            map.retain(|_, strikes| {
                strikes.retain(|&t| t > strike_cutoff);
                !strikes.is_empty()
            });
        }
    }
}

fn matches_rule(rule: &CompiledRule, ctx: &RuleMatchContext<'_>) -> bool {
    if rule.pattern.is_empty() {
        return false;
    }
    match rule.entry.rule_type {
        BlacklistType::Ip => rule.ip_norm == ctx.norm_ip,
        BlacklistType::Cidr => rule.cidr.as_ref().is_some_and(|net| {
            IpAddr::from_str(ctx.norm_ip)
                .ok()
                .is_some_and(|ip| net.contains(&ip))
        }),
        BlacklistType::Domain => {
            let lower_pat = rule.pattern_lower.as_str();
            let match_host = |host: &str| {
                let norm = host.trim_end_matches('.').to_ascii_lowercase();
                norm == lower_pat
                    || (norm.len() > lower_pat.len()
                        && norm.ends_with(lower_pat)
                        && norm.as_bytes()[norm.len() - lower_pat.len() - 1] == b'.')
            };
            if ctx.parsed.sub_domains.iter().any(|h| match_host(h)) {
                return true;
            }
            ctx.config_host.is_some_and(match_host)
        }
        BlacklistType::Url => ctx.urls_lower.is_some_and(|urls| {
            urls.iter().any(|url| url.contains(&rule.pattern_lower))
        }),
        BlacklistType::SubId => ctx.parsed.sub_ids.iter().any(|id| id == &rule.pattern),
        BlacklistType::Ua => ctx
            .lower_ua
            .is_some_and(|ua| ua.contains(&rule.pattern_lower)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_subscription_request;

    fn settings() -> RuntimeSettings {
        RuntimeSettings {
            rate_limit_enabled: true,
            rate_limit_max: 2,
            rate_limit_window_sec: 60,
            auto_ban_enabled: true,
            auto_ban_threshold: 4,
            auto_ban_duration_min: 30,
            log_retention_days: 30,
            ..RuntimeSettings::default()
        }
    }

    #[test]
    fn matches_all_blacklist_types() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        for (rule_type, pattern) in [
            (BlacklistType::Ip, "1.2.3.4"),
            (BlacklistType::Cidr, "10.20.0.0/16"),
            (BlacklistType::Domain, "evil.example"),
            (BlacklistType::Url, "secret-leak"),
            (BlacklistType::SubId, "bad_sub_id"),
            (BlacklistType::Ua, "badbot"),
        ] {
            db.upsert_blacklist(
                &BlacklistInput {
                    rule_type,
                    pattern: pattern.into(),
                    reason: None,
                    enabled: Some(true),
                    expires_in_minutes: None,
                    expires_at: None,
                },
                "manual",
            )
            .unwrap();
        }
        let guard = GuardEngine::new(db);
        let s = settings();
        let clean = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fgood.example%2Fsub%3Ftoken%3Dok",
        );

        assert_eq!(guard.evaluate("1.2.3.4", "curl", &clean, &s).action, RequestAction::Block);
        assert_eq!(guard.evaluate("10.20.5.9", "curl", &clean, &s).action, RequestAction::Block);
        assert_eq!(guard.evaluate("8.8.8.8", "MyBadBot/1.0", &clean, &s).action, RequestAction::Block);

        let evil_domain = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.evil.example%2Fapi",
        );
        assert_eq!(guard.evaluate("8.8.8.8", "curl", &evil_domain, &s).action, RequestAction::Block);

        let bad_url = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fgood.example%2Fsecret-leak%2F1",
        );
        assert_eq!(guard.evaluate("8.8.8.8", "curl", &bad_url, &s).action, RequestAction::Block);

        let bad_id = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fgood.example%2Fapi%3Ftoken%3Dbad_sub_id",
        );
        assert_eq!(guard.evaluate("8.8.8.8", "curl", &bad_id, &s).action, RequestAction::Block);
        assert!(guard.evaluate("8.8.8.8", "ClashMeta/1.0", &clean, &s).allowed);
    }

    #[test]
    fn rate_limits_and_auto_bans() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        let guard = GuardEngine::new(db.clone());
        let s = settings();
        let parsed = parse_subscription_request("/sub", "target=clash");

        assert!(guard.evaluate("203.0.113.5", "clash", &parsed, &s).allowed);
        assert!(guard.evaluate("203.0.113.5", "clash", &parsed, &s).allowed);
        // 自动封禁按“触发频率限制的次数”计数，默认阈值 4 需要连续 4 次 429 后才封禁。
        for _ in 0..4 {
            assert_eq!(
                guard.evaluate("203.0.113.5", "clash", &parsed, &s).action,
                RequestAction::Ratelimit
            );
        }
        assert_eq!(guard.evaluate("203.0.113.5", "clash", &parsed, &s).action, RequestAction::Block);

        let rules = db.list_blacklist(Some("ip"), true).unwrap();
        assert!(rules.iter().any(|r| r.pattern == "203.0.113.5" && r.created_by == "auto"));
    }

    #[test]
    fn sub_id_rate_limit_is_independent_per_subscription() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        let guard = GuardEngine::new(db);
        let s = RuntimeSettings {
            rate_limit_enabled: false,
            sub_id_rate_limit_enabled: true,
            sub_id_rate_limit_max: 1,
            sub_id_rate_limit_window_sec: 60,
            ..RuntimeSettings::default()
        };
        let a = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fa.example%2Fsub%3Ftoken%3Dtoken_a",
        );
        let b = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fb.example%2Fsub%3Ftoken%3Dtoken_b",
        );
        assert!(guard.evaluate("1.1.1.1", "ua", &a, &s).allowed);
        assert_eq!(guard.evaluate("2.2.2.2", "ua", &a, &s).action, RequestAction::Ratelimit);
        assert!(guard.evaluate("1.1.1.1", "ua", &b, &s).allowed);
        assert_eq!(guard.evaluate("3.3.3.3", "ua", &b, &s).action, RequestAction::Ratelimit);
    }

    #[test]
    fn memory_prune_preserves_long_rate_limit_windows() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        let guard = GuardEngine::new(db);
        let now = now_ms();
        let old = now - 20 * 60 * 1000;
        guard
            .rate_buckets
            .lock()
            .unwrap()
            .insert("203.0.113.9".into(), vec![old]);
        guard
            .sub_id_buckets
            .lock()
            .unwrap()
            .insert("token_long_window".into(), vec![old]);
        guard
            .rate_buckets
            .lock()
            .unwrap()
            .insert("203.0.113.11".into(), vec![old]);

        guard.prune_memory_buckets(3600, 3600);
        assert!(guard.rate_buckets.lock().unwrap().contains_key("203.0.113.9"));
        assert!(
            guard
                .sub_id_buckets
                .lock()
                .unwrap()
                .contains_key("token_long_window")
        );

        let s = RuntimeSettings {
            rate_limit_enabled: true,
            rate_limit_max: 1,
            rate_limit_window_sec: 3600,
            auto_ban_enabled: false,
            sub_id_rate_limit_enabled: true,
            sub_id_rate_limit_max: 1,
            sub_id_rate_limit_window_sec: 3600,
            ..RuntimeSettings::default()
        };
        let plain = parse_subscription_request("/sub", "target=clash");
        assert_eq!(
            guard.evaluate("203.0.113.9", "clash", &plain, &s).action,
            RequestAction::Ratelimit
        );
        let with_sub_id = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fa.example%2Fsub%3Ftoken%3Dtoken_long_window",
        );
        assert_eq!(
            guard
                .evaluate("203.0.113.10", "clash", &with_sub_id, &s)
                .action,
            RequestAction::Ratelimit
        );

        guard.prune_memory_buckets(60, 60);
        assert!(!guard.rate_buckets.lock().unwrap().contains_key("203.0.113.11"));
    }

    #[test]
    fn blocks_auto_detected_path_token_subscription_id() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        db.upsert_blacklist(
            &BlacklistInput {
                rule_type: BlacklistType::SubId,
                pattern: "f400c54473c8beec7f01289f70307269".into(),
                reason: None,
                enabled: Some(true),
                expires_in_minutes: None,
                expires_at: None,
            },
            "manual",
        )
        .unwrap();
        let guard = GuardEngine::new(db);
        let s = settings();
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fcdn.heiying.xyz%2Fheiying%2Ff400c54473c8beec7f01289f70307269",
        );
        assert_eq!(parsed.sub_ids, vec!["f400c54473c8beec7f01289f70307269"]);
        let decision = guard.evaluate("8.8.8.8", "clash-verge", &parsed, &s);
        assert_eq!(decision.action, RequestAction::Block);
        assert_eq!(
            decision.matched_rule.as_ref().map(|rule| rule.rule_type),
            Some(BlacklistType::SubId)
        );
    }
}
