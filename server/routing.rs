use std::collections::BTreeMap;

use crate::models::{BackendCapabilities, RouteDemand, RoutingRule, RoutingSettings};
use crate::parser::ParsedSubRequest;
use crate::upstream::Backend;


/// 内置引擎默认能力画像（用于手动添加 subconverter 或目录托管转换器）。
pub fn default_capabilities_for_engine(engine: &str) -> Option<BackendCapabilities> {
    match engine.trim().to_ascii_lowercase().as_str() {
        "subconverter" => Some(BackendCapabilities {
            targets: vec![
                "clash".into(),
                "clashr".into(),
                "singbox".into(),
                "sing-box".into(),
                "v2ray".into(),
                "surge".into(),
                "surge3".into(),
                "surge4".into(),
                "quanx".into(),
                "loon".into(),
                "ss".into(),
                "ssr".into(),
                "ssd".into(),
                "ssconf".into(),
                "base64".into(),
                "mixed".into(),
                "auto".into(),
            ],
            features: vec![
                "remote-config".into(),
                "filters".into(),
                "rename".into(),
                "emoji".into(),
                "script".into(),
                "udp".into(),
                "tfo".into(),
                "sort".into(),
                "new-name".into(),
                "append-type".into(),
                "rule-set".into(),
                "expand".into(),
                "ruleset".into(),
            ],
            verified: true,
            source: "catalog".into(),
        }),
        _ => None,
    }
}

/// 从请求参数推导能力需求（仅作为规则条件与日志/模拟使用，不直接强制过滤）。
pub fn derive_demand(
    target: &str,
    path: &str,
    query_raw: &str,
    parsed: &ParsedSubRequest,
    user_agent: &str,
) -> RouteDemand {
    let mut query: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        let key = key.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        query.entry(key).or_default().push(value.trim().to_string());
    }
    let mut derived: Vec<String> = Vec::new();
    let mut push = |feature: &str| {
        if !derived.iter().any(|item| item == feature) {
            derived.push(feature.to_string());
        }
    };
    let has = |key: &str| query.contains_key(key);
    if has("config") {
        push("remote-config");
    }
    if has("include") || has("exclude") {
        push("filters");
    }
    if has("rename") {
        push("rename");
    }
    if has("emoji") {
        push("emoji");
    }
    if has("script") || has("filter_script") {
        push("script");
    }
    if has("udp") {
        push("udp");
    }
    if has("tfo") {
        push("tfo");
    }
    if has("sort") {
        push("sort");
    }
    if has("new_name") {
        push("new-name");
    }
    if has("append_type") {
        push("append-type");
    }
    if has("list") {
        push("rule-set");
    }
    if has("expand") {
        push("expand");
    }
    if has("prepend") || has("append") {
        push("ruleset");
    }
    RouteDemand {
        target: target.trim().to_ascii_lowercase(),
        path: path.trim().to_string(),
        derived_features: derived,
        query_keys: query.keys().cloned().collect(),
        query,
        sub_id: parsed.sub_ids.first().cloned().filter(|s| !s.is_empty()),
        domains: parsed.sub_domains.clone(),
        user_agent: user_agent.trim().to_string(),
    }
}

pub fn match_rule(rule: &RoutingRule, demand: &RouteDemand) -> bool {
    if !rule.enabled {
        return false;
    }
    let matcher = &rule.matcher;
    if !matcher.targets.is_empty() {
        if demand.target.is_empty() {
            return false;
        }
        if !matcher.targets.iter().any(|t| t == "*" || t == &demand.target) {
            return false;
        }
    }
    if !matcher.path_prefix.is_empty() && !demand.path.starts_with(&matcher.path_prefix) {
        return false;
    }
    for key in &matcher.query_keys {
        if !demand.query.contains_key(key) {
            return false;
        }
    }
    for pair in &matcher.query_contains {
        let Some(values) = demand.query.get(&pair.key) else {
            return false;
        };
        if !pair.value.is_empty()
            && !values.iter().any(|value| {
                if pair.value == "*" {
                    true
                } else if let Some(prefix) = pair.value.strip_suffix('*') {
                    value.to_lowercase().starts_with(&prefix.to_lowercase())
                } else {
                    value.eq_ignore_ascii_case(&pair.value)
                }
            })
        {
            return false;
        }
    }
    if !matcher.sub_id_contains.is_empty() {
        let Some(sub_id) = demand.sub_id.as_deref() else {
            return false;
        };
        if !sub_id
            .to_lowercase()
            .contains(&matcher.sub_id_contains.to_lowercase())
        {
            return false;
        }
    }
    if !matcher.domain_contains.is_empty() {
        let needle = matcher.domain_contains.to_lowercase();
        if !demand
            .domains
            .iter()
            .any(|domain| domain.to_lowercase().contains(&needle))
        {
            return false;
        }
    }
    if !matcher.user_agent_contains.is_empty()
        && !demand
            .user_agent
            .to_lowercase()
            .contains(&matcher.user_agent_contains.to_lowercase())
    {
        return false;
    }
    true
}

