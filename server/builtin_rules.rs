use std::collections::HashMap;
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

use crate::models::RuntimeSettings;

pub const BUILTIN_RULE_ROUTE_PREFIX: &str = "/__sg/rules/";
pub const SUBGATE_ONLINE_FULL_CF_ID: &str = "subgate-online-full-cf";
/// Reserved, non-resolvable origin used to identify the built-in rule when the
/// administrator has not configured a public base URL. The gateway rewrites the
/// `config` parameter to a backend-fetchable URL before forwarding.
pub const BUILTIN_RULE_CANONICAL_ORIGIN: &str = "https://rules.subgate.invalid";
pub const ACL4SSR_ONLINE_FULL_CF_SOURCE: &str =
    "https://raw.githubusercontent.com/cmliu/ACL4SSR/main/Clash/config/ACL4SSR_Online_Full_CF.ini";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Postprocessor {
    RegionPolicy,
}

pub struct BuiltinRule {
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub static_config: &'static str,
    pub upstream_source: &'static str,
    pub synced_at: &'static str,
    pub postprocessors: &'static [Postprocessor],
}

impl BuiltinRule {
    pub fn has_region_policy(&self) -> bool {
        self.postprocessors
            .iter()
            .any(|item| matches!(item, Postprocessor::RegionPolicy))
    }

    pub fn route_path(&self) -> String {
        format!("{}{}.ini", BUILTIN_RULE_ROUTE_PREFIX, self.id)
    }

    pub fn canonical_config_url(&self) -> String {
        format!("{}{}", BUILTIN_RULE_CANONICAL_ORIGIN, self.route_path())
    }
}

const ONLINE_FULL_CF_INI: &str = include_str!("builtin_rules/online_full_cf.ini");

static RULES: OnceLock<Vec<BuiltinRule>> = OnceLock::new();
static ASSET_HASHES: OnceLock<HashMap<&'static str, String>> = OnceLock::new();

pub fn all() -> &'static [BuiltinRule] {
    RULES
        .get_or_init(|| {
            vec![BuiltinRule {
                id: SUBGATE_ONLINE_FULL_CF_ID,
                group: crate::rule_center::DEFAULT_RULE_GROUP,
                label: crate::rule_center::DEFAULT_RULE_NAME,
                static_config: ONLINE_FULL_CF_INI,
                upstream_source: ACL4SSR_ONLINE_FULL_CF_SOURCE,
                synced_at: "2026-12-24",
                postprocessors: &[Postprocessor::RegionPolicy],
            }]
        })
        .as_slice()
}

pub fn rule_by_id(id: &str) -> Option<&'static BuiltinRule> {
    let id = id.trim();
    all().iter().find(|rule| rule.id == id)
}

pub fn asset_hash(rule: &BuiltinRule) -> &'static str {
    let hashes = ASSET_HASHES.get_or_init(|| {
        all().iter()
            .map(|rule| {
                let mut hasher = Sha256::new();
                hasher.update(rule.static_config.as_bytes());
                hasher.update(rule.synced_at.as_bytes());
                (rule.id, hex::encode(hasher.finalize()))
            })
            .collect()
    });
    hashes.get(rule.id).map(String::as_str).unwrap_or("")
}

/// Extract the built-in rule id from a request's `config` URL, accepting the
/// canonical marker URL, the self-hosted public URL, or a bare route path.
pub fn rule_from_config_url(config_url: &str) -> Option<&'static BuiltinRule> {
    let raw = config_url.trim();
    if raw.is_empty() {
        return None;
    }
    let path = if raw.starts_with('/') {
        raw.split(['?', '#']).next().unwrap_or(raw).to_string()
    } else {
        url::Url::parse(raw).ok()?.path().to_string()
    };
    let rest = path.strip_prefix(BUILTIN_RULE_ROUTE_PREFIX)?;
    let id = rest.strip_suffix(".ini")?;
    rule_by_id(id)
}

pub fn rule_from_route_path(path: &str) -> Option<&'static BuiltinRule> {
    rule_from_config_url(path)
}


