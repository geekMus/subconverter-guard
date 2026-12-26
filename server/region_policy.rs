use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

use crate::region_groups::{
    is_dynamic_group, is_repairable_group_type, map_get, map_get_mut, map_remove, map_set,
    region_for_group_name,
};
use crate::regions::{self, RegionDef};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SelectorPolicyProfile {
    pub all: Vec<String>,
    pub regions: Vec<String>,
    pub append: Vec<String>,
    pub keep: Vec<String>,
    pub none: Vec<String>,
    pub preferred: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RegionGroupTemplateProfile {
    #[serde(rename = "type", alias = "kind")]
    pub kind: String,
    pub url: String,
    pub interval: u64,
    pub timeout: Option<u64>,
    pub tolerance: u64,
}

impl Default for RegionGroupTemplateProfile {
    fn default() -> Self {
        Self {
            kind: "url-test".into(),
            url: "http://www.gstatic.com/generate_204".into(),
            interval: 300,
            timeout: None,
            tolerance: 50,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RegionAliasRule {
    pub token: String,
    pub iso2: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RulePostprocessProfile {
    pub base_source: String,
    pub upstream_url: String,
    pub region_naming_format: String,
    pub region_fallback_name: String,
    pub region_fallback_enabled: bool,
    pub region_prune_unused: bool,
    pub region_group_template: RegionGroupTemplateProfile,
    pub region_selectors: SelectorPolicyProfile,
    pub region_aliases: Vec<RegionAliasRule>,
    pub extra_rules: Vec<String>,
    /// Clash / Mihomo 输出中要移除的策略组名称；支持 * 通配符。
    pub removed_groups: Vec<String>,
    /// 自动移除成员只剩 DIRECT 的策略组，并把规则与成员引用改指 DIRECT。
    pub drop_direct_only_groups: bool,
}

impl Default for RulePostprocessProfile {
    fn default() -> Self {
        let data = policy_data();
        Self {
            base_source: "builtin".into(),
            upstream_url: String::new(),
            region_naming_format: if data.group_name_format.trim().is_empty() {
                "{flag} {name}".into()
            } else {
                data.group_name_format.clone()
            },
            region_fallback_name: data.fallback_group_name.clone(),
            region_fallback_enabled: true,
            region_prune_unused: true,
            region_group_template: data.region_group_template.clone(),
            region_selectors: data.selector_modes.clone(),
            region_aliases: Vec::new(),
            extra_rules: Vec::new(),
            removed_groups: Vec::new(),
            drop_direct_only_groups: true,
        }
    }
}

pub fn default_rule_postprocess_profile() -> RulePostprocessProfile {
    RulePostprocessProfile::default()
}

#[derive(Debug, Default, Deserialize)]
struct RegionPolicyData {
    #[serde(default)]
    fallback_group_name: String,
    #[serde(default)]
    group_name_format: String,
    #[serde(default)]
    selector_modes: SelectorPolicyProfile,
    #[serde(default)]
    region_group_template: RegionGroupTemplateProfile,
    #[serde(default)]
    tail_markers: Vec<String>,
}

fn policy_data() -> &'static RegionPolicyData {
    static DATA: std::sync::OnceLock<RegionPolicyData> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("region_policy.json")).unwrap_or_default()
    })
}

#[cfg(test)]
pub fn default_fallback_group_name() -> &'static str {
    policy_data().fallback_group_name.as_str()
}

fn template_mapping_from_profile(profile: &RegionGroupTemplateProfile) -> Mapping {
    let mut map = Mapping::new();
    let kind = if profile.kind.trim().is_empty() {
        "url-test"
    } else {
        profile.kind.trim()
    };
    let url = if profile.url.trim().is_empty() {
        "http://www.gstatic.com/generate_204"
    } else {
        profile.url.trim()
    };
    map_set(&mut map, "type", Value::String(kind.to_string()));
    if !kind.eq_ignore_ascii_case("select") {
        map_set(&mut map, "url", Value::String(url.to_string()));
        map_set(
            &mut map,
            "interval",
            Value::Number(serde_yaml::Number::from(if profile.interval == 0 {
                300
            } else {
                profile.interval
            })),
        );
        if let Some(timeout) = profile.timeout {
            map_set(
                &mut map,
                "timeout",
                Value::Number(serde_yaml::Number::from(timeout)),
            );
        }
        map_set(
            &mut map,
            "tolerance",
            Value::Number(serde_yaml::Number::from(profile.tolerance)),
        );
    }
    map
}

/// Base parameters for dynamically generated region groups.
fn default_region_template() -> Mapping {
    template_mapping_from_profile(&policy_data().region_group_template)
}

fn effective_fallback_name(cfg: &RegionPolicyConfig) -> String {
    let name = cfg.fallback_name.trim();
    if name.is_empty() {
        policy_data().fallback_group_name.clone()
    } else {
        name.to_string()
    }
}

fn effective_naming_format(cfg: &RegionPolicyConfig) -> String {
    let custom = cfg.naming_format.trim();
    if !custom.is_empty() {
        return custom.to_string();
    }
    let default = policy_data().group_name_format.trim();
    if default.is_empty() {
        "{flag} {name}".to_string()
    } else {
        default.to_string()
    }
}

fn effective_selector_policy(cfg: &RegionPolicyConfig) -> SelectorPolicyProfile {
    cfg.selectors
        .clone()
        .unwrap_or_else(|| policy_data().selector_modes.clone())
}

fn format_region_group_name(region: &RegionDef, format: &str) -> String {
    format
        .replace("{flag}", &region.flag)
        .replace("{name_en}", &region.name_en)
        .replace("{name}", &region.name_zh)
        .replace("{iso}", &region.iso2)
}

const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    #[default]
    NameFirst,
    GeoFirst,
}

impl ConflictPolicy {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "geo_first" => Self::GeoFirst,
            _ => Self::NameFirst,
        }
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GeoConfidence {
    #[default]
    Unknown,
    Low,
    High,
}

#[derive(Debug, Clone, Default)]
pub struct GeoDecision {
    pub iso2: Option<String>,
    pub confidence: GeoConfidence,
}