pub fn first_matching_rule<'a>(
    routing: &'a RoutingSettings,
    demand: &RouteDemand,
) -> Option<&'a RoutingRule> {
    if !routing.capability_filter_enabled {
        return None;
    }
    routing.rules.iter().find(|rule| match_rule(rule, demand))
}

fn backend_tag_list(tags: &str) -> Vec<String> {
    tags.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .map(|item| item.trim().to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect()
}

fn supports_token(list: &[String], token: &str) -> bool {
    list.iter().any(|item| item == "*" || item.eq_ignore_ascii_case(token))
}

/// 检查后端是否满足基础能力过滤与命中规则的要求；Err 返回排除原因。
pub fn check_backend(
    backend: &Backend,
    routing: &RoutingSettings,
    demand: &RouteDemand,
    rule: Option<&RoutingRule>,
) -> Result<(), String> {
    if !routing.capability_filter_enabled {
        return Ok(());
    }
    let caps = &backend.capabilities;
    let target = demand.target.trim().to_ascii_lowercase();
    if !target.is_empty() && !caps.targets.is_empty() && !supports_token(&caps.targets, &target) {
        return Err(format!("未声明支持 target={target}"));
    }
    let Some(rule) = rule else {
        return Ok(());
    };
    let action = &rule.action;
    if !action.allowed_backends.is_empty() && !action.allowed_backends.contains(&backend.id) {
        return Err("不在规则允许的后端列表内".into());
    }
    if !action.required_tags.is_empty() {
        let tags = backend_tag_list(&backend.tags);
        for required in &action.required_tags {
            if !tags
                .iter()
                .any(|tag| tag == required || tag == "*")
            {
                return Err(format!("缺少标签 {required}"));
            }
        }
    }
    let unconfigured = caps.is_unconfigured();
    if action.require_target {
        if target.is_empty() {
            return Err("规则要求目标格式但请求未提供 target".into());
        }
        if !supports_token(&caps.targets, &target) {
            if unconfigured && action.allow_unconfigured {
                // 允许未配置能力的后端兜底
            } else if caps.targets.is_empty() {
                return Err(format!("未声明能力，无法确认支持 target={target}"));
            } else {
                return Err(format!("未声明支持 target={target}"));
            }
        }
    }
    for feature in &action.require_features {
        if supports_token(&caps.features, feature) {
            continue;
        }
        if unconfigured && action.allow_unconfigured {
            continue;
        }
        return Err(format!("不支持能力 {feature}"));
    }
    Ok(())
}

/// 规则未命中候选时的兜底判断：只有显式允许 fallback 才能忽略规则限制。
pub fn allows_fallback(rule: &RoutingRule) -> bool {
    rule.action.fallback_any
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{QueryPairMatch, RoutingRuleAction, RoutingRuleMatch};
    use crate::parser::parse_subscription_request;

    fn backend(id: i64, caps: BackendCapabilities, tags: &str) -> Backend {
        Backend {
            id,
            name: format!("b{id}"),
            url: format!("http://b{id}:25500"),
            token: String::new(),
            weight: 1,
            enabled: true,
            drain: false,
            timeout_ms: None,
            tags: tags.into(),
            engine: "subconverter".into(),
            capabilities: caps,
            source: "manual".into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn derives_features_from_query_parameters() {
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fs%2Fabc123&config=https%3A%2F%2Fcfg.example.com%2Frule.ini&rename=1&include=HK&exclude=US",
        );
        let demand = derive_demand(
            &parsed.target,
            &parsed.path,
            &parsed.query_raw,
            &parsed,
            "Clash/1.0",
        );
        assert!(demand.derived_features.contains(&"remote-config".into()));
        assert!(demand.derived_features.contains(&"filters".into()));
        assert!(demand.derived_features.contains(&"rename".into()));
        assert_eq!(demand.query_keys, vec!["config", "exclude", "include", "rename", "target", "url"]);
        assert!(
            !demand
                .domains
                .iter()
                .any(|domain| domain.contains("token"))
        );
    }

    #[test]
    fn matches_rules_by_target_query_sub_id_and_domain() {
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dtok_rule123",
        );
        let demand = derive_demand(
            &parsed.target,
            &parsed.path,
            &parsed.query_raw,
            &parsed,
            "Mozilla/5.0 Edg/159",
        );
        let rule = RoutingRule {
            id: "r1".into(),
            name: "clash-rules".into(),
            enabled: true,
            matcher: RoutingRuleMatch {
                targets: vec!["clash".into()],
                path_prefix: "/sub".into(),
                query_keys: vec!["target".into(), "url".into()],
                query_contains: vec![QueryPairMatch {
                    key: "target".into(),
                    value: "clash".into(),
                }],
                sub_id_contains: "tok_rule".into(),
                domain_contains: "sub.example.com".into(),
                user_agent_contains: "Edg".into(),
            },
            action: RoutingRuleAction::default(),
        };
        assert!(match_rule(&rule, &demand));
        let mut miss = rule.clone();
        miss.matcher.targets = vec!["singbox".into()];
        assert!(!match_rule(&miss, &demand));
    }

    #[test]
    fn capability_filter_and_rule_constraints_produce_reasons() {
        let mut routing = RoutingSettings::default();
        routing.rules = vec![RoutingRule {
            id: "r1".into(),
            name: "ruleset-backends".into(),
            enabled: true,
            matcher: RoutingRuleMatch {
                targets: vec!["clash".into()],
                ..Default::default()
            },
            action: RoutingRuleAction {
                require_target: true,
                require_features: vec!["remote-config".into()],
                allowed_backends: Vec::new(),
                required_tags: vec!["primary".into()],
                allow_unconfigured: false,
                fallback_any: true,
            },
        }];
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dtok_rule123&config=https%3A%2F%2Fcfg.example.com%2Frule.ini",
        );
        let demand = derive_demand(&parsed.target, &parsed.path, &parsed.query_raw, &parsed, "ua");
        let rule = first_matching_rule(&routing, &demand).cloned().expect("rule");
        let good = backend(
            1,
            BackendCapabilities {
                targets: vec!["clash".into()],
                features: vec!["remote-config".into()],
                verified: true,
                source: "catalog".into(),
            },
            "primary, fast",
        );
        assert!(check_backend(&good, &routing, &demand, Some(&rule)).is_ok());
        let missing_feature = backend(
            2,
            BackendCapabilities {
                targets: vec!["clash".into()],
                features: vec![],
                verified: false,
                source: "manual".into(),
            },
            "primary",
        );
        let err = check_backend(&missing_feature, &routing, &demand, Some(&rule)).unwrap_err();
        assert!(err.contains("remote-config"));
        let missing_tag = backend(
            3,
            BackendCapabilities {
                targets: vec!["clash".into()],
                features: vec!["remote-config".into()],
                verified: true,
                source: "catalog".into(),
            },
            "backup",
        );
        let err = check_backend(&missing_tag, &routing, &demand, Some(&rule)).unwrap_err();
        assert!(err.contains("标签"));
        let legacy = backend(4, BackendCapabilities::default(), "primary");
        let err = check_backend(&legacy, &routing, &demand, Some(&rule)).unwrap_err();
        assert!(err.contains("未声明能力") || err.contains("remote-config"));
        let legacy_allowed = backend(
            5,
            BackendCapabilities::default(),
            "primary",
        );
        let mut rule_allow = rule.clone();
        rule_allow.action.allow_unconfigured = true;
        assert!(check_backend(&legacy_allowed, &routing, &demand, Some(&rule_allow)).is_ok());
        routing.capability_filter_enabled = false;
        assert!(check_backend(&missing_tag, &routing, &demand, Some(&rule)).is_ok());
    }
}