/// Default built-in rule-config entry injected on fresh installs and merged
/// once into existing saved settings.
pub fn builtin_remote_config_item(rule: &BuiltinRule) -> crate::models::RemoteConfigItem {
    crate::models::RemoteConfigItem {
        group: rule.group.to_string(),
        label: rule.label.to_string(),
        url: rule.canonical_config_url(),
        tags: vec![crate::models::RemoteConfigTag {
            text: "推荐".to_string(),
            color: "#2563eb".to_string(),
        }],
        is_default: false,
        builtin_id: Some(rule.id.to_string()),
        dynamic_rule_id: None,
    }
}

fn self_hosted_url(rule: &BuiltinRule, settings: &RuntimeSettings) -> Option<String> {
    let base = settings.public_base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        None
    } else {
        Some(format!("{base}{}", rule.route_path()))
    }
}

/// URL handed to the upstream subconverter. Binds to the live backend service
/// (`node_mask_public_base_url` or the incoming request origin) when handling a
/// live request so an arbitrary/display-only `public_base_url` never breaks
/// rule fetching. In `auto` mode, loopback origins fall back to the mirrored
/// ACL4SSR preset so local dev with remote converters continues working.
pub fn upstream_fetch_url_for_request(
    rule: &BuiltinRule,
    settings: &RuntimeSettings,
    request_url: Option<&str>,
) -> String {
    if settings
        .rule_postprocess
        .base_source
        .eq_ignore_ascii_case("upstream")
    {
        let custom = settings.rule_postprocess.upstream_url.trim();
        if !custom.is_empty() {
            return custom.to_string();
        }
    }
    let route = rule.route_path();
    let callback_base = settings.node_mask_public_base_url.trim().trim_end_matches('/');
    let req_origin = request_url.and_then(crate::proxy::extract_url_origin);
    match settings.builtin_fetch_mode.trim().to_ascii_lowercase().as_str() {
        "mirror" => rule.upstream_source.to_string(),
        "self_hosted" => {
            if !callback_base.is_empty() {
                format!("{callback_base}{route}")
            } else if let Some(origin) = req_origin {
                format!("{origin}{route}")
            } else if request_url.is_none() {
                self_hosted_url(rule, settings)
                    .unwrap_or_else(|| rule.upstream_source.to_string())
            } else {
                rule.upstream_source.to_string()
            }
        }
        _ => {
            if !callback_base.is_empty() {
                format!("{callback_base}{route}")
            } else if let Some(origin) = req_origin {
                if !crate::proxy::is_loopback_origin(&origin) {
                    format!("{origin}{route}")
                } else {
                    rule.upstream_source.to_string()
                }
            } else if request_url.is_none() {
                self_hosted_url(rule, settings)
                    .unwrap_or_else(|| rule.upstream_source.to_string())
            } else {
                rule.upstream_source.to_string()
            }
        }
    }
}

#[cfg(test)]
pub fn upstream_fetch_url(rule: &BuiltinRule, settings: &RuntimeSettings) -> String {
    upstream_fetch_url_for_request(rule, settings, None)
}

/// URL exposed to the public page / generated subscription links.
pub fn public_config_url(rule: &BuiltinRule, settings: &RuntimeSettings) -> String {
    self_hosted_url(rule, settings).unwrap_or_else(|| rule.canonical_config_url())
}

