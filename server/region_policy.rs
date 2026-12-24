use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

use crate::region_groups::{
    is_dynamic_group, is_repairable_group_type, map_get, map_get_mut, map_remove, map_set,
    region_for_group_name,
};
use crate::regions::{self, RegionDef};

#[derive(Debug, Default, Deserialize)]
struct SelectorModesData {
    #[serde(default)]
    all: Vec<String>,
    #[serde(default)]
    append: Vec<String>,
    #[serde(default)]
    keep: Vec<String>,
    #[serde(default)]
    none: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RegionPolicyData {
    #[serde(default)]
    fallback_group_name: String,
    #[serde(default)]
    selector_modes: SelectorModesData,
}

fn policy_data() -> &'static RegionPolicyData {
    static DATA: std::sync::OnceLock<RegionPolicyData> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("region_policy.json")).unwrap_or_default()
    })
}

pub fn default_fallback_group_name() -> &'static str {
    policy_data().fallback_group_name.as_str()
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
}

impl Default for RegionPolicyConfig {
    fn default() -> Self {
        Self {
            conflict: ConflictPolicy::NameFirst,
            priority: Vec::new(),
            geo_fallback: true,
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

fn explicit_selector_mode(name: &str) -> Option<SelectorMode> {
    let key = canonical_selector_key(name);
    let modes = &policy_data().selector_modes;
    if table_has(&modes.all, &key) {
        Some(SelectorMode::All)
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

fn selector_mode(name: &str, group: &Mapping, original_region_names: &HashSet<String>) -> SelectorMode {
    if let Some(mode) = explicit_selector_mode(name) {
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

fn priority_rank(priority: &[String]) -> HashMap<String, usize> {
    let mut rank = HashMap::new();
    let mut next = 0usize;
    for raw in priority {
        let code = raw.trim().to_ascii_uppercase();
        if regions::region_by_iso2(&code).is_some() && !rank.contains_key(&code) {
            rank.insert(code, next);
            next += 1;
        }
    }
    let mut lexicon: Vec<&RegionDef> = regions::all_regions().iter().collect();
    lexicon.sort_by(|left, right| {
        left.priority
            .cmp(&right.priority)
            .then_with(|| left.iso2.cmp(&right.iso2))
    });
    for region in lexicon {
        rank.entry(region.iso2.clone()).or_insert_with(|| {
            let value = next;
            next += 1;
            value
        });
    }
    rank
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

fn decide_node(
    proxy: &ProxyEntry,
    geo_by_server: &HashMap<String, GeoDecision>,
    cfg: &RegionPolicyConfig,
) -> NodeDecision {
    let name_match = regions::classify_name(&proxy.name);
    let name_region = name_match.as_ref().map(|matched| matched.region);
    let name_source = match &name_match {
        Some(matched) if matched.via_flag => RegionSource::NameFlag,
        Some(matched) if matched.strength == regions::MatchStrength::Strong => RegionSource::NameStrong,
        Some(_) => RegionSource::NameWeak,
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
                || name_match.as_ref().is_some_and(|m| m.strength != regions::MatchStrength::Strong)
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

fn insert_members_after_region_refs(
    members: &mut Vec<Value>,
    additions: &[String],
    region_like_names: &HashSet<String>,
) -> bool {
    let mut missing: Vec<String> = Vec::new();
    for name in additions {
        if name.trim().is_empty() {
            continue;
        }
        let exists = members.iter().any(|member| member.as_str() == Some(name.as_str()));
        if !exists && !missing.contains(name) {
            missing.push(name.clone());
        }
    }
    if missing.is_empty() {
        return false;
    }
    let last_region = members.iter().enumerate().rev().find_map(|(index, member)| {
        member
            .as_str()
            .is_some_and(|name| region_like_names.contains(name))
            .then_some(index)
    });
    let insert_pos = match last_region {
        Some(index) => index + 1,
        None => members
            .iter()
            .rposition(|member| {
                member
                    .as_str()
                    .is_some_and(|name| matches!(name, "DIRECT" | "REJECT" | "PASS"))
            })
            .unwrap_or(members.len()),
    };
    let values: Vec<Value> = missing.into_iter().map(Value::String).collect();
    members.splice(insert_pos..insert_pos, values);
    true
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

    let (group_metas, template_group, mut all_group_names) = {
        let Some(groups) = map_get(root, group_key).and_then(Value::as_sequence) else {
            return Ok(false);
        };
        let mut metas = Vec::with_capacity(groups.len());
        let mut template: Option<Mapping> = None;
        let mut names = HashSet::new();
        for group_value in groups {
            let Some(group) = group_value.as_mapping() else {
                continue;
            };
            let Some(name) = map_get(group, "name").and_then(Value::as_str) else {
                continue;
            };
            let name = name.trim().to_string();
            names.insert(name.clone());
            let dynamic = is_dynamic_group(group);
            let repairable = is_repairable_group_type(group);
            let region_iso = region_for_group_name(&name).map(|region| region.iso2.as_str());
            if template.is_none() && region_iso.is_some() && !dynamic && repairable {
                template = Some(group.clone());
            }
            metas.push(GroupMeta {
                name,
                region_iso,
                dynamic,
                repairable,
            });
        }
        (metas, template, names)
    };
    let Some(template_group) = template_group else {
        return Ok(false);
    };

    let mut existing_region_names: HashSet<String> = HashSet::new();
    let mut existing_region_groups: HashMap<&'static str, Vec<usize>> = HashMap::new();
    let mut existing_region_indices: Vec<usize> = Vec::new();
    let mut existing_fallback: Option<(usize, String, bool, bool)> = None;
    for (index, meta) in group_metas.iter().enumerate() {
        if let Some(iso2) = meta.region_iso {
            existing_region_names.insert(meta.name.clone());
            existing_region_groups.entry(iso2).or_default().push(index);
            existing_region_indices.push(index);
        }
        if meta.name == default_fallback_group_name() && existing_fallback.is_none() {
            existing_fallback = Some((index, meta.name.clone(), meta.dynamic, meta.repairable));
        }
    }

    let mut used_names: HashSet<String> = proxy_names.iter().cloned().collect();
    used_names.extend(all_group_names.iter().cloned());
    let rank = priority_rank(&cfg.priority);

    let mut new_regions: Vec<(&'static RegionDef, Vec<String>)> = nodes_by_iso
        .iter()
        .filter(|(iso2, names)| !names.is_empty() && !existing_region_groups.contains_key(*iso2))
        .map(|(iso2, names)| (region_defs[iso2], names.clone()))
        .collect();
    new_regions.sort_by_key(|(region, _)| (rank.get(&region.iso2).copied().unwrap_or(usize::MAX), region.iso2.clone()));

    let mut new_groups: Vec<(String, Mapping)> = Vec::new();
    let mut new_region_names: Vec<String> = Vec::new();
    for (region, members) in new_regions {
        let base = regions::group_name(region);
        let name = unique_group_name(&base, &used_names);
        used_names.insert(name.clone());
        all_group_names.insert(name.clone());
        let group = build_group_from_template(&template_group, &name, &members);
        new_region_names.push(name.clone());
        new_groups.push((name, group));
    }

    let mut fallback_group_name: Option<String> = None;
    let mut existing_fallback_update: Option<(usize, bool, bool)> = None;
    if !fallback_nodes.is_empty() {
        if let Some((index, name, dynamic, repairable)) = existing_fallback {
            if !dynamic && repairable {
                fallback_group_name = Some(name.clone());
                existing_fallback_update = Some((index, dynamic, repairable));
            } else {
                let unique = unique_group_name(default_fallback_group_name(), &used_names);
                used_names.insert(unique.clone());
                all_group_names.insert(unique.clone());
                let group = build_group_from_template(&template_group, &unique, &fallback_nodes);
                fallback_group_name = Some(unique.clone());
                new_groups.push((unique, group));
            }
        } else {
            let name = unique_group_name(default_fallback_group_name(), &used_names);
            used_names.insert(name.clone());
            all_group_names.insert(name.clone());
            let group = build_group_from_template(&template_group, &name, &fallback_nodes);
            fallback_group_name = Some(name.clone());
            new_groups.push((name, group));
        }
    }

    let mut changed = false;
    let insert_at;
    {
        let Some(groups) = map_get_mut(root, group_key).and_then(Value::as_sequence_mut) else {
            return Ok(false);
        };
        for (iso2, indices) in &existing_region_groups {
            let Some(nodes) = nodes_by_iso.get(iso2) else {
                continue;
            };
            if nodes.is_empty() {
                continue;
            }
            for &index in indices {
                let Some(meta) = group_metas.get(index) else {
                    continue;
                };
                if meta.dynamic || !meta.repairable {
                    continue;
                }
                let Some(group) = groups.get_mut(index).and_then(Value::as_mapping_mut) else {
                    continue;
                };
                if set_group_members(group, nodes) {
                    report.groups_updated += 1;
                    changed = true;
                }
            }
        }
        if let Some((index, _, _)) = existing_fallback_update
            && let Some(group) = groups.get_mut(index).and_then(Value::as_mapping_mut)
            && set_group_members(group, &fallback_nodes)
        {
            report.groups_updated += 1;
            changed = true;
        }
        insert_at = existing_region_indices
            .iter()
            .copied()
            .max()
            .map(|index| index + 1)
            .unwrap_or(groups.len())
            .min(groups.len());
        for (offset, (name, group)) in new_groups.into_iter().enumerate() {
            groups.insert(insert_at + offset, Value::Mapping(group));
            report.groups_created.push(name);
            changed = true;
        }
    }

    let mut region_universe: Vec<String> = Vec::new();
    let mut fallback_non_empty = false;
    {
        let Some(groups) = map_get(root, group_key).and_then(Value::as_sequence) else {
            return Ok(changed);
        };
        for group_value in groups {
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
            if ((all_group_names.contains(name) && existing_region_names.contains(name))
                || new_region_names.iter().any(|item| item == name))
                && !group_members(group).is_empty()
            {
                region_universe.push(name.to_string());
            }
        }
    }
    let mut region_like_names: HashSet<String> = existing_region_names.clone();
    for name in &new_region_names {
        region_like_names.insert(name.clone());
    }
    if let Some(name) = &fallback_group_name {
        region_like_names.insert(name.clone());
    }

    let mut additions_all = region_universe.clone();
    if fallback_non_empty && let Some(name) = &fallback_group_name {
        additions_all.push(name.clone());
    }

    {
        let Some(groups) = map_get_mut(root, group_key).and_then(Value::as_sequence_mut) else {
            return Ok(changed);
        };
        for group_value in groups.iter_mut() {
            let Some(group) = group_value.as_mapping_mut() else {
                continue;
            };
            let Some(name) = map_get(group, "name").and_then(Value::as_str).map(str::to_string) else {
                continue;
            };
            if existing_region_names.contains(&name)
                || new_region_names.iter().any(|item| item == &name)
                || fallback_group_name.as_deref() == Some(name.as_str())
            {
                continue;
            }
            if is_dynamic_group(group) || !is_repairable_group_type(group) {
                continue;
            }
            let mode = selector_mode(&name, group, &existing_region_names);
            let additions: &[String] = match mode {
                SelectorMode::All => &additions_all,
                SelectorMode::Append => &region_universe,
                SelectorMode::Keep | SelectorMode::None => continue,
            };
            let Some(members) = map_get_mut(group, "proxies").and_then(Value::as_sequence_mut) else {
                continue;
            };
            if insert_members_after_region_refs(members, additions, &region_like_names) {
                changed = true;
            }
        }
    }
    Ok(changed)
}

/// Collect unique node server hosts that may benefit from a geo lookup.
/// Nodes without a strong name signal come first; strong-name nodes follow so
/// conflict diagnostics stay possible within the per-request lookup budget.
pub fn collect_geo_candidates(body: &[u8], _cfg: &RegionPolicyConfig) -> Vec<String> {
    if body.len() > MAX_BODY_BYTES {
        return Vec::new();
    }
    let Ok(text) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    let Ok(doc) = serde_yaml::from_str::<Value>(text) else {
        return Vec::new();
    };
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

/// Parse a Clash-family YAML body and rewrite region groups/selector members.
/// Returns `body: None` when the body is unchanged or unparseable.
pub fn process_clash_yaml(
    body: &[u8],
    geo_by_server: &HashMap<String, GeoDecision>,
    cfg: &RegionPolicyConfig,
) -> RegionPolicyOutcome {
    let started = Instant::now();
    let mut report = RegionPolicyReport::default();
    let finish = |body: Option<Vec<u8>>, mut report: RegionPolicyReport| {
        report.duration_ms = started.elapsed().as_millis() as u64;
        RegionPolicyOutcome { body, report }
    };
    if body.len() > MAX_BODY_BYTES {
        report.fallback_reason = Some("body_too_large".into());
        return finish(None, report);
    }
    let Ok(text) = std::str::from_utf8(body) else {
        report.fallback_reason = Some("not_utf8".into());
        return finish(None, report);
    };
    if !(text.contains("proxies:") || text.contains("Proxy:"))
        || !(text.contains("proxy-groups:") || text.contains("Proxy Group:"))
    {
        report.fallback_reason = Some("not_clash_yaml".into());
        return finish(None, report);
    }
    let mut doc: Value = match serde_yaml::from_str(text) {
        Ok(doc) => doc,
        Err(_) => {
            report.fallback_reason = Some("parse_failed".into());
            return finish(None, report);
        }
    };
    match rewrite_document(&mut doc, geo_by_server, cfg, &mut report) {
        Ok(true) => match serde_yaml::to_string(&doc) {
            Ok(rendered) => finish(Some(rendered.into_bytes()), report),
            Err(_) => {
                report.fallback_reason = Some("serialize_failed".into());
                finish(None, report)
            }
        },
        Ok(false) => finish(None, report),
        Err(reason) => {
            report.fallback_reason = Some(reason);
            finish(None, report)
        }
    }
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
        assert!(report.groups_created.contains(&"🇩🇪 德国节点".to_string()));
        assert!(report.groups_created.contains(&"🇹🇷 土耳其节点".to_string()));
        assert!(report.groups_created.contains(&"🇮🇳 印度节点".to_string()));
        assert!(report.groups_created.contains(&default_fallback_group_name().to_string()));

        let names = group_names(&doc);
        // New region groups follow existing region group definitions in priority order.
        let hk_idx = names.iter().position(|name| name == "🇭🇰 香港节点").unwrap();
        let us_idx = names.iter().position(|name| name == "🇺🇲 美国节点").unwrap();
        let de_idx = names.iter().position(|name| name == "🇩🇪 德国节点").unwrap();
        assert_eq!(de_idx, us_idx.max(hk_idx) + 1);
        assert!(de_idx < names.iter().position(|name| name == "🇮🇳 印度节点").unwrap());
        assert!(names.iter().position(|name| name == "🇮🇳 印度节点").unwrap()
            < names.iter().position(|name| name == "🇹🇷 土耳其节点").unwrap());
        assert_eq!(names.last().map(String::as_str), Some(default_fallback_group_name()));

        assert_eq!(group_members(&doc, "🇭🇰 香港节点"), vec!["🇭🇰 HK 01"]);
        assert!(group_members(&doc, "🇺🇲 美国节点").is_empty());
        assert_eq!(group_members(&doc, "🇩🇪 德国节点"), vec!["🇩🇪 德国 01"]);
        assert_eq!(group_members(&doc, "🇹🇷 土耳其节点"), vec!["TR Istanbul"]);
        assert_eq!(group_members(&doc, "🇮🇳 印度节点"), vec!["node-in-01"]);
        assert_eq!(group_members(&doc, default_fallback_group_name()), vec!["专线 01"]);

        let main = group_members(&doc, "🚀 节点选择");
        assert_eq!(main[0], "♻️ 自动选择");
        for expected in ["🇩🇪 德国节点", "🇹🇷 土耳其节点", "🇮🇳 印度节点", default_fallback_group_name()] {
            assert!(main.contains(&expected.to_string()), "{main:?}");
        }
        assert_eq!(main.last().map(String::as_str), Some("DIRECT"));

        let auto = group_members(&doc, "♻️ 自动选择");
        for expected in ["🇩🇪 德国节点", "🇹🇷 土耳其节点", "🇮🇳 印度节点", default_fallback_group_name()] {
            assert!(auto.contains(&expected.to_string()), "{auto:?}");
        }
        let openai = group_members(&doc, "🤖 OpenAi");
        assert!(openai.contains(&"🇩🇪 德国节点".to_string()));

        // Keep mode stays untouched.
        assert_eq!(
            group_members(&doc, "📺 巴哈姆特"),
            vec!["🇺🇲 美国节点", "🚀 节点选择", "DIRECT"]
        );
        // Append mode preserves original region refs and appends new dynamic groups.
        let domestic = group_members(&doc, "🌏 国内媒体");
        assert_eq!(&domestic[..3], &["DIRECT", "🇭🇰 香港节点", "🇺🇲 美国节点"]);
        assert!(domestic.contains(&"🇩🇪 德国节点".to_string()));
        // None mode untouched.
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
    }

    #[test]
    fn skips_dynamic_filter_groups_and_groups_without_template() {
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
        let outcome = process_clash_yaml(yaml.as_bytes(), &HashMap::new(), &cfg);
        assert!(outcome.body.is_none());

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
        let outcome = process_clash_yaml(no_template.as_bytes(), &HashMap::new(), &cfg);
        assert!(outcome.body.is_none());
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
        // Strong flag/name beats server geo under name_first; conflict recorded.
        assert_eq!(group_members(&doc, "🇭🇰 香港节点"), vec!["🇭🇰 HK 01"]);
        assert_eq!(report.conflicts, 2);
        assert_eq!(report.source_counts.server_geo, 2); // node-in-01 conflict -> geo, unnamed -> geo
        assert_eq!(report.unmatched, 0);
        assert_eq!(group_members(&doc, "🇬🇧 英国节点"), vec!["专线 01"]);
        // Weak name (in) disagreed with geo TR and yields to high-confidence geo under name_first.
        assert_eq!(group_members(&doc, "🇹🇷 土耳其节点"), vec!["TR Istanbul", "node-in-01"]);

        let cfg_geo = RegionPolicyConfig {
            conflict: ConflictPolicy::GeoFirst,
            ..RegionPolicyConfig::default()
        };
        let (doc, _) = process(sample_yaml(), &geo, &cfg_geo);
        let doc = doc.expect("rewritten");
        assert_eq!(group_members(&doc, "🇮🇳 印度节点"), vec!["🇭🇰 HK 01"]);

        let cfg_off = RegionPolicyConfig {
            geo_fallback: false,
            ..RegionPolicyConfig::default()
        };
        let (doc, report) = process(sample_yaml(), &geo, &cfg_off);
        let doc = doc.expect("rewritten");
        assert_eq!(report.source_counts.server_geo, 0);
        assert_eq!(report.unmatched, 1);
        assert_eq!(group_members(&doc, default_fallback_group_name()), vec!["专线 01"]);
    }

    #[test]
    fn unknown_selectors_with_multiple_region_refs_append_new_groups() {
        let cfg = RegionPolicyConfig::default();
        let yaml = sample_yaml().replace(
            r#"  - name: "🛑 广告拦截"
    type: select
    proxies: ["REJECT", "DIRECT"]"#,
            r#"  - name: "自定义组"
    type: select
    proxies: ["🇭🇰 香港节点", "🇺🇲 美国节点", "DIRECT"]"#,
        );
        let (doc, _) = process(&yaml, &HashMap::new(), &cfg);
        let doc = doc.expect("rewritten");
        let custom = group_members(&doc, "自定义组");
        assert!(custom.contains(&"🇩🇪 德国节点".to_string()));
        assert_eq!(custom.last().map(String::as_str), Some("DIRECT"));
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
}