impl GeoDecision {
    #[cfg(test)]
    pub fn high(iso2: &str) -> Self {
        Self {
            iso2: Some(iso2.to_string()),
            confidence: GeoConfidence::High,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionSource {
    NameFlag,
    NameStrong,
    NameWeak,
    ServerGeo,
    Fallback,
}

#[derive(Debug, Clone)]
pub struct RegionPolicyConfig {
    pub conflict: ConflictPolicy,
    pub priority: Vec<String>,
    pub geo_fallback: bool,
    pub naming_format: String,
    pub fallback_name: String,
    pub fallback_enabled: bool,
    pub prune_unused: bool,
    pub group_template: Option<RegionGroupTemplateProfile>,
    pub selectors: Option<SelectorPolicyProfile>,
    pub aliases: Vec<RegionAliasRule>,
    pub extra_rules: Vec<String>,
    pub removed_groups: Vec<String>,
    pub drop_direct_only_groups: bool,
}

impl Default for RegionPolicyConfig {
    fn default() -> Self {
        Self {
            conflict: ConflictPolicy::NameFirst,
            priority: Vec::new(),
            geo_fallback: true,
            naming_format: String::new(),
            fallback_name: String::new(),
            fallback_enabled: true,
            prune_unused: true,
            group_template: None,
            selectors: None,
            aliases: Vec::new(),
            extra_rules: Vec::new(),
            removed_groups: Vec::new(),
            drop_direct_only_groups: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCounts {
    pub name_flag: u32,
    pub name_strong: u32,
    pub name_weak: u32,
    pub server_geo: u32,
    pub fallback: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionPolicyReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    pub groups_created: Vec<String>,
    pub groups_updated: u32,
    pub groups_removed: u32,
    pub country_counts: BTreeMap<String, u32>,
    pub source_counts: SourceCounts,
    pub conflicts: u32,
    pub unmatched: u32,
    pub geo_lookups: u32,
    pub geo_cache_hits: u32,
    pub geo_degraded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct RegionPolicyOutcome {
    pub body: Option<Vec<u8>>,
    pub report: RegionPolicyReport,
}

#[derive(Debug, Clone)]
struct ProxyEntry {
    name: String,
    server: Option<String>,
}

#[derive(Debug, Clone)]
struct GroupMeta {
    name: String,
    region_iso: Option<&'static str>,
    dynamic: bool,
    repairable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectorMode {
    All,
    Regions,
    Append,
    Keep,
    None,
}

#[derive(Debug, Clone)]
struct NodeDecision {
    region: Option<&'static RegionDef>,
    source: RegionSource,
    conflict: bool,
}

fn canonical_selector_key(name: &str) -> String {
    name.chars()
        .filter(|ch| *ch != '\u{fe0f}')
        .collect::<String>()
        .trim()
        .to_string()
}

fn table_has(table: &[String], key: &str) -> bool {
    table
        .iter()
        .any(|item| canonical_selector_key(item) == key)
}

fn explicit_selector_mode(name: &str, modes: &SelectorPolicyProfile) -> Option<SelectorMode> {
    let key = canonical_selector_key(name);
    if table_has(&modes.all, &key) {
        Some(SelectorMode::All)
    } else if table_has(&modes.regions, &key) {
        Some(SelectorMode::Regions)
    } else if table_has(&modes.append, &key) {
        Some(SelectorMode::Append)
    } else if table_has(&modes.keep, &key) {
        Some(SelectorMode::Keep)
    } else if table_has(&modes.none, &key) {
        Some(SelectorMode::None)
    } else {
        None
    }
}

fn preferred_iso_list(name: &str, modes: &SelectorPolicyProfile) -> Vec<String> {
    let key = canonical_selector_key(name);
    modes
        .preferred
        .iter()
        .find(|(selector, _)| canonical_selector_key(selector) == key)
        .map(|(_, regions)| {
            regions
                .iter()
                .map(|code| code.trim().to_ascii_uppercase())
                .filter(|code| !code.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn selector_mode(
    name: &str,
    group: &Mapping,
    original_region_names: &HashSet<String>,
    modes: &SelectorPolicyProfile,
) -> SelectorMode {
    if let Some(mode) = explicit_selector_mode(name, modes) {
        return mode;
    }
    let refs = map_get(group, "proxies")
        .and_then(Value::as_sequence)
        .map(|members| {
            members
                .iter()
                .filter_map(Value::as_str)
                .filter(|member| original_region_names.contains(*member))
                .count()
        })
        .unwrap_or(0);
    if refs >= 2 {
        SelectorMode::Append
    } else {
        SelectorMode::Keep
    }
}

struct DefaultLexicon {
    order: Vec<&'static RegionDef>,
    ranks: HashMap<&'static str, usize>,
}

fn default_lexicon() -> &'static DefaultLexicon {
    static DATA: std::sync::OnceLock<DefaultLexicon> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let mut order: Vec<&'static RegionDef> = regions::all_regions().iter().collect();
        order.sort_by(|left, right| {
            left.priority
                .cmp(&right.priority)
                .then_with(|| left.iso2.cmp(&right.iso2))
        });
        let ranks = order
            .iter()
            .enumerate()
            .map(|(index, region)| (region.iso2.as_str(), index))
            .collect();
        DefaultLexicon { order, ranks }
    })
}

enum RegionRanks {
    Default,
    Custom(HashMap<&'static str, usize>),
}

impl RegionRanks {
    fn get(&self, iso2: &str) -> Option<usize> {
        match self {
            Self::Default => default_lexicon().ranks.get(iso2).copied(),
            Self::Custom(rank) => rank.get(iso2).copied(),
        }
    }
}

fn priority_rank(priority: &[String]) -> RegionRanks {
    let mut ordered: Vec<&'static str> = Vec::new();
    for raw in priority {
        let code = raw.trim();
        if code.is_empty() {
            continue;
        }
        let Some(region) = regions::region_by_iso2(code) else {
            continue;
        };
        if !ordered
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(region.iso2.as_str()))
        {
            ordered.push(region.iso2.as_str());
        }
    }
    if ordered.is_empty() {
        return RegionRanks::Default;
    }
    let mut rank = HashMap::with_capacity(regions::all_regions().len());
    let mut next = 0usize;
    for code in ordered {
        rank.insert(code, next);
        next += 1;
    }
    for region in &default_lexicon().order {
        rank.entry(region.iso2.as_str()).or_insert_with(|| {
            let value = next;
            next += 1;
            value
        });
    }
    RegionRanks::Custom(rank)
}

fn parse_proxies(root: &Mapping, key: &str) -> Option<Vec<ProxyEntry>> {
    let seq = map_get(root, key)?.as_sequence()?;
    let mut out = Vec::new();
    for item in seq {
        let map = item.as_mapping()?;
        let name = map_get(map, "name").and_then(Value::as_str)?.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let server = map_get(map, "server")
            .and_then(Value::as_str)
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        out.push(ProxyEntry { name, server });
    }
    Some(out)
}

fn matches_name_token(original: &str, lower_ascii: &str, token: &str) -> bool {
    if token.is_ascii() {
        let needle = token.to_ascii_lowercase();
        if needle.is_empty() {
            return false;
        }
        let bytes = lower_ascii.as_bytes();
        let mut start = 0usize;
        while let Some(found) = lower_ascii[start..].find(&needle) {
            let index = start + found;
            let end = index + needle.len();
            let before_ok = index == 0 || !bytes[index - 1].is_ascii_alphabetic();
            let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphabetic();
            if before_ok && after_ok {
                return true;
            }
            start = index + 1;
            if start >= lower_ascii.len() {
                break;
            }
        }
        false
    } else {
        original.contains(token)
    }
}

fn custom_alias_region(name: &str, aliases: &[RegionAliasRule]) -> Option<&'static RegionDef> {
    let lower = name.to_ascii_lowercase();
    for rule in aliases {
        let token = rule.token.trim();
        if token.is_empty() || !matches_name_token(name, &lower, token) {
            continue;
        }
        if let Some(region) = regions::region_by_iso2(&rule.iso2) {
            return Some(region);
        }
    }
    None
}

fn decide_node(
    proxy: &ProxyEntry,
    geo_by_server: &HashMap<String, GeoDecision>,
    cfg: &RegionPolicyConfig,
) -> NodeDecision {
    let builtin_match = regions::classify_name(&proxy.name);
    let custom_region = custom_alias_region(&proxy.name, &cfg.aliases);
    let via_flag = builtin_match.as_ref().is_some_and(|matched| matched.via_flag);
    let (name_region, name_strength) = if via_flag {
        (
            builtin_match.as_ref().map(|matched| matched.region),
            Some(regions::MatchStrength::Strong),
        )
    } else if let Some(region) = custom_region {
        (Some(region), Some(regions::MatchStrength::Strong))
    } else {
        (
            builtin_match.as_ref().map(|matched| matched.region),
            builtin_match.as_ref().map(|matched| matched.strength),
        )
    };
    let name_source = match name_strength {
        Some(_) if via_flag => RegionSource::NameFlag,
        Some(regions::MatchStrength::Strong) => RegionSource::NameStrong,
        Some(regions::MatchStrength::Weak) => RegionSource::NameWeak,
        None => RegionSource::Fallback,
    };
    let geo_region = if cfg.geo_fallback {
        proxy
            .server
            .as_deref()
            .and_then(|server| geo_by_server.get(server))
            .filter(|geo| geo.confidence == GeoConfidence::High)
            .and_then(|geo| geo.iso2.as_deref())
            .and_then(regions::region_by_iso2)
    } else {
        None
    };
    let (region, source, conflict) = match (name_region, geo_region) {
        (Some(name), Some(geo)) => {
            if name.iso2 == geo.iso2 {
                (Some(name), name_source, false)
            } else if cfg.conflict == ConflictPolicy::GeoFirst
                || name_strength != Some(regions::MatchStrength::Strong)
            {
                (Some(geo), RegionSource::ServerGeo, true)
            } else {
                (Some(name), name_source, true)
            }
        }
        (Some(name), None) => (Some(name), name_source, false),
        (None, Some(geo)) => (Some(geo), RegionSource::ServerGeo, false),
        (None, None) => (None, RegionSource::Fallback, false),
    };
    NodeDecision {
        region,
        source,
        conflict,
    }
}

fn unique_group_name(base: &str, used: &HashSet<String>) -> String {
    if !used.contains(base) {
        return base.to_string();
    }
    let mut index = 2usize;
    loop {
        let candidate = format!("{base} {index}");
        if !used.contains(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn build_group_from_template(template: &Mapping, name: &str, members: &[String]) -> Mapping {
    let mut group = template.clone();
    for key in [
        "filter",
        "exclude-filter",
        "use",
        "include-all",
        "include-all-proxies",
        "include-all-providers",
        "icon",
    ] {
        map_remove(&mut group, key);
    }
    map_set(&mut group, "name", Value::String(name.to_string()));
    map_set(
        &mut group,
        "proxies",
        Value::Sequence(members.iter().cloned().map(Value::String).collect()),
    );
    group
}

fn set_group_members(group: &mut Mapping, names: &[String]) -> bool {
    let next: Vec<Value> = names.iter().cloned().map(Value::String).collect();
    if let Some(current) = map_get(group, "proxies").and_then(Value::as_sequence)
        && current.len() == next.len()
        && current.iter().zip(next.iter()).all(|(left, right)| left == right)
    {
        return false;
    }
    map_set(group, "proxies", Value::Sequence(next));
    true
}

fn group_members(group: &Mapping) -> Vec<String> {
    map_get(group, "proxies")
        .and_then(Value::as_sequence)
        .map(|members| {
            members
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn is_tail_utility(name: &str) -> bool {
    let key = canonical_selector_key(name);
    policy_data()
        .tail_markers
        .iter()
        .any(|marker| canonical_selector_key(marker) == key)
}

fn insertion_position(members: &[Value], region_like_names: &HashSet<String>) -> usize {
    if let Some(last_region) = members.iter().enumerate().rev().find_map(|(index, member)| {
        member
            .as_str()
            .is_some_and(|name| region_like_names.contains(name))
            .then_some(index)
    }) {
        return last_region + 1;
    }
    if let Some(index) = members
        .iter()
        .position(|member| member.as_str().is_some_and(is_tail_utility))
    {
        return index;
    }
    if let Some(last) = members.last().and_then(Value::as_str)
        && matches!(last, "DIRECT" | "REJECT" | "PASS")
    {
        return members.len().saturating_sub(1);
    }
    members.len()
}

fn insert_members(
    members: &mut Vec<Value>,
    additions: &[String],
    region_like_names: &HashSet<String>,
) -> bool {
    let mut missing: Vec<String> = Vec::new();
    for name in additions {
        if name.trim().is_empty() {
            continue;
        }
        if members.iter().any(|member| member.as_str() == Some(name.as_str()))
            || missing.iter().any(|item| item == name)
        {
            continue;
        }
        missing.push(name.clone());
    }
    if missing.is_empty() {
        return false;
    }
    let insert_pos = insertion_position(members, region_like_names);
    let values: Vec<Value> = missing.into_iter().map(Value::String).collect();
    members.splice(insert_pos..insert_pos, values);
    true
}

fn remove_members(members: &mut Vec<Value>, removed: &HashSet<String>) -> bool {
    let before = members.len();
    members.retain(|member| member.as_str().is_none_or(|name| !removed.contains(name)));
    members.len() != before
}

fn rewrite_document(
    doc: &mut Value,
    geo_by_server: &HashMap<String, GeoDecision>,
    cfg: &RegionPolicyConfig,
    report: &mut RegionPolicyReport,
) -> Result<bool, String> {
    let Some(root) = doc.as_mapping_mut() else {
        return Err("not_mapping".into());
    };
    let (proxy_key, group_key) = if map_get(root, "proxy-groups").is_some() {
        ("proxies", "proxy-groups")
    } else if map_get(root, "Proxy Group").is_some() {
        ("Proxy", "Proxy Group")
    } else {
        return Err("no_groups".into());
    };
    let Some(proxies) = parse_proxies(root, proxy_key) else {
        return Ok(false);
    };
    if proxies.is_empty() {
        return Ok(false);
    }
    let proxy_names: HashSet<String> = proxies.iter().map(|proxy| proxy.name.clone()).collect();

    let decisions: Vec<NodeDecision> = proxies
        .iter()
        .map(|proxy| decide_node(proxy, geo_by_server, cfg))
        .collect();
    let mut nodes_by_iso: HashMap<&'static str, Vec<String>> = HashMap::new();
    let mut region_defs: HashMap<&'static str, &'static RegionDef> = HashMap::new();
    let mut fallback_nodes: Vec<String> = Vec::new();
    for (proxy, decision) in proxies.iter().zip(decisions.iter()) {
        if decision.conflict {
            report.conflicts += 1;
        }
        match decision.source {
            RegionSource::NameFlag => report.source_counts.name_flag += 1,
            RegionSource::NameStrong => report.source_counts.name_strong += 1,
            RegionSource::NameWeak => report.source_counts.name_weak += 1,
            RegionSource::ServerGeo => report.source_counts.server_geo += 1,
            RegionSource::Fallback => report.source_counts.fallback += 1,
        }
        match decision.region {
            Some(region) => {
                let key = region.iso2.as_str();
                *report.country_counts.entry(region.iso2.clone()).or_insert(0) += 1;
                nodes_by_iso.entry(key).or_default().push(proxy.name.clone());
                region_defs.insert(key, region);
            }
            None => fallback_nodes.push(proxy.name.clone()),
        }
    }
    report.unmatched = fallback_nodes.len() as u32;

    let groups: Vec<Value> = {
        let Some(seq) = map_get_mut(root, group_key).and_then(Value::as_sequence_mut) else {
            return Ok(false);
        };
        std::mem::take(seq)
    };
    if groups.is_empty() {
        return Ok(false);
    }

    let mut metas: Vec<Option<GroupMeta>> = Vec::with_capacity(groups.len());
    let mut template_group: Option<Mapping> = None;
    for group_value in &groups {
        let Some(group) = group_value.as_mapping() else {
            metas.push(None);
            continue;
        };
        let Some(name) = map_get(group, "name").and_then(Value::as_str) else {
            metas.push(None);
            continue;
        };
        let name = name.trim().to_string();
        let dynamic = is_dynamic_group(group);
        let repairable = is_repairable_group_type(group);
        let region_iso = region_for_group_name(&name).map(|region| region.iso2.as_str());
        if template_group.is_none() && region_iso.is_some() && !dynamic && repairable {
            template_group = Some(group.clone());
        }
        metas.push(Some(GroupMeta {
            name,
            region_iso,
            dynamic,
            repairable,
        }));
    }
    let template_group = cfg
        .group_template
        .as_ref()
        .map(template_mapping_from_profile)
        .or(template_group)
        .unwrap_or_else(default_region_template);
    let naming_format = effective_naming_format(cfg);
    let fallback_display_name = effective_fallback_name(cfg);
    let selector_policy = effective_selector_policy(cfg);

    let mut existing_region_groups: HashMap<&'static str, Vec<usize>> = HashMap::new();
    let mut kept_existing_region_names: HashSet<String> = HashSet::new();
    let mut pruned_region_names: HashSet<String> = HashSet::new();
    let mut existing_region_indices: Vec<usize> = Vec::new();
    let mut existing_fallback: Option<(usize, String)> = None;
    for (index, meta_opt) in metas.iter().enumerate() {
        let Some(meta) = meta_opt else {
            continue;
        };
        if let Some(iso2) = meta.region_iso
            && !meta.dynamic
            && meta.repairable
        {
            existing_region_indices.push(index);
            if nodes_by_iso.get(iso2).is_some_and(|nodes| !nodes.is_empty()) {
                existing_region_groups.entry(iso2).or_default().push(index);
                kept_existing_region_names.insert(meta.name.clone());
            } else if cfg.prune_unused {
                pruned_region_names.insert(meta.name.clone());
            } else {
                kept_existing_region_names.insert(meta.name.clone());
            }
        }
        if meta.name == fallback_display_name
            && !meta.dynamic
            && meta.repairable
            && existing_fallback.is_none()
        {
            existing_fallback = Some((index, meta.name.clone()));
        }
    }

    let mut fallback_existing_index: Option<usize> = None;
    let mut pruned_fallback_index: Option<usize> = None;
    let mut fallback_group_name: Option<String> = None;
    if cfg.fallback_enabled && !fallback_nodes.is_empty() {
        if let Some((index, name)) = &existing_fallback {
            fallback_existing_index = Some(*index);
            fallback_group_name = Some(name.clone());
        }
    } else if let Some((index, _)) = &existing_fallback {
        pruned_fallback_index = Some(*index);
    }
    let mut removed_names = pruned_region_names.clone();
    if let Some(index) = pruned_fallback_index
        && let Some(meta) = metas.get(index).and_then(|item| item.as_ref())
    {
        removed_names.insert(meta.name.clone());
    }

    let mut used_names: HashSet<String> = proxy_names;
    for (index, meta_opt) in metas.iter().enumerate() {
        let Some(meta) = meta_opt else {
            continue;
        };
        if !pruned_region_names.contains(&meta.name) && pruned_fallback_index != Some(index) {
            used_names.insert(meta.name.clone());
        }
    }

    let rank = priority_rank(&cfg.priority);
    let mut new_regions: Vec<(&'static RegionDef, Vec<String>)> = nodes_by_iso
        .iter()
        .filter(|(iso2, names)| !names.is_empty() && !existing_region_groups.contains_key(*iso2))
        .map(|(iso2, names)| (region_defs[iso2], names.clone()))
        .collect();
    new_regions.sort_by_key(|(region, _)| {
        (
            rank.get(region.iso2.as_str()).unwrap_or(usize::MAX),
            region.iso2.as_str(),
        )
    });

    let mut new_groups: Vec<(String, Mapping)> = Vec::new();
    let mut new_region_names: HashSet<String> = HashSet::new();
    for (region, members) in new_regions {
        let base = format_region_group_name(region, &naming_format);
        let name = unique_group_name(&base, &used_names);
        used_names.insert(name.clone());
        new_region_names.insert(name.clone());
        new_groups.push((
            name.clone(),
            build_group_from_template(&template_group, &name, &members),
        ));
    }
    if cfg.fallback_enabled && !fallback_nodes.is_empty() && fallback_group_name.is_none() {
        let name = unique_group_name(&fallback_display_name, &used_names);
        used_names.insert(name.clone());
        fallback_group_name = Some(name.clone());
        new_groups.push((
            name.clone(),
            build_group_from_template(&template_group, &name, &fallback_nodes),
        ));
    }

    let mut output: Vec<Value> = Vec::with_capacity(groups.len() + new_groups.len());
    let mut kept_orig_indices: Vec<usize> = Vec::with_capacity(groups.len());
    let mut kept_region_like_positions: Vec<(usize, usize)> = Vec::new();
    let mut changed = false;
    let mut groups_updated = 0u32;
    for (orig_index, mut group_value) in groups.into_iter().enumerate() {
        let Some(meta) = metas.get(orig_index).and_then(|item| item.as_ref()) else {
            kept_orig_indices.push(orig_index);
            output.push(group_value);
            continue;
        };
        if pruned_region_names.contains(&meta.name) || pruned_fallback_index == Some(orig_index) {
            report.groups_removed += 1;
            changed = true;
            continue;
        }
        let updated_existing_region = existing_region_groups
            .values()
            .any(|indices| indices.contains(&orig_index));
        if let Some(group) = group_value.as_mapping_mut() {
            if updated_existing_region {
                if let Some(iso2) = meta.region_iso
                    && let Some(nodes) = nodes_by_iso.get(iso2)
                    && set_group_members(group, nodes)
                {
                    groups_updated += 1;
                    changed = true;
                }
            } else if fallback_existing_index == Some(orig_index)
                && !fallback_nodes.is_empty()
                && set_group_members(group, &fallback_nodes)
            {
                groups_updated += 1;
                changed = true;
            }
        }
        let is_kept_region = meta.region_iso.is_some()
            && !meta.dynamic
            && meta.repairable
            && !pruned_region_names.contains(&meta.name);
        if is_kept_region || fallback_existing_index == Some(orig_index) {
            kept_region_like_positions.push((orig_index, output.len()));
        }
        kept_orig_indices.push(orig_index);
        output.push(group_value);
    }
    report.groups_updated = groups_updated;

    if !new_groups.is_empty() {
        let insert_at = if let Some((_, out_index)) = kept_region_like_positions.last() {
            out_index + 1
        } else if let Some(first_region_original) = existing_region_indices.iter().min().copied() {
            kept_orig_indices
                .iter()
                .filter(|orig| **orig < first_region_original)
                .count()
        } else {
            output.len()
        }
        .min(output.len());
        let values: Vec<Value> = new_groups
            .into_iter()
            .map(|(name, group)| {
                report.groups_created.push(name);
                Value::Mapping(group)
            })
            .collect();
        changed = true;
        output.splice(insert_at..insert_at, values);
    }

    let region_names_all: HashSet<String> = kept_existing_region_names
        .into_iter()
        .chain(new_region_names)
        .collect();
    let mut region_universe: Vec<String> = Vec::new();
    let mut region_names_by_iso: HashMap<String, String> = HashMap::new();
    let mut fallback_non_empty = false;
    for group_value in &output {
        let Some(group) = group_value.as_mapping() else {
            continue;
        };
        let Some(name) = map_get(group, "name").and_then(Value::as_str) else {
            continue;
        };
        if fallback_group_name.as_deref() == Some(name) {
            fallback_non_empty = !group_members(group).is_empty();
            continue;
        }
        if region_names_all.contains(name) && !group_members(group).is_empty() {
            region_universe.push(name.to_string());
            if let Some(region) = region_for_group_name(name) {
                region_names_by_iso
                    .entry(region.iso2.clone())
                    .or_insert_with(|| name.to_string());
            }
        }
    }
    let mut region_like_names = region_names_all.clone();
    if let Some(name) = &fallback_group_name {
        region_like_names.insert(name.clone());
    }
    let mut additions_all = region_universe.clone();
    if fallback_non_empty
        && let Some(name) = &fallback_group_name
    {
        additions_all.push(name.clone());
    }

    for group_value in output.iter_mut() {
        let Some(group) = group_value.as_mapping_mut() else {
            continue;
        };
        let Some(name) = map_get(group, "name")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            continue;
        };
        if !removed_names.is_empty()
            && let Some(members) = map_get_mut(group, "proxies").and_then(Value::as_sequence_mut)
            && remove_members(members, &removed_names)
        {
            changed = true;
        }
        if region_names_all.contains(&name) || fallback_group_name.as_deref() == Some(name.as_str()) {
            continue;
        }
        if is_dynamic_group(group) || !is_repairable_group_type(group) {
            continue;
        }
        let preferred_isos = preferred_iso_list(&name, &selector_policy);
        if !preferred_isos.is_empty() {
            let preferred: Vec<String> = preferred_isos
                .iter()
                .filter_map(|iso| region_names_by_iso.get(iso).cloned())
                .collect();
            if !preferred.is_empty()
                && let Some(members) = map_get_mut(group, "proxies").and_then(Value::as_sequence_mut)
                && insert_members(members, &preferred, &region_like_names)
            {
                changed = true;
            }
            continue;
        }
        let mode = selector_mode(&name, group, &region_like_names, &selector_policy);
        match mode {
            SelectorMode::All | SelectorMode::Append => {
                let additions: &[String] = if mode == SelectorMode::All {
                    &additions_all
                } else {
                    &region_universe
                };
                if additions.is_empty() {
                    continue;
                }
                if let Some(members) = map_get_mut(group, "proxies").and_then(Value::as_sequence_mut)
                    && insert_members(members, additions, &region_like_names)
                {
                    changed = true;
                }
            }
            SelectorMode::Regions => {
                if additions_all.is_empty() {
                    continue;
                }
                if let Some(members) = map_get_mut(group, "proxies").and_then(Value::as_sequence_mut) {
                    let next: Vec<Value> =
                        additions_all.iter().cloned().map(Value::String).collect();
                    if *members != next {
                        *members = next;
                        changed = true;
                    }
                }
            }
            SelectorMode::Keep | SelectorMode::None => {}
        }
    }

    if let Some(seq) = map_get_mut(root, group_key).and_then(Value::as_sequence_mut) {
        *seq = output;
    }
    if apply_extra_rules(root, &cfg.extra_rules) {
        changed = true;
    }
    Ok(changed)
}

fn apply_extra_rules(root: &mut Mapping, extra_rules: &[String]) -> bool {
    let extras: Vec<&str> = extra_rules
        .iter()
        .map(|rule| rule.trim())
        .filter(|rule| !rule.is_empty())
        .collect();
    if extras.is_empty() {
        return false;
    }
    if map_get(root, "rules").is_none() {
        let values: Vec<Value> = extras
            .into_iter()
            .map(|rule| Value::String(rule.to_string()))
            .collect();
        map_set(root, "rules", Value::Sequence(values));
        return true;
    }
    let Some(seq) = map_get_mut(root, "rules").and_then(Value::as_sequence_mut) else {
        return false;
    };
    let missing: Vec<Value> = extras
        .into_iter()
        .filter(|rule| !seq.iter().any(|item| item.as_str() == Some(*rule)))
        .map(|rule| Value::String(rule.to_string()))
        .collect();
    if missing.is_empty() {
        return false;
    }
    let insert_at = seq
        .iter()
        .position(|item| {
            item.as_str().is_some_and(|rule| {
                let upper = rule.trim_start().to_ascii_uppercase();
                upper.starts_with("MATCH,") || upper.starts_with("FINAL,")
            })
        })
        .unwrap_or(seq.len());
    seq.splice(insert_at..insert_at, missing);
    true
}

/// Collect unique node server hosts from an already parsed Clash document.
/// Nodes without a strong name signal come first; strong-name nodes follow so
/// conflict diagnostics stay possible within the per-request lookup budget.
pub fn collect_geo_candidates_from_document(
    doc: &Value,
    _cfg: &RegionPolicyConfig,
) -> Vec<String> {
    let Some(root) = doc.as_mapping() else {
        return Vec::new();
    };
    let proxy_key = if map_get(root, "proxy-groups").is_some() {
        "proxies"
    } else if map_get(root, "Proxy Group").is_some() {
        "Proxy"
    } else {
        return Vec::new();
    };
    let Some(proxies) = parse_proxies(root, proxy_key) else {
        return Vec::new();
    };
    let mut weak: Vec<String> = Vec::new();
    let mut strong: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for proxy in &proxies {
        let Some(server) = proxy.server.as_deref() else {
            continue;
        };
        if !seen.insert(server.to_string()) {
            continue;
        }
        let is_strong = regions::classify_name(&proxy.name)
            .is_some_and(|matched| matched.strength == regions::MatchStrength::Strong);
        if is_strong {
            strong.push(server.to_string());
        } else {
            weak.push(server.to_string());
        }
    }
    weak.extend(strong);
    weak
}

/// Collect unique node server hosts that may benefit from a geo lookup.
#[cfg(test)]
pub fn collect_geo_candidates(body: &[u8], cfg: &RegionPolicyConfig) -> Vec<String> {
    if body.len() > MAX_BODY_BYTES {
        return Vec::new();
    }
    let Ok(text) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    let Ok(doc) = serde_yaml::from_str::<Value>(text) else {
        return Vec::new();
    };
    collect_geo_candidates_from_document(&doc, cfg)
}

/// Parse a Clash-family YAML body once so geo candidate collection and rewrite
/// can share the same DOM instead of parsing the full document twice.
pub fn parse_clash_document(body: &[u8]) -> Result<Value, &'static str> {
    if body.len() > MAX_BODY_BYTES {
        return Err("body_too_large");
    }
    let text = std::str::from_utf8(body).map_err(|_| "not_utf8")?;
    if !(text.contains("proxies:") || text.contains("Proxy:"))
        || !(text.contains("proxy-groups:") || text.contains("Proxy Group:"))
    {
        return Err("not_clash_yaml");
    }
    serde_yaml::from_str(text).map_err(|_| "parse_failed")
}

pub fn skipped_clash_outcome(reason: &'static str) -> RegionPolicyOutcome {
    RegionPolicyOutcome {
        body: None,
        report: RegionPolicyReport {
            fallback_reason: Some(reason.into()),
            ..Default::default()
        },
    }
}

/// Rewrite region groups/selector members in a parsed Clash document.
fn glob_match(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.trim().chars().collect();
    if pattern.is_empty() {
        return false;
    }
    let value: Vec<char> = value.chars().collect();
    let (mut pi, mut vi) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_match = 0usize;
    while vi < value.len() {
        if pi < pattern.len() && pattern[pi] == value[vi] {
            pi += 1;
            vi += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            pi += 1;
            star_match = vi;
        } else if let Some(index) = star {
            pi = index + 1;
            star_match += 1;
            vi = star_match;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

fn remove_output_groups(doc: &mut Value, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let Some(root) = doc.as_mapping_mut() else {
        return false;
    };
    let group_key = if map_get(root, "proxy-groups").is_some() {
        "proxy-groups"
    } else if map_get(root, "Proxy Group").is_some() {
        "Proxy Group"
    } else {
        return false;
    };
    let Some(groups) = map_get_mut(root, group_key).and_then(Value::as_sequence_mut) else {
        return false;
    };
    let matches = |name: &str| patterns.iter().any(|pattern| glob_match(pattern, name));
    let mut removed: HashMap<String, String> = HashMap::new();
    for group in groups.iter() {
        let Some(name) = group.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !matches(name) {
            continue;
        }
        let fallback = group
            .get("proxies")
            .and_then(Value::as_sequence)
            .and_then(|members| {
                members
                    .iter()
                    .filter_map(Value::as_str)
                    .find(|member| !matches(member))
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "DIRECT".to_string());
        removed.insert(name.to_string(), fallback);
    }
    if removed.is_empty() {
        return false;
    }
    let keys: Vec<String> = removed.keys().cloned().collect();
    for key in keys {
        let mut fallback = removed.get(&key).cloned().unwrap_or_else(|| "DIRECT".into());
        let mut visited = HashSet::new();
        while removed.contains_key(&fallback) && visited.insert(fallback.clone()) {
            fallback = removed.get(&fallback).cloned().unwrap_or_else(|| "DIRECT".into());
        }
        if !visited.insert(fallback.clone()) {
            fallback = "DIRECT".into();
        }
        removed.insert(key, fallback);
    }

    groups.retain(|group| {
        group
            .get("name")
            .and_then(Value::as_str)
            .is_none_or(|name| !removed.contains_key(name))
    });
    for group in groups.iter_mut() {
        if let Some(members) = group.get_mut("proxies").and_then(Value::as_sequence_mut) {
            members.retain(|member| {
                member
                    .as_str()
                    .is_none_or(|name| !removed.contains_key(name))
            });
        }
    }
    if let Some(rules) = map_get_mut(root, "rules").and_then(Value::as_sequence_mut) {
        for rule in rules.iter_mut() {
            let Some(text) = rule.as_str() else {
                continue;
            };
            let parts: Vec<&str> = text.split(',').collect();
            if parts.len() < 2 {
                continue;
            }
            let rewritten: Vec<String> = parts
                .iter()
                .map(|part| {
                    let value = part.trim();
                    removed
                        .get(value)
                        .cloned()
                        .unwrap_or_else(|| value.to_string())
                })
                .collect();
            let joined = rewritten.join(",");
            if joined != text {
                *rule = Value::String(joined);
            }
        }
    }
    true
}

/// 移除成员只剩 DIRECT 的策略组，并把其他策略组与规则中对它的引用改指 DIRECT。
fn drop_direct_only_groups(doc: &mut Value, enabled: bool) -> bool {
    if !enabled {
        return false;
    }
    let Some(root) = doc.as_mapping_mut() else {
        return false;
    };
    let key = if root.contains_key("proxy-groups") {
        "proxy-groups"
    } else if root.contains_key("Proxy Group") {
        "Proxy Group"
    } else {
        return false;
    };
    let mut all_removed: HashSet<String> = HashSet::new();
    while let Some(groups) = root.get(key).and_then(Value::as_sequence) {
        let mut removed = HashSet::new();
        for group in groups {
            let Some(map) = group.as_mapping() else {
                continue;
            };
            let Some(name) = map.get("name").and_then(Value::as_str) else {
                continue;
            };
            let members: Vec<&str> = map
                .get("proxies")
                .and_then(Value::as_sequence)
                .map(|seq| {
                    seq.iter()
                        .filter_map(Value::as_str)
                        .filter(|member| !member.eq_ignore_ascii_case(name))
                        .collect()
                })
                .unwrap_or_default();
            if members.is_empty() {
                continue;
            }
            if members
                .iter()
                .all(|member| member.eq_ignore_ascii_case("DIRECT"))
            {
                removed.insert(name.to_string());
            }
        }
        if removed.is_empty() {
            break;
        }
        all_removed.extend(removed.iter().cloned());
        let Some(group_list) = root.get_mut(key).and_then(Value::as_sequence_mut) else {
            break;
        };
        let mut next = Vec::with_capacity(group_list.len());
        for group in group_list.drain(..) {
            let Some(mut map) = group.as_mapping().cloned() else {
                next.push(group);
                continue;
            };
            let Some(name) = map.get("name").and_then(Value::as_str).map(str::to_string) else {
                next.push(Value::Mapping(map));
                continue;
            };
            if removed.contains(&name) {
                continue;
            }
            if let Some(members) = map.get_mut("proxies").and_then(Value::as_sequence_mut) {
                let mut seen_direct = false;
                let mut deduped = Vec::with_capacity(members.len());
                for mut member in members.drain(..) {
                    if let Some(text) = member.as_str()
                        && removed.contains(text)
                    {
                        member = Value::String("DIRECT".into());
                    }
                    if member
                        .as_str()
                        .is_some_and(|text| text.eq_ignore_ascii_case("DIRECT"))
                    {
                        if seen_direct {
                            continue;
                        }
                        seen_direct = true;
                    }
                    deduped.push(member);
                }
                *members = deduped;
            }
            next.push(Value::Mapping(map));
        }
        root.insert(Value::String(key.into()), Value::Sequence(next));
    }
    if all_removed.is_empty() {
        return false;
    }
    if let Some(rules) = root.get_mut("rules").and_then(Value::as_sequence_mut) {
        for rule in rules.iter_mut() {
            let Some(text) = rule.as_str() else {
                continue;
            };
            let mut parts: Vec<&str> = text.split(',').collect();
            if parts.len() < 2 {
                continue;
            }
            let mut target_idx = parts.len() - 1;
            while target_idx > 1 {
                let flag = parts[target_idx].trim();
                if flag.eq_ignore_ascii_case("no-resolve")
                    || flag.eq_ignore_ascii_case("src")
                    || flag.eq_ignore_ascii_case("pre-resolve")
                    || flag.eq_ignore_ascii_case("no-redirect")
                {
                    target_idx -= 1;
                } else {
                    break;
                }
            }
            if all_removed.contains(parts[target_idx].trim()) {
                parts[target_idx] = "DIRECT";
                *rule = Value::String(parts.join(","));
            }
        }
    }
    true
}


pub fn process_clash_document(
    mut doc: Value,
    geo_by_server: &HashMap<String, GeoDecision>,
    cfg: &RegionPolicyConfig,
) -> RegionPolicyOutcome {
    let started = Instant::now();
    let mut report = RegionPolicyReport::default();
    let finish = |body: Option<Vec<u8>>, mut report: RegionPolicyReport| {
        report.duration_ms = started.elapsed().as_millis() as u64;
        RegionPolicyOutcome { body, report }
    };
    let rewritten = match rewrite_document(&mut doc, geo_by_server, cfg, &mut report) {
        Ok(changed) => changed,
        Err(reason) => {
            report.fallback_reason = Some(reason);
            return finish(None, report);
        }
    };
    let dropped = drop_direct_only_groups(&mut doc, cfg.drop_direct_only_groups);
    let changed = dropped || remove_output_groups(&mut doc, &cfg.removed_groups) || rewritten;
    if !changed {
        return finish(None, report);
    }
    match serde_yaml::to_string(&doc) {
        Ok(rendered) => finish(Some(rendered.into_bytes()), report),
        Err(_) => {
            report.fallback_reason = Some("serialize_failed".into());
            finish(None, report)
        }
    }
}

/// Parse a Clash-family YAML body and rewrite region groups/selector members.
/// Returns `body: None` when the body is unchanged or unparseable.
#[cfg(test)]
pub fn process_clash_yaml(
    body: &[u8],
    geo_by_server: &HashMap<String, GeoDecision>,
    cfg: &RegionPolicyConfig,
) -> RegionPolicyOutcome {
    match parse_clash_document(body) {
        Ok(doc) => process_clash_document(doc, geo_by_server, cfg),
        Err(reason) => skipped_clash_outcome(reason),
    }
}

fn valid_http_url(raw: &str) -> bool {
    !raw.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        && url::Url::parse(raw).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        })
}

fn normalize_selector_list(list: Vec<String>) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in list {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        if name.chars().count() > 80 {
            return Err("选择器名称不能超过 80 个字符".into());
        }
        if name.chars().any(char::is_control) {
            return Err("选择器名称不能包含控制字符".into());
        }
        let key = canonical_selector_key(name);
        if out.iter().any(|item| canonical_selector_key(item) == key) {
            continue;
        }
        out.push(name.to_string());
        if out.len() > 200 {
            return Err("选择器策略条目过多（最多 200 个）".into());
        }
    }
    Ok(out)
}

fn normalize_selector_profile(
    profile: SelectorPolicyProfile,
) -> Result<SelectorPolicyProfile, String> {
    let mut preferred: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (raw_selector, raw_regions) in profile.preferred {
        let selector = raw_selector.trim();
        if selector.is_empty() {
            continue;
        }
        if selector.chars().count() > 80 {
            return Err("选择器名称不能超过 80 个字符".into());
        }
        if selector.chars().any(char::is_control) {
            return Err("选择器名称不能包含控制字符".into());
        }
        let mut regions: Vec<String> = Vec::new();
        for raw_code in raw_regions {
            let code = raw_code.trim().to_ascii_uppercase();
            if code.is_empty() {
                continue;
            }
            if regions::region_by_iso2(&code).is_none() {
                return Err(format!("偏好地区代码无效：{code}"));
            }
            if !regions.contains(&code) {
                regions.push(code);
            }
        }
        if regions.is_empty() {
            continue;
        }
        let key = canonical_selector_key(selector);
        preferred.retain(|existing, _| canonical_selector_key(existing) != key);
        preferred.insert(selector.to_string(), regions);
        if preferred.len() > 200 {
            return Err("选择器策略条目过多（最多 200 个）".into());
        }
    }
    Ok(SelectorPolicyProfile {
        all: normalize_selector_list(profile.all)?,
        regions: normalize_selector_list(profile.regions)?,
        append: normalize_selector_list(profile.append)?,
        keep: normalize_selector_list(profile.keep)?,
        none: normalize_selector_list(profile.none)?,
        preferred,
    })
}

fn normalize_group_template(
    mut profile: RegionGroupTemplateProfile,
) -> Result<RegionGroupTemplateProfile, String> {
    let kind = profile.kind.trim().to_ascii_lowercase();
    let kind = if kind.is_empty() {
        "url-test".to_string()
    } else {
        kind
    };
    if !matches!(kind.as_str(), "select" | "url-test" | "fallback" | "load-balance") {
        return Err("地区组类型无效（支持 select / url-test / fallback / load-balance）".into());
    }
    let url = profile.url.trim().to_string();
    if kind != "select" {
        if url.is_empty() || url.chars().count() > 1024 || !valid_http_url(&url) {
            return Err("地区组测试地址需为有效的 http(s) 链接（最多 1024 个字符）".into());
        }
    } else if !url.is_empty() && (url.chars().count() > 1024 || !valid_http_url(&url)) {
        return Err("地区组测试地址需为有效的 http(s) 链接（最多 1024 个字符）".into());
    }
    let interval = if profile.interval == 0 { 300 } else { profile.interval.clamp(10, 86_400) };
    let tolerance = profile.tolerance.min(5_000);
    let timeout = profile.timeout.and_then(|value| (value > 0).then(|| value.clamp(1, 120)));
    profile.kind = kind;
    profile.url = url;
    profile.interval = interval;
    profile.timeout = timeout;
    profile.tolerance = tolerance;
    Ok(profile)
}

/// Validate and normalize a shared rule post-processing profile before saving.
pub fn normalize_rule_postprocess(
    mut profile: RulePostprocessProfile,
) -> Result<RulePostprocessProfile, String> {
    let base_source = profile.base_source.trim().to_ascii_lowercase();
    let base_source = if base_source.is_empty() {
        "builtin".to_string()
    } else {
        base_source
    };
    if !matches!(base_source.as_str(), "builtin" | "upstream") {
        return Err("规则基座来源无效（支持 builtin / upstream）".into());
    }
    let upstream_url = profile.upstream_url.trim().to_string();
    if base_source == "upstream"
        && (upstream_url.is_empty()
            || upstream_url.chars().count() > 1024
            || !valid_http_url(&upstream_url))
    {
        return Err("自定义上游规则地址需为有效的 http(s) 链接（最多 1024 个字符）".into());
    }
    let mut naming = profile.region_naming_format.trim().to_string();
    if naming.is_empty() {
        naming = RulePostprocessProfile::default().region_naming_format;
    }
    if naming.chars().count() > 64 {
        return Err("地区组命名格式不能超过 64 个字符".into());
    }
    if naming.chars().any(char::is_control) {
        return Err("地区组命名格式不能包含控制字符".into());
    }
    let allowed_placeholders = ["{flag}", "{name}", "{name_en}", "{iso}"];
    if !allowed_placeholders.iter().any(|token| naming.contains(token)) {
        return Err("地区组命名格式至少需要包含 {flag}、{name}、{name_en}、{iso} 之一".into());
    }
    let mut leftover = naming.clone();
    for token in allowed_placeholders {
        leftover = leftover.replace(token, "");
    }
    if leftover.contains('{') || leftover.contains('}') {
        return Err("地区组命名格式包含不支持的占位符（支持 {flag}、{name}、{name_en}、{iso}）".into());
    }
    let mut fallback_name = profile.region_fallback_name.trim().to_string();
    if fallback_name.is_empty() {
        fallback_name = RulePostprocessProfile::default().region_fallback_name;
    }
    if fallback_name.chars().count() > 40 {
        return Err("兜底分组名称不能超过 40 个字符".into());
    }
    if fallback_name.chars().any(char::is_control) {
        return Err("兜底分组名称不能包含控制字符".into());
    }
    let template = normalize_group_template(profile.region_group_template)?;
    let selectors = normalize_selector_profile(profile.region_selectors)?;
    let mut aliases: Vec<RegionAliasRule> = Vec::new();
    for item in profile.region_aliases {
        let token = item.token.trim().to_string();
        if token.is_empty() {
            continue;
        }
        if token.chars().count() > 40 {
            return Err("自定义识别词长度不能超过 40 个字符".into());
        }
        if token.chars().any(char::is_control) {
            return Err("自定义识别词不能包含控制字符".into());
        }
        let code = item.iso2.trim().to_ascii_uppercase();
        if regions::region_by_iso2(&code).is_none() {
            return Err(format!("自定义识别词「{token}」的地区代码无效"));
        }
        if aliases
            .iter()
            .any(|existing| existing.token.to_lowercase() == token.to_lowercase())
        {
            continue;
        }
        if aliases.len() >= 256 {
            return Err("自定义识别词数量不能超过 256 个".into());
        }
        aliases.push(RegionAliasRule { token, iso2: code });
    }
    let mut extra_rules: Vec<String> = Vec::new();
    for raw in profile.extra_rules {
        let rule = raw.trim().to_string();
        if rule.is_empty() {
            continue;
        }
        if rule.chars().count() > 512 {
            return Err("追加规则不能超过 512 个字符".into());
        }
        if rule.chars().any(char::is_control) {
            return Err("追加规则不能包含控制字符".into());
        }
        let parts: Vec<&str> = rule.split(',').map(str::trim).collect();
        if parts.len() < 2 || parts.iter().any(|part| part.is_empty()) {
            return Err(format!("追加规则格式无效：{rule}"));
        }
        if extra_rules.iter().any(|existing| existing == &rule) {
            continue;
        }
        if extra_rules.len() >= 200 {
            return Err("追加规则不能超过 200 条".into());
        }
        extra_rules.push(rule);
    }
    let mut removed_groups: Vec<String> = Vec::new();
    for raw in profile.removed_groups {
        let name = raw.trim().to_string();
        if name.is_empty() {
            continue;
        }
        if name.chars().count() > 80 {
            return Err("移除策略组名称不能超过 80 个字符".into());
        }
        if name.chars().any(char::is_control) {
            return Err("移除策略组名称不能包含控制字符".into());
        }
        if removed_groups.iter().any(|existing| existing == &name) {
            continue;
        }
        if removed_groups.len() >= 100 {
            return Err("移除策略组不能超过 100 个".into());
        }
        removed_groups.push(name);
    }
    profile.base_source = base_source;
    profile.upstream_url = upstream_url;
    profile.region_naming_format = naming;
    profile.region_fallback_name = fallback_name;
    profile.region_group_template = template;
    profile.region_selectors = selectors;
    profile.region_aliases = aliases;
    profile.extra_rules = extra_rules;
    profile.removed_groups = removed_groups;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_yaml() -> &'static str {
        r#"
mixed-port: 7890
proxies:
  - name: "🇭🇰 HK 01"
    type: vless
    server: hk.example.com
    port: 443
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
    port: 443
  - name: "TR Istanbul"
    type: vless
    server: tr.example.com
    port: 443
  - name: "node-in-01"
    type: vless
    server: in.example.com
    port: 443
  - name: "专线 01"
    type: vless
    server: unknown.example.com
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["♻️ 自动选择", "🇭🇰 香港节点", "🇺🇲 美国节点", "☑️ 手动切换", "DIRECT"]
  - name: "♻️ 自动选择"
    type: url-test
    proxies: ["🇭🇰 香港节点", "🇺🇲 美国节点"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🤖 OpenAi"
    type: select
    proxies: ["🚀 节点选择", "🇭🇰 香港节点", "🇺🇲 美国节点", "DIRECT"]
  - name: "📺 巴哈姆特"
    type: select
    proxies: ["🇺🇲 美国节点", "🚀 节点选择", "DIRECT"]
  - name: "🌏 国内媒体"
    type: select
    proxies: ["DIRECT", "🇭🇰 香港节点", "🇺🇲 美国节点"]
  - name: "🛑 广告拦截"
    type: select
    proxies: ["REJECT", "DIRECT"]
  - name: "☑️ 手动切换"
    type: select
    proxies: ["🇭🇰 HK 01", "🇩🇪 德国 01", "TR Istanbul", "node-in-01", "专线 01"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: ["DIRECT"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇺🇲 美国节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#
    }

    fn group_members(doc: &Value, name: &str) -> Vec<String> {
        doc.get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| group.get("name").and_then(Value::as_str) == Some(name))
            .and_then(|group| group.get("proxies"))
            .and_then(Value::as_sequence)
            .map(|members| {
                members
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn group_names(doc: &Value) -> Vec<String> {
        doc.get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(|group| group.get("name").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    }

    fn process(yaml: &str, geo: &HashMap<String, GeoDecision>, cfg: &RegionPolicyConfig) -> (Option<Value>, RegionPolicyReport) {
        let outcome = process_clash_yaml(yaml.as_bytes(), geo, cfg);
        let doc = outcome
            .body
            .as_deref()
            .map(|body| serde_yaml::from_slice::<Value>(body).unwrap());
        (doc, outcome.report)
    }

    #[test]
    fn creates_dynamic_region_groups_and_updates_selectors() {
        let cfg = RegionPolicyConfig::default();
        let (doc, report) = process(sample_yaml(), &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        assert_eq!(report.country_counts.get("DE"), Some(&1));
        assert_eq!(report.country_counts.get("TR"), Some(&1));
        assert_eq!(report.country_counts.get("IN"), Some(&1));
        assert_eq!(report.unmatched, 1);
        assert_eq!(report.source_counts.fallback, 1);
        assert_eq!(report.groups_removed, 1);
        assert!(report.groups_created.contains(&"🇩🇪 德国节点".to_string()));
        assert!(report.groups_created.contains(&"🇹🇷 土耳其节点".to_string()));
        assert!(report.groups_created.contains(&"🇮🇳 印度节点".to_string()));
        assert!(report.groups_created.contains(&default_fallback_group_name().to_string()));

        let names = group_names(&doc);
        // The empty template group for the US is removed; only present countries remain.
        assert!(!names.iter().any(|name| name.contains("美国节点")), "{names:?}");
        let hk_idx = names.iter().position(|name| name == "🇭🇰 香港节点").unwrap();
        let de_idx = names.iter().position(|name| name == "🇩🇪 德国节点").unwrap();
        assert_eq!(de_idx, hk_idx + 1);
        assert!(de_idx < names.iter().position(|name| name == "🇮🇳 印度节点").unwrap());
        assert!(names.iter().position(|name| name == "🇮🇳 印度节点").unwrap()
            < names.iter().position(|name| name == "🇹🇷 土耳其节点").unwrap());
        assert_eq!(names.last().map(String::as_str), Some(default_fallback_group_name()));

        assert_eq!(group_members(&doc, "🇭🇰 香港节点"), vec!["🇭🇰 HK 01"]);
        assert_eq!(group_members(&doc, "🇩🇪 德国节点"), vec!["🇩🇪 德国 01"]);
        assert_eq!(group_members(&doc, "🇹🇷 土耳其节点"), vec!["TR Istanbul"]);
        assert_eq!(group_members(&doc, "🇮🇳 印度节点"), vec!["node-in-01"]);
        assert_eq!(group_members(&doc, default_fallback_group_name()), vec!["专线 01"]);

        let main = group_members(&doc, "🚀 节点选择");
        assert_eq!(
            main,
            vec![
                "♻️ 自动选择",
                "🇭🇰 香港节点",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                default_fallback_group_name(),
                "☑️ 手动切换",
                "DIRECT",
            ]
        );

        // The auto-test selector is rebuilt from dynamic region groups only.
        assert_eq!(
            group_members(&doc, "♻️ 自动选择"),
            vec![
                "🇭🇰 香港节点",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                default_fallback_group_name(),
            ]
        );
        assert_eq!(
            group_members(&doc, "🤖 OpenAi"),
            vec![
                "🚀 节点选择",
                "🇭🇰 香港节点",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                default_fallback_group_name(),
                "DIRECT",
            ]
        );

        // Preferred TW for 巴哈姆特 is absent because there are no TW nodes.
        assert_eq!(
            group_members(&doc, "📺 巴哈姆特"),
            vec!["🚀 节点选择", "DIRECT"]
        );
        assert_eq!(
            group_members(&doc, "🌏 国内媒体"),
            vec!["DIRECT", "🇭🇰 香港节点", "🇩🇪 德国节点", "🇮🇳 印度节点", "🇹🇷 土耳其节点"]
        );
        assert_eq!(group_members(&doc, "🛑 广告拦截"), vec!["REJECT", "DIRECT"]);
        assert_eq!(group_members(&doc, "☑️ 手动切换").len(), 5);
        assert_eq!(
            doc.get("rules").and_then(Value::as_sequence).unwrap(),
            &vec![Value::String("MATCH,🚀 节点选择".into())]
        );

        let de_group = doc
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| group.get("name").and_then(Value::as_str) == Some("🇩🇪 德国节点"))
            .unwrap();
        assert_eq!(de_group.get("type").and_then(Value::as_str), Some("url-test"));
        assert_eq!(de_group.get("interval").and_then(Value::as_u64), Some(300));
        assert!(de_group.get("filter").is_none());
    }

    #[test]
    fn rewrite_is_idempotent() {
        let cfg = RegionPolicyConfig::default();
        let outcome = process_clash_yaml(sample_yaml().as_bytes(), &HashMap::new(), &cfg);
        let first = outcome.body.expect("changed");
        let second = process_clash_yaml(&first, &HashMap::new(), &cfg);
        assert!(second.body.is_none(), "second run must be a no-op");
        assert_eq!(second.report.unmatched, 1);
        assert!(second.report.groups_created.is_empty());
        assert_eq!(second.report.groups_removed, 0);
    }

    #[test]
    fn does_not_prune_dynamic_filter_groups_and_creates_without_template() {
        let cfg = RegionPolicyConfig::default();
        let yaml = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
proxy-groups:
  - name: "🇭🇰 香港节点"
    type: url-test
    use: [provider]
    filter: "hk"
    proxies: [DIRECT]
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
"#;
        let (doc, _) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("dynamic country group is created even without a template");
        let hk = doc
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| group.get("name").and_then(Value::as_str) == Some("🇭🇰 香港节点"))
            .unwrap();
        assert_eq!(hk.get("filter").and_then(Value::as_str), Some("hk"));
        assert_eq!(group_members(&doc, "🇭🇰 香港节点"), vec!["DIRECT"]);
        assert_eq!(group_members(&doc, "🇩🇪 德国节点"), vec!["🇩🇪 德国 01"]);
        assert_eq!(
            group_members(&doc, "🚀 节点选择"),
            vec!["🇭🇰 香港节点", "🇩🇪 德国节点", "DIRECT"]
        );
        let de = doc
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| group.get("name").and_then(Value::as_str) == Some("🇩🇪 德国节点"))
            .unwrap();
        assert_eq!(de.get("type").and_then(Value::as_str), Some("url-test"));
        assert_eq!(
            de.get("url").and_then(Value::as_str),
            Some("http://www.gstatic.com/generate_204")
        );
        assert_eq!(de.get("interval").and_then(Value::as_u64), Some(300));
        assert_eq!(de.get("tolerance").and_then(Value::as_u64), Some(50));

        let no_template = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇩🇪 德国 01", "DIRECT"]
"#;
        let (doc, _) = process(no_template, &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten without template region groups");
        assert_eq!(group_members(&doc, "🇩🇪 德国节点"), vec!["🇩🇪 德国 01"]);
        assert_eq!(
            group_members(&doc, "🚀 节点选择"),
            vec!["🇩🇪 德国 01", "🇩🇪 德国节点", "DIRECT"]
        );
    }

    #[test]
    fn malformed_or_unrelated_yaml_is_left_untouched() {
        let cfg = RegionPolicyConfig::default();
        let outcome = process_clash_yaml(b"not: [valid", &HashMap::new(), &cfg);
        assert!(outcome.body.is_none());
        assert_eq!(outcome.report.fallback_reason.as_deref(), Some("not_clash_yaml"));
        let malformed = b"proxies:\n  - name: x\nproxy-groups:\n  - [broken";
        let outcome = process_clash_yaml(malformed, &HashMap::new(), &cfg);
        assert!(outcome.body.is_none());
        assert_eq!(outcome.report.fallback_reason.as_deref(), Some("parse_failed"));
        let outcome = process_clash_yaml(b"a: 1\n", &HashMap::new(), &cfg);
        assert!(outcome.body.is_none());
        assert_eq!(outcome.report.fallback_reason.as_deref(), Some("not_clash_yaml"));
    }

    #[test]
    fn geo_fallback_and_conflict_policy_are_applied() {
        let mut geo = HashMap::new();
        geo.insert("hk.example.com".into(), GeoDecision::high("IN"));
        geo.insert("de.example.com".into(), GeoDecision::high("DE"));
        geo.insert("tr.example.com".into(), GeoDecision::high("TR"));
        geo.insert("in.example.com".into(), GeoDecision::high("TR"));
        geo.insert("unknown.example.com".into(), GeoDecision::high("GB"));

        let cfg = RegionPolicyConfig::default();
        let (doc, report) = process(sample_yaml(), &geo, &cfg);
        let doc = doc.expect("rewritten");
        assert_eq!(group_members(&doc, "🇭🇰 香港节点"), vec!["🇭🇰 HK 01"]);
        assert_eq!(report.conflicts, 2);
        assert_eq!(report.source_counts.server_geo, 2);
        assert_eq!(report.unmatched, 0);
        assert!(!group_names(&doc).iter().any(|name| name == default_fallback_group_name()));
        assert_eq!(group_members(&doc, "🇬🇧 英国节点"), vec!["专线 01"]);
        assert_eq!(group_members(&doc, "🇹🇷 土耳其节点"), vec!["TR Istanbul", "node-in-01"]);

        let cfg_geo = RegionPolicyConfig {
            conflict: ConflictPolicy::GeoFirst,
            ..RegionPolicyConfig::default()
        };
        let (doc, _) = process(sample_yaml(), &geo, &cfg_geo);
        let doc = doc.expect("rewritten");
        assert_eq!(group_members(&doc, "🇮🇳 印度节点"), vec!["🇭🇰 HK 01"]);
        assert!(!group_names(&doc).iter().any(|name| name == "🇭🇰 香港节点"));

        let cfg_off = RegionPolicyConfig {
            geo_fallback: false,
            ..RegionPolicyConfig::default()
        };
        let (doc, report) = process(sample_yaml(), &geo, &cfg_off);
        let doc = doc.expect("rewritten");
        assert_eq!(report.source_counts.server_geo, 0);
        assert_eq!(report.unmatched, 1);
        assert_eq!(group_members(&doc, default_fallback_group_name()), vec!["专线 01"]);
        assert!(!group_names(&doc).iter().any(|name| name == "🇬🇧 英国节点"));
    }

    #[test]
    fn prunes_unused_template_region_groups_and_references() {
        let cfg = RegionPolicyConfig::default();
        let yaml = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: 10.0.0.1
  - name: "TR Istanbul"
    type: vless
    server: 10.0.0.2
  - name: "node-in-01"
    type: vless
    server: 10.0.0.3
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["♻️ 自动选择", "🇭🇰 香港节点", "🇹🇼 台湾节点", "🇸🇬 狮城节点", "🇯🇵 日本节点", "🇺🇲 美国节点", "🇰🇷 韩国节点", "📶 官方优选", "☑️ 手动切换", "DIRECT"]
  - name: "♻️ 自动选择"
    type: url-test
    proxies: ["🇭🇰 香港节点", "🇸🇬 狮城节点", "🇯🇵 日本节点", "🇰🇷 韩国节点"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🤖 OpenAi"
    type: select
    proxies: ["🚀 节点选择", "♻️ 自动选择", "🇸🇬 狮城节点", "🇭🇰 香港节点", "🇹🇼 台湾节点", "🇯🇵 日本节点", "🇺🇲 美国节点", "🇰🇷 韩国节点", "DIRECT"]
  - name: "📺 巴哈姆特"
    type: select
    proxies: ["🇹🇼 台湾节点", "🚀 节点选择", "☑️ 手动切换", "DIRECT"]
  - name: "📺 哔哩哔哩"
    type: select
    proxies: ["🎯 全球直连", "🇹🇼 台湾节点", "🇭🇰 香港节点"]
  - name: "🌏 国内媒体"
    type: select
    proxies: ["DIRECT", "🇭🇰 香港节点", "🇹🇼 台湾节点", "🇸🇬 狮城节点", "🇯🇵 日本节点", "☑️ 手动切换"]
  - name: "📢 谷歌FCM"
    type: select
    proxies: ["DIRECT", "🚀 节点选择", "🇺🇲 美国节点", "🇭🇰 香港节点", "🇹🇼 台湾节点", "🇸🇬 狮城节点", "🇯🇵 日本节点", "🇰🇷 韩国节点", "📶 官方优选", "☑️ 手动切换"]
  - name: "☑️ 手动切换"
    type: select
    proxies: ["🇩🇪 德国 01", "TR Istanbul", "node-in-01"]
  - name: "📶 官方优选"
    type: load-balance
    proxies: ["🇩🇪 德国 01"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🎯 全球直连"
    type: select
    proxies: ["DIRECT", "🚀 节点选择", "♻️ 自动选择"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: [DIRECT]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇯🇵 日本节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇺🇲 美国节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇹🇼 台湾节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇸🇬 狮城节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇰🇷 韩国节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let (doc, report) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        assert_eq!(report.groups_removed, 6);
        assert_eq!(
            report.groups_created,
            vec![
                "🇩🇪 德国节点".to_string(),
                "🇮🇳 印度节点".to_string(),
                "🇹🇷 土耳其节点".to_string()
            ]
        );
        let names = group_names(&doc);
        for removed in ["香港节点", "日本节点", "美国节点", "台湾节点", "狮城节点", "韩国节点"] {
            assert!(!names.iter().any(|name| name.contains(removed)), "{removed}: {names:?}");
        }
        for present in ["🇩🇪 德国节点", "🇮🇳 印度节点", "🇹🇷 土耳其节点"] {
            assert!(names.iter().any(|name| name == present), "{names:?}");
        }
        assert_eq!(
            group_members(&doc, "🇩🇪 德国节点"),
            vec!["🇩🇪 德国 01"]
        );
        assert_eq!(
            group_members(&doc, "🇮🇳 印度节点"),
            vec!["node-in-01"]
        );
        assert_eq!(
            group_members(&doc, "🇹🇷 土耳其节点"),
            vec!["TR Istanbul"]
        );
        assert_eq!(
            group_members(&doc, "🚀 节点选择"),
            vec![
                "♻️ 自动选择",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "📶 官方优选",
                "☑️ 手动切换",
                "DIRECT",
            ]
        );
        assert_eq!(
            group_members(&doc, "♻️ 自动选择"),
            vec!["🇩🇪 德国节点", "🇮🇳 印度节点", "🇹🇷 土耳其节点"]
        );
        assert_eq!(
            group_members(&doc, "🤖 OpenAi"),
            vec![
                "🚀 节点选择",
                "♻️ 自动选择",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "DIRECT",
            ]
        );
        assert_eq!(
            group_members(&doc, "📺 巴哈姆特"),
            vec!["🚀 节点选择", "☑️ 手动切换", "DIRECT"]
        );
        assert_eq!(group_members(&doc, "📺 哔哩哔哩"), vec!["🎯 全球直连"]);
        assert_eq!(
            group_members(&doc, "🌏 国内媒体"),
            vec!["DIRECT", "🇩🇪 德国节点", "🇮🇳 印度节点", "🇹🇷 土耳其节点", "☑️ 手动切换"]
        );
        assert_eq!(
            group_members(&doc, "📢 谷歌FCM"),
            vec![
                "DIRECT",
                "🚀 节点选择",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "📶 官方优选",
                "☑️ 手动切换",
            ]
        );
        assert_eq!(
            group_members(&doc, "🎯 全球直连"),
            vec!["DIRECT", "🚀 节点选择", "♻️ 自动选择"]
        );
        let serialized = serde_yaml::to_string(&doc).unwrap();
        for removed in ["香港节点", "日本节点", "美国节点", "台湾节点", "狮城节点", "韩国节点"] {
            assert!(!serialized.contains(removed), "dangling reference to {removed}");
        }
    }

    #[test]
    fn preferred_selectors_only_include_present_regions() {
        let cfg = RegionPolicyConfig::default();
        let yaml = r#"
proxies:
  - name: "🇹🇼 TW 01"
    type: vless
    server: 10.0.0.1
  - name: "🇭🇰 HK 01"
    type: vless
    server: 10.0.0.2
  - name: "🇩🇪 德国 01"
    type: vless
    server: 10.0.0.3
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "🇹🇼 台湾节点", "🇺🇲 美国节点", "DIRECT"]
  - name: "📺 巴哈姆特"
    type: select
    proxies: ["🇹🇼 台湾节点", "🚀 节点选择", "☑️ 手动切换", "DIRECT"]
  - name: "📺 哔哩哔哩"
    type: select
    proxies: ["🎯 全球直连", "🇹🇼 台湾节点", "🇭🇰 香港节点"]
  - name: "🎯 全球直连"
    type: select
    proxies: ["DIRECT", "🚀 节点选择"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇹🇼 台湾节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇺🇲 美国节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let (doc, report) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        assert_eq!(report.groups_removed, 1);
        let names = group_names(&doc);
        assert!(!names.iter().any(|name| name.contains("美国节点")));
        let bimbo = group_members(&doc, "📺 哔哩哔哩");
        assert_eq!(bimbo, vec!["🎯 全球直连", "🇹🇼 台湾节点", "🇭🇰 香港节点"]);
        let bahamut = group_members(&doc, "📺 巴哈姆特");
        assert_eq!(
            bahamut,
            vec!["🇹🇼 台湾节点", "🚀 节点选择", "☑️ 手动切换", "DIRECT"]
        );
    }

    #[test]
    fn drops_direct_only_groups_and_rewrites_references() {
        let yaml = r#"proxies:
  - name: "🇭🇰 香港 01"
    type: vless
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["DIRECT"]
  - name: "☁️ CloudFlareCDN"
    type: select
    proxies: ["🚀 节点选择", "🇭🇰 香港节点"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: ["🇭🇰 香港 01"]
rules:
  - "MATCH,🚀 节点选择"
  - "DOMAIN-SUFFIX,example.com,☁️ CloudFlareCDN"
"#;
        let mut doc: Value = serde_yaml::from_str(yaml).unwrap();
        assert!(super::drop_direct_only_groups(&mut doc, true));
        let groups = doc["proxy-groups"].as_sequence().unwrap();
        assert!(
            !groups
                .iter()
                .any(|g| g.get("name").and_then(Value::as_str) == Some("🚀 节点选择"))
        );
        let cloudflare = groups
            .iter()
            .find(|g| g.get("name").and_then(Value::as_str) == Some("☁️ CloudFlareCDN"))
            .unwrap();
        let members: Vec<&str> = cloudflare
            .get("proxies")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(members, vec!["DIRECT", "🇭🇰 香港节点"]);
        let rules: Vec<&str> = doc["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            rules,
            vec!["MATCH,DIRECT", "DOMAIN-SUFFIX,example.com,☁️ CloudFlareCDN"]
        );

        let mut disabled: Value = serde_yaml::from_str(yaml).unwrap();
        assert!(!super::drop_direct_only_groups(&mut disabled, false));
    }

    #[test]
    fn builtin_style_selectors_add_only_existing_dynamic_regions() {
        let cfg = RegionPolicyConfig::default();
        let yaml = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: 10.0.0.1
  - name: "TR Istanbul"
    type: vless
    server: 10.0.0.2
  - name: "node-in-01"
    type: vless
    server: 10.0.0.3
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["♻️ 自动选择", "📶 官方优选", "☑️ 手动切换", "DIRECT"]
  - name: "♻️ 自动选择"
    type: url-test
    proxies: ["🇩🇪 德国 01", "TR Istanbul", "node-in-01"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🤖 OpenAi"
    type: select
    proxies: ["🚀 节点选择", "♻️ 自动选择", "📶 官方优选", "☑️ 手动切换", "DIRECT"]
  - name: "📺 巴哈姆特"
    type: select
    proxies: ["🚀 节点选择", "☑️ 手动切换", "DIRECT"]
  - name: "📺 哔哩哔哩"
    type: select
    proxies: ["🎯 全球直连"]
  - name: "🌏 国内媒体"
    type: select
    proxies: ["DIRECT", "☑️ 手动切换"]
  - name: "📢 谷歌FCM"
    type: select
    proxies: ["DIRECT", "🚀 节点选择", "📶 官方优选", "☑️ 手动切换"]
  - name: "🐟 漏网之鱼"
    type: select
    proxies: ["🚀 节点选择", "♻️ 自动选择", "DIRECT", "📶 官方优选", "☑️ 手动切换"]
  - name: "☑️ 手动切换"
    type: select
    proxies: ["🇩🇪 德国 01", "TR Istanbul", "node-in-01"]
  - name: "📶 官方优选"
    type: load-balance
    proxies: ["🇩🇪 德国 01"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🎯 全球直连"
    type: select
    proxies: ["DIRECT", "🚀 节点选择", "♻️ 自动选择"]
rules:
  - MATCH,🚀 节点选择
"#;
        let outcome = process_clash_yaml(yaml.as_bytes(), &HashMap::new(), &cfg);
        let doc: Value = serde_yaml::from_slice(outcome.body.as_deref().unwrap()).unwrap();
        assert_eq!(
            outcome.report.groups_created,
            vec![
                "🇩🇪 德国节点".to_string(),
                "🇮🇳 印度节点".to_string(),
                "🇹🇷 土耳其节点".to_string()
            ]
        );
        assert!(!group_names(&doc).iter().any(|name| name.contains("台湾节点")));
        assert_eq!(
            group_members(&doc, "♻️ 自动选择"),
            vec!["🇩🇪 德国节点", "🇮🇳 印度节点", "🇹🇷 土耳其节点"]
        );
        assert_eq!(
            group_members(&doc, "🚀 节点选择"),
            vec![
                "♻️ 自动选择",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "📶 官方优选",
                "☑️ 手动切换",
                "DIRECT",
            ]
        );
        assert_eq!(
            group_members(&doc, "🤖 OpenAi"),
            vec![
                "🚀 节点选择",
                "♻️ 自动选择",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "📶 官方优选",
                "☑️ 手动切换",
                "DIRECT",
            ]
        );
        assert_eq!(
            group_members(&doc, "📺 巴哈姆特"),
            vec!["🚀 节点选择", "☑️ 手动切换", "DIRECT"]
        );
        assert_eq!(group_members(&doc, "📺 哔哩哔哩"), vec!["🎯 全球直连"]);
        assert_eq!(
            group_members(&doc, "🌏 国内媒体"),
            vec!["DIRECT", "🇩🇪 德国节点", "🇮🇳 印度节点", "🇹🇷 土耳其节点", "☑️ 手动切换"]
        );
        assert_eq!(
            group_members(&doc, "📢 谷歌FCM"),
            vec![
                "DIRECT",
                "🚀 节点选择",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "📶 官方优选",
                "☑️ 手动切换",
            ]
        );
        assert_eq!(
            group_members(&doc, "🐟 漏网之鱼"),
            vec![
                "🚀 节点选择",
                "♻️ 自动选择",
                "DIRECT",
                "🇩🇪 德国节点",
                "🇮🇳 印度节点",
                "🇹🇷 土耳其节点",
                "📶 官方优选",
                "☑️ 手动切换",
            ]
        );
        let second = process_clash_yaml(outcome.body.as_deref().unwrap(), &HashMap::new(), &cfg);
        assert!(second.body.is_none(), "rewritten builtin-style output must be idempotent");
    }

    #[test]
    fn removes_fallback_group_when_no_unmatched_nodes_remain() {
        let cfg = RegionPolicyConfig::default();
        let yaml = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: 10.0.0.1
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🌐 其他节点", "DIRECT"]
  - name: "🌐 其他节点"
    type: url-test
    proxies: ["old-node"]
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let (doc, report) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        assert_eq!(report.groups_removed, 1);
        assert!(!group_names(&doc).iter().any(|name| name == default_fallback_group_name()));
        assert_eq!(
            group_members(&doc, "🚀 节点选择"),
            vec!["🇩🇪 德国节点", "DIRECT"]
        );
    }

    #[test]
    fn unknown_selectors_with_multiple_kept_region_refs_append_new_groups() {
        let cfg = RegionPolicyConfig::default();
        let yaml = r#"
proxies:
  - name: "🇭🇰 HK 01"
    type: vless
    server: 10.0.0.1
  - name: "🇯🇵 JP 01"
    type: vless
    server: 10.0.0.2
  - name: "🇩🇪 德国 01"
    type: vless
    server: 10.0.0.3
proxy-groups:
  - name: "自定义组"
    type: select
    proxies: ["🇭🇰 香港节点", "🇯🇵 日本节点", "DIRECT"]
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "🇯🇵 日本节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇯🇵 日本节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
        let (doc, _) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        assert_eq!(
            group_members(&doc, "自定义组"),
            vec!["🇭🇰 香港节点", "🇯🇵 日本节点", "🇩🇪 德国节点", "DIRECT"]
        );
    }

    #[test]
    fn custom_priority_controls_new_group_order() {
        let cfg = RegionPolicyConfig {
            priority: vec!["TR".into(), "IN".into(), "DE".into()],
            ..RegionPolicyConfig::default()
        };
        let outcome = process_clash_yaml(sample_yaml().as_bytes(), &HashMap::new(), &cfg);
        let doc: Value = serde_yaml::from_slice(outcome.body.as_deref().unwrap()).unwrap();
        let names = group_names(&doc);
        let tr = names.iter().position(|name| name == "🇹🇷 土耳其节点").unwrap();
        let ind = names.iter().position(|name| name == "🇮🇳 印度节点").unwrap();
        let de = names.iter().position(|name| name == "🇩🇪 德国节点").unwrap();
        assert!(tr < ind && ind < de, "{names:?}");
    }

    #[test]
    fn profile_controls_naming_fallback_template_and_prune() {
        let cfg = RegionPolicyConfig {
            naming_format: "{flag}{iso}".into(),
            fallback_name: "🧩 兜底".into(),
            fallback_enabled: true,
            prune_unused: false,
            group_template: Some(RegionGroupTemplateProfile {
                kind: "fallback".into(),
                url: "https://example.com/204".into(),
                interval: 120,
                timeout: Some(5),
                tolerance: 10,
            }),
            ..RegionPolicyConfig::default()
        };
        let (doc, _) = process(sample_yaml(), &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        let names = group_names(&doc);
        assert!(names.iter().any(|name| name == "🇺🇲 美国节点"), "prune disabled keeps empty template group: {names:?}");
        assert_eq!(group_members(&doc, "🇩🇪DE"), vec!["🇩🇪 德国 01"]);
        assert_eq!(group_members(&doc, "🇮🇳IN"), vec!["node-in-01"]);
        assert_eq!(group_members(&doc, "🇹🇷TR"), vec!["TR Istanbul"]);
        assert_eq!(group_members(&doc, "🧩 兜底"), vec!["专线 01"]);
        let de = doc
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| group.get("name").and_then(Value::as_str) == Some("🇩🇪DE"))
            .unwrap();
        assert_eq!(de.get("type").and_then(Value::as_str), Some("fallback"));
        assert_eq!(de.get("url").and_then(Value::as_str), Some("https://example.com/204"));
        assert_eq!(de.get("interval").and_then(Value::as_u64), Some(120));
        assert_eq!(de.get("timeout").and_then(Value::as_u64), Some(5));
        assert_eq!(de.get("tolerance").and_then(Value::as_u64), Some(10));
        let main = group_members(&doc, "🚀 节点选择");
        for expected in ["🇩🇪DE", "🇮🇳IN", "🇹🇷TR", "🧩 兜底"] {
            assert!(main.contains(&expected.to_string()), "{main:?}");
        }
        assert!(main.contains(&"🇺🇲 美国节点".to_string()));

        let cfg_off = RegionPolicyConfig {
            fallback_enabled: false,
            ..RegionPolicyConfig::default()
        };
        let (doc, report) = process(sample_yaml(), &HashMap::new(), &cfg_off);
        let doc = doc.expect("rewritten");
        assert_eq!(report.unmatched, 1);
        assert!(!group_names(&doc).iter().any(|name| name == default_fallback_group_name()));
        let main = group_members(&doc, "🚀 节点选择");
        assert!(!main.iter().any(|name| name == default_fallback_group_name()));
        assert!(group_members(&doc, "☑️ 手动切换").contains(&"专线 01".to_string()));
    }

    #[test]
    fn profile_custom_aliases_and_extra_rules() {
        let cfg = RegionPolicyConfig {
            aliases: vec![
                RegionAliasRule { token: "iplc".into(), iso2: "GB".into() },
                RegionAliasRule { token: "transit".into(), iso2: "JP".into() },
            ],
            extra_rules: vec![
                "DOMAIN-SUFFIX,example.com,🚀 节点选择".into(),
                "DOMAIN-SUFFIX,example.org,🚀 节点选择".into(),
            ],
            ..RegionPolicyConfig::default()
        };
        let yaml = r#"
proxies:
  - name: "iplc-01"
    type: vless
    server: 10.0.0.1
  - name: "transit-02"
    type: vless
    server: 10.0.0.2
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["DIRECT"]
  - name: "☑️ 手动切换"
    type: select
    proxies: ["iplc-01", "transit-02"]
rules:
  - DOMAIN-SUFFIX,keep.example,DIRECT
  - MATCH,🚀 节点选择
"#;
        let outcome = process_clash_yaml(yaml.as_bytes(), &HashMap::new(), &cfg);
        let doc: Value = serde_yaml::from_slice(outcome.body.as_deref().unwrap()).unwrap();
        assert_eq!(group_members(&doc, "🇬🇧 英国节点"), vec!["iplc-01"]);
        assert_eq!(group_members(&doc, "🇯🇵 日本节点"), vec!["transit-02"]);
        let rules: Vec<&str> = doc
            .get("rules")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            rules,
            vec![
                "DOMAIN-SUFFIX,keep.example,DIRECT",
                "DOMAIN-SUFFIX,example.com,🚀 节点选择",
                "DOMAIN-SUFFIX,example.org,🚀 节点选择",
                "MATCH,🚀 节点选择",
            ]
        );
        let second = process_clash_yaml(outcome.body.as_deref().unwrap(), &HashMap::new(), &cfg);
        assert!(second.body.is_none(), "extra rules and aliases must be idempotent");
    }

    #[test]
    fn removes_named_groups_and_retargets_rules_and_members() {
        let yaml = r#"proxies:
  - name: "节点 A"
    type: ss
    server: a.example.com
    port: 443
    cipher: aes-128-gcm
    password: test
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["📺 哔哩哔哩", "DIRECT"]
  - name: "📺 哔哩哔哩"
    type: select
    proxies: ["DIRECT"]
  - name: "📲 电报消息"
    type: select
    proxies: ["🚀 节点选择", "DIRECT"]
rules:
  - DOMAIN-SUFFIX,bilibili.com,📺 哔哩哔哩
  - DOMAIN-SUFFIX,telegram.org,📲 电报消息
  - MATCH,📲 电报消息
"#;
        let cfg = RegionPolicyConfig {
            fallback_enabled: false,
            prune_unused: false,
            removed_groups: vec!["📺 *".into(), "📲 电报消息".into()],
            ..RegionPolicyConfig::default()
        };
        let (doc, _) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("named groups should be removed");
        let names = group_names(&doc);
        assert!(!names.iter().any(|name| name == "📺 哔哩哔哩"));
        assert!(!names.iter().any(|name| name == "📲 电报消息"));
        assert_eq!(group_members(&doc, "🚀 节点选择"), vec!["DIRECT"]);
        let rules: Vec<String> = doc
            .get("rules")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        assert!(rules.contains(&"DOMAIN-SUFFIX,bilibili.com,DIRECT".to_string()));
        assert!(rules.contains(&"DOMAIN-SUFFIX,telegram.org,🚀 节点选择".to_string()));
        assert!(rules.contains(&"MATCH,🚀 节点选择".to_string()));

        let rendered = serde_yaml::to_string(&doc).unwrap();
        let (second, _) = process(&rendered, &HashMap::new(), &cfg);
        assert!(second.is_none(), "group removal must be idempotent");
    }

    #[test]
    fn profile_selector_policy_overrides_default_modes() {
        let cfg = RegionPolicyConfig {
            selectors: Some(SelectorPolicyProfile {
                all: vec!["🚀 节点选择".into()],
                ..SelectorPolicyProfile::default()
            }),
            ..RegionPolicyConfig::default()
        };
        let (doc, _) = process(sample_yaml(), &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        let main = group_members(&doc, "🚀 节点选择");
        assert!(main.contains(&"🇩🇪 德国节点".to_string()));
        let openai = group_members(&doc, "🤖 OpenAi");
        assert!(!openai.contains(&"🇩🇪 德国节点".to_string()), "{openai:?}");
        assert_eq!(group_members(&doc, "♻️ 自动选择"), vec!["🇭🇰 香港节点"]);
    }

    #[test]
    fn normalize_rule_postprocess_validates_and_normalizes() {
        let defaults = RulePostprocessProfile::default();
        assert_eq!(normalize_rule_postprocess(defaults.clone()).unwrap(), defaults);

        let mut valid = defaults.clone();
        valid.base_source = "upstream".into();
        valid.upstream_url = " https://example.com/custom.ini ".into();
        valid.region_naming_format = " {flag}-{iso} ".into();
        valid.region_fallback_name = " 兜底组 ".into();
        valid.region_group_template = RegionGroupTemplateProfile {
            kind: " URL-TEST ".into(),
            url: " https://example.com/204 ".into(),
            interval: 5,
            timeout: Some(0),
            tolerance: 99_999,
        };
        valid.region_aliases = vec![
            RegionAliasRule { token: " 法兰 ".into(), iso2: "de".into() },
            RegionAliasRule { token: "法兰".into(), iso2: "DE".into() },
        ];
        valid.region_selectors.all = vec![" 🚀 节点选择 ".into(), "🚀 节点选择".into()];
        valid.region_selectors.preferred = BTreeMap::from([(" 📺 巴哈姆特 ".into(), vec!["tw".into(), "TW".into()])]);
        valid.extra_rules = vec![
            " DOMAIN-SUFFIX,a.example,🚀 节点选择 ".into(),
            "DOMAIN-SUFFIX,a.example,🚀 节点选择".into(),
        ];
        let normalized = normalize_rule_postprocess(valid).unwrap();
        assert_eq!(normalized.upstream_url, "https://example.com/custom.ini");
        assert_eq!(normalized.region_naming_format, "{flag}-{iso}");
        assert_eq!(normalized.region_fallback_name, "兜底组");
        assert_eq!(normalized.region_group_template.kind, "url-test");
        assert_eq!(normalized.region_group_template.url, "https://example.com/204");
        assert_eq!(normalized.region_group_template.interval, 10);
        assert_eq!(normalized.region_group_template.timeout, None);
        assert_eq!(normalized.region_group_template.tolerance, 5000);
        assert_eq!(normalized.region_aliases.len(), 1);
        assert_eq!(normalized.region_aliases[0].iso2, "DE");
        assert_eq!(normalized.region_selectors.all, vec!["🚀 节点选择"]);
        assert_eq!(
            normalized.region_selectors.preferred.get("📺 巴哈姆特"),
            Some(&vec!["TW".to_string()])
        );
        assert_eq!(normalized.extra_rules.len(), 1);

        let mut bad = defaults.clone();
        bad.base_source = "other".into();
        assert!(normalize_rule_postprocess(bad).is_err());
        let mut bad = defaults.clone();
        bad.base_source = "upstream".into();
        bad.upstream_url = "ftp://example.com/a.ini".into();
        assert!(normalize_rule_postprocess(bad).is_err());
        let mut bad = defaults.clone();
        bad.region_naming_format = "{flag} {unknown}".into();
        assert!(normalize_rule_postprocess(bad).is_err());
        let mut bad = defaults.clone();
        bad.region_naming_format = "固定名字".into();
        assert!(normalize_rule_postprocess(bad).is_err());
        let mut bad = defaults.clone();
        bad.region_group_template.kind = "relay".into();
        assert!(normalize_rule_postprocess(bad).is_err());
        let mut bad = defaults.clone();
        bad.region_aliases = vec![RegionAliasRule { token: "x".into(), iso2: "ZZ".into() }];
        assert!(normalize_rule_postprocess(bad).is_err());
        let mut bad = defaults.clone();
        bad.extra_rules = vec!["INVALID_RULE".into()];
        assert!(normalize_rule_postprocess(bad).is_err());
    }

    #[test]
    fn drop_direct_only_groups_rewrites_rules_with_trailing_options() {
        let mut doc: Value = serde_yaml::from_str(
            r#"
proxies:
  - { name: HK-01, type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: Main
    type: select
    proxies: [DirectOnly, NestedDirect, DIRECT, HK-01]
  - name: DirectOnly
    type: select
    proxies: [DIRECT]
  - name: NestedDirect
    type: select
    proxies: [DirectOnly]
rules:
  - IP-CIDR,127.0.0.0/8,DirectOnly,no-resolve
  - GEOIP,LAN,NestedDirect,no-resolve
  - MATCH,Main
"#,
        )
        .unwrap();
        assert!(drop_direct_only_groups(&mut doc, true));
        let rendered = serde_yaml::to_string(&doc).unwrap();
        assert!(!rendered.contains("DirectOnly"), "{rendered}");
        assert!(!rendered.contains("NestedDirect"), "{rendered}");
        assert!(rendered.contains("IP-CIDR,127.0.0.0/8,DIRECT,no-resolve"), "{rendered}");
        assert!(rendered.contains("GEOIP,LAN,DIRECT,no-resolve"), "{rendered}");
        let main_members: Vec<&str> = doc["proxy-groups"][0]["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(main_members, vec!["DIRECT", "HK-01"]);
    }

    #[test]
    fn default_profile_enables_direct_only_group_cleanup() {
        let profile = RulePostprocessProfile::default();
        assert!(
            profile.drop_direct_only_groups,
            "默认应开启「移除仅含 DIRECT 的策略组」"
        );
        // 与请求路径一致地把 profile 映射为运行配置，验证默认开启会真实清理输出。
        let cfg = RegionPolicyConfig {
            conflict: ConflictPolicy::NameFirst,
            priority: Vec::new(),
            geo_fallback: false,
            naming_format: profile.region_naming_format.clone(),
            fallback_name: profile.region_fallback_name.clone(),
            fallback_enabled: profile.region_fallback_enabled,
            prune_unused: profile.region_prune_unused,
            group_template: Some(profile.region_group_template.clone()),
            selectors: Some(profile.region_selectors.clone()),
            aliases: profile.region_aliases.clone(),
            extra_rules: profile.extra_rules.clone(),
            removed_groups: profile.removed_groups.clone(),
            drop_direct_only_groups: profile.drop_direct_only_groups,
        };
        let yaml = r#"
proxies:
  - { name: HK-01, type: ss, server: 1.1.1.1, port: 443 }
proxy-groups:
  - name: Main
    type: select
    proxies: [DirectOnly, DIRECT, HK-01]
  - name: DirectOnly
    type: select
    proxies: [DIRECT]
rules:
  - DOMAIN-SUFFIX,example.com,DirectOnly
  - MATCH,Main
"#;
        let (doc, _) = process(yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("默认配置应能处理 Clash 文档");
        let rendered = serde_yaml::to_string(&doc).unwrap();
        assert!(!rendered.contains("DirectOnly"), "{rendered}");
        assert!(
            rendered.contains("DOMAIN-SUFFIX,example.com,DIRECT"),
            "{rendered}"
        );
        assert_eq!(group_members(&doc, "Main").join("|"), "DIRECT|HK-01");
    }
}