pub fn normalize_fetch_mode(raw: &str) -> Result<String, String> {
    let mode = raw.trim().to_ascii_lowercase();
    match mode.as_str() {
        "" | "auto" => Ok("auto".to_string()),
        "self_hosted" | "mirror" => Ok(mode),
        _ => Err("内置规则拉取模式无效（支持 auto / self_hosted / mirror）".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_contains_online_full_cf_preset() {
        let rule = rule_by_id(SUBGATE_ONLINE_FULL_CF_ID).expect("rule");
        assert_eq!(rule.label, crate::rule_center::DEFAULT_RULE_NAME);
        assert!(rule.has_region_policy());
        assert!(rule.static_config.contains("custom_proxy_group=🚀 节点选择"));
        assert!(rule.static_config.contains("ruleset=🎯 全球直连"));
        assert_eq!(asset_hash(rule).len(), 64);
        assert_eq!(asset_hash(rule), asset_hash(rule));
    }

    #[test]
    fn config_url_roundtrips_canonical_and_route_paths() {
        let rule = rule_by_id(SUBGATE_ONLINE_FULL_CF_ID).unwrap_or(rule_by_id(SUBGATE_ONLINE_FULL_CF_ID).unwrap());
        let canonical = rule.canonical_config_url();
        assert_eq!(rule_from_config_url(&canonical).map(|r| r.id), Some(rule.id));
        let hosted = format!("https://sub.example.com{}", rule.route_path());
        assert_eq!(rule_from_config_url(&hosted).map(|r| r.id), Some(rule.id));
        assert_eq!(rule_from_config_url(&rule.route_path()).map(|r| r.id), Some(rule.id));
        assert!(rule_from_config_url("https://example.com/subgate.ini").is_none());
        assert!(rule_from_config_url("https://rules.subgate.invalid/__sg/rules/unknown.ini").is_none());
    }

    #[test]
    fn fetch_mode_selects_self_or_mirror_predictably() {
        let rule = rule_by_id(SUBGATE_ONLINE_FULL_CF_ID).unwrap();
        let defaults = RuntimeSettings::default();
        assert_eq!(upstream_fetch_url(rule, &defaults), rule.upstream_source);
        assert_eq!(public_config_url(rule, &defaults), rule.canonical_config_url());

        let hosted = RuntimeSettings {
            public_base_url: "https://sub.example.com/".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(
            upstream_fetch_url(rule, &hosted),
            format!("https://sub.example.com{}", rule.route_path())
        );
        assert_eq!(
            public_config_url(rule, &hosted),
            format!("https://sub.example.com{}", rule.route_path())
        );
        let mirror = RuntimeSettings {
            public_base_url: "https://sub.example.com/".into(),
            builtin_fetch_mode: "mirror".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(upstream_fetch_url(rule, &mirror), rule.upstream_source);
        let self_hosted = RuntimeSettings {
            public_base_url: "https://sub.example.com/".into(),
            builtin_fetch_mode: "self_hosted".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(
            upstream_fetch_url(rule, &self_hosted),
            format!("https://sub.example.com{}", rule.route_path())
        );
        let self_hosted_without_base = RuntimeSettings {
            builtin_fetch_mode: "self_hosted".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(
            upstream_fetch_url(rule, &self_hosted_without_base),
            rule.upstream_source
        );
        let mut custom = RuntimeSettings::default();
        custom.rule_postprocess.base_source = "upstream".into();
        custom.rule_postprocess.upstream_url = "https://example.com/custom.ini".into();
        assert_eq!(
            upstream_fetch_url(rule, &custom),
            "https://example.com/custom.ini"
        );
    }

    #[test]
    fn fetch_mode_for_request_ignores_bogus_public_base_url() {
        let rule = rule_by_id(SUBGATE_ONLINE_FULL_CF_ID).unwrap();
        let bogus = RuntimeSettings {
            public_base_url: "https://bogus-display.invalid/".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(
            upstream_fetch_url_for_request(rule, &bogus, Some("https://live.example.com/sub")),
            format!("https://live.example.com{}", rule.route_path())
        );
        assert_eq!(
            upstream_fetch_url_for_request(rule, &bogus, Some("http://127.0.0.1:27100/sub")),
            rule.upstream_source
        );
        let bogus_self_hosted = RuntimeSettings {
            public_base_url: "https://bogus-display.invalid/".into(),
            builtin_fetch_mode: "self_hosted".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(
            upstream_fetch_url_for_request(
                rule,
                &bogus_self_hosted,
                Some("http://127.0.0.1:27100/sub")
            ),
            format!("http://127.0.0.1:27100{}", rule.route_path())
        );
        let with_callback = RuntimeSettings {
            public_base_url: "https://bogus-display.invalid/".into(),
            node_mask_public_base_url: "http://host.docker.internal:27100/".into(),
            ..RuntimeSettings::default()
        };
        assert_eq!(
            upstream_fetch_url_for_request(rule, &with_callback, Some("http://127.0.0.1:27100/sub")),
            format!("http://host.docker.internal:27100{}", rule.route_path())
        );
    }

    #[test]
    fn fetch_mode_validation() {
        assert_eq!(normalize_fetch_mode("").unwrap(), "auto");
        assert_eq!(normalize_fetch_mode("SELF_HOSTED").unwrap(), "self_hosted");
        assert_eq!(normalize_fetch_mode("mirror").unwrap(), "mirror");
        assert!(normalize_fetch_mode("other").is_err());
    }
}
