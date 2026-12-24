use std::sync::OnceLock;

use serde::Deserialize;
use serde_yaml::{Mapping, Value};

/// Region matching data is kept in a separate JSON file so the project's
/// backend i18n scanner does not treat matching tokens as UI copy.
#[derive(Debug, Clone, Deserialize)]
struct RegionDef {
    id: String,
    flag: String,
    name_zh: String,
    tokens: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RegionGroupData {
    #[serde(default)]
    regions: Vec<RegionDef>,
    #[serde(default)]
    non_region_group_hints: Vec<String>,
    #[serde(default)]
    new_group_suffix: String,
}

fn region_data() -> &'static RegionGroupData {
    static DATA: OnceLock<RegionGroupData> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("region_groups.json"))
            .unwrap_or_else(|_| RegionGroupData::default())
    })
}

const DYNAMIC_GROUP_KEYS: &[&str] = &[
    "use",
    "filter",
    "exclude-filter",
    "include-all",
    "include-all-proxies",
    "include-all-providers",
];

fn map_get<'a>(map: &'a Mapping, key: &str) -> Option<&'a Value> {
    map.iter()
        .find_map(|(k, v)| (k.as_str() == Some(key)).then_some(v))
}

fn map_get_mut<'a>(map: &'a mut Mapping, key: &str) -> Option<&'a mut Value> {
    map.iter_mut()
        .find_map(|(k, v)| (k.as_str() == Some(key)).then_some(v))
}

fn map_remove(map: &mut Mapping, key: &str) {
    let found: Vec<Value> = map
        .iter()
        .filter(|(k, _)| k.as_str() == Some(key))
        .map(|(k, _)| k.clone())
        .collect();
    for key_value in found {
        map.remove(&key_value);
    }
}

fn map_set(map: &mut Mapping, key: &str, value: Value) {
    map_remove(map, key);
    map.insert(Value::String(key.to_string()), value);
}

fn ascii_token_matches(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let token_bytes = token.as_bytes();
    let mut start = 0usize;
    while let Some(found) = haystack[start..].find(token) {
        let index = start + found;
        let end = index + token_bytes.len();
        let before_ok = index == 0 || !bytes[index - 1].is_ascii_alphabetic();
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphabetic();
        if before_ok && after_ok {
            return true;
        }
        start = index + 1;
        if start >= haystack.len() {
            break;
        }
    }
    false
}

fn token_matches(original: &str, lower_ascii: &str, token: &str) -> bool {
    if token.is_ascii() {
        ascii_token_matches(lower_ascii, token)
    } else {
        original.contains(token)
    }
}

fn is_regional_indicator(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

fn leading_flag(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .windows(2)
        .find(|pair| is_regional_indicator(pair[0]) && is_regional_indicator(pair[1]))
        .map(|pair| pair.iter().collect())
}

fn match_region(text: &str) -> Option<&'static RegionDef> {
    // Prefer the leading flag (subconverter prepends the recognized region flag)
    // so names that mention another region later still land in the primary group.
    if let Some(flag) = leading_flag(text)
        && let Some(region) = region_data()
            .regions
            .iter()
            .find(|region| region.tokens.iter().any(|token| token.as_str() == flag.as_str()))
    {
        return Some(region);
    }
    let lower = text.to_ascii_lowercase();
    region_data()
        .regions
        .iter()
        .find(|region| {
            region
                .tokens
                .iter()
                .any(|token| token_matches(text, &lower, token.as_str()))
        })
}

fn is_non_region_group_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    region_data().non_region_group_hints.iter().any(|hint| {
        if hint.is_ascii() {
            lower.contains(hint.as_str())
        } else {
            name.contains(hint.as_str())
        }
    })
}

fn region_for_group_name(name: &str) -> Option<&'static RegionDef> {
    if is_non_region_group_name(name) {
        return None;
    }
    match_region(name)
}

fn is_dynamic_group(group: &Mapping) -> bool {
    DYNAMIC_GROUP_KEYS
        .iter()
        .any(|key| map_get(group, key).is_some())
}

fn is_repairable_group_type(group: &Mapping) -> bool {
    let kind = map_get(group, "type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        kind.as_str(),
        "select" | "url-test" | "fallback" | "load-balance"
    )
}

fn repair_group_members(
    group: &mut Mapping,
    region: &RegionDef,
    proxy_entries: &[(String, Option<&'static RegionDef>)],
) -> bool {
    if is_dynamic_group(group) || !is_repairable_group_type(group) {
        return false;
    }
    let matching: Vec<String> = proxy_entries
        .iter()
        .filter(|(_, node_region)| {
            node_region.is_some_and(|def| def.id.as_str() == region.id.as_str())
        })
        .map(|(name, _)| name.clone())
        .collect();
    if matching.is_empty() {
        return false;
    }
    let Some(members_val) = map_get_mut(group, "proxies") else {
        return false;
    };
    let Some(members) = members_val.as_sequence_mut() else {
        return false;
    };
    let existing: std::collections::HashSet<String> = members
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let missing: Vec<String> = matching
        .into_iter()
        .filter(|name| !existing.contains(name))
        .collect();
    if missing.is_empty() {
        return false;
    }
    let placeholder =
        members.is_empty() || (members.len() == 1 && members[0].as_str() == Some("DIRECT"));
    if placeholder {
        *members = missing.into_iter().map(Value::String).collect();
    } else {
        members.extend(missing.into_iter().map(Value::String));
    }
    true
}

fn unique_group_name(base: &str, used: &std::collections::HashSet<String>) -> String {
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

fn build_region_group(
    template: &Mapping,
    name: &str,
    members: Vec<String>,
) -> Mapping {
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
        Value::Sequence(members.into_iter().map(Value::String).collect()),
    );
    group
}

fn repair_document(doc: &mut Value, allow_create: bool) -> bool {
    let Some(root) = doc.as_mapping_mut() else {
        return false;
    };
    let (proxy_key, group_key) = if map_get(root, "proxy-groups").is_some() {
        ("proxies", "proxy-groups")
    } else if map_get(root, "Proxy Group").is_some() {
        ("Proxy", "Proxy Group")
    } else {
        return false;
    };

    let proxy_entries: Vec<(String, Option<&'static RegionDef>)> = {
        let Some(proxies) = map_get(root, proxy_key).and_then(Value::as_sequence) else {
            return false;
        };
        proxies
            .iter()
            .filter_map(|item| {
                let obj = item.as_mapping()?;
                let name = map_get(obj, "name").and_then(Value::as_str)?.to_string();
                let region = match_region(&name);
                Some((name, region))
            })
            .collect()
    };
    if proxy_entries.is_empty() {
        return false;
    }
    let proxy_names: std::collections::HashSet<String> =
        proxy_entries.iter().map(|(name, _)| name.clone()).collect();

    let Some(groups) = map_get_mut(root, group_key).and_then(Value::as_sequence_mut) else {
        return false;
    };

    let mut changed = false;
    let mut existing_region_ids: std::collections::HashSet<&'static str> =
        std::collections::HashSet::new();
    let mut existing_region_names: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut all_group_names: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut region_group_indices: Vec<usize> = Vec::new();
    let mut template_group: Option<Mapping> = None;

    for (index, group_value) in groups.iter_mut().enumerate() {
        let Some(group) = group_value.as_mapping_mut() else {
            continue;
        };
        let Some(name) = map_get(group, "name").and_then(Value::as_str).map(str::to_string)
        else {
            continue;
        };
        all_group_names.insert(name.clone());
        let Some(region) = region_for_group_name(&name) else {
            continue;
        };
        existing_region_ids.insert(region.id.as_str());
        existing_region_names.insert(name);
        region_group_indices.push(index);
        if template_group.is_none()
            && !is_dynamic_group(group)
            && is_repairable_group_type(group)
        {
            template_group = Some(group.clone());
        }
        if repair_group_members(group, region, &proxy_entries) {
            changed = true;
        }
    }

    if !allow_create
        || existing_region_ids.is_empty()
        || template_group.is_none()
        || region_group_indices.is_empty()
    {
        return changed;
    }

    // Only promote new region groups into selectors that already bundle
    // multiple region groups (such as "🚀 节点选择"). Selectors referencing a
    // single region (for example an OpenAI-only group) stay untouched.
    let selector_names: Vec<String> = groups
        .iter()
        .filter_map(|group_value| {
            let group = group_value.as_mapping()?;
            let name = map_get(group, "name").and_then(Value::as_str)?.to_string();
            if is_dynamic_group(group)
                || region_for_group_name(&name).is_some()
                || !map_get(group, "type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("select"))
            {
                return None;
            }
            let members = map_get(group, "proxies")?.as_sequence()?;
            let refs = members
                .iter()
                .filter_map(Value::as_str)
                .filter(|member| existing_region_names.contains(*member))
                .count();
            (refs >= 2).then_some(name)
        })
        .collect();
    if selector_names.is_empty() {
        return changed;
    }

    let template = template_group.expect("checked above");
    let mut used_names = proxy_names;
    used_names.extend(all_group_names.iter().cloned());
    let mut new_groups: Vec<(String, Mapping)> = Vec::new();
    for region in &region_data().regions {
        if existing_region_ids.contains(region.id.as_str()) {
            continue;
        }
        let members: Vec<String> = proxy_entries
            .iter()
            .filter(|(_, node_region)| {
                node_region.is_some_and(|def| def.id.as_str() == region.id.as_str())
            })
            .map(|(name, _)| name.clone())
            .collect();
        if members.is_empty() {
            continue;
        }
        let base_name = format!(
            "{} {}{}",
            region.flag,
            region.name_zh,
            region_data().new_group_suffix
        );
        let name = unique_group_name(&base_name, &used_names);
        used_names.insert(name.clone());
        let group = build_region_group(&template, &name, members);
        new_groups.push((name, group));
    }
    if new_groups.is_empty() {
        return changed;
    }

    let insert_at = region_group_indices
        .iter()
        .copied()
        .max()
        .map(|index| index + 1)
        .unwrap_or(groups.len())
        .min(groups.len());
    let new_names: Vec<String> = new_groups.iter().map(|(name, _)| name.clone()).collect();
    for (offset, (_, group)) in new_groups.into_iter().enumerate() {
        groups.insert(insert_at + offset, Value::Mapping(group));
    }
    for selector_name in selector_names {
        let Some(selector) = groups.iter_mut().find_map(|group_value| {
            let group = group_value.as_mapping_mut()?;
            (map_get(group, "name").and_then(Value::as_str) == Some(selector_name.as_str()))
                .then_some(group)
        }) else {
            continue;
        };
        let Some(members) = map_get_mut(selector, "proxies").and_then(Value::as_sequence_mut) else {
            continue;
        };
        let last_region_index = members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                member
                    .as_str()
                    .is_some_and(|name| existing_region_names.contains(name))
                    .then_some(index)
            })
            .max();
        let Some(last_region_index) = last_region_index else {
            continue;
        };
        let mut insert_pos = last_region_index + 1;
        for name in &new_names {
            if members
                .iter()
                .any(|member| member.as_str() == Some(name.as_str()))
            {
                continue;
            }
            members.insert(insert_pos, Value::String(name.clone()));
            insert_pos += 1;
        }
    }
    changed = true;
    changed
}

/// Repair Clash-family YAML region groups in place.
///
/// Returns \`None\` when the body is not Clash YAML, cannot be parsed, or needs
/// no changes. \`allow_create\` controls whether missing regional groups may be
/// synthesized; callers should only enable it for the configured default
/// remote config so arbitrary custom templates keep their group layout.
pub fn repair_clash_yaml(body: &[u8], allow_create: bool) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(body).ok()?;
    if !text.contains("proxies:") && !text.contains("Proxy:") {
        return None;
    }
    if !text.contains("proxy-groups:") && !text.contains("Proxy Group:") {
        return None;
    }
    let mut doc: Value = serde_yaml::from_str(text).ok()?;
    if !repair_document(&mut doc, allow_create) {
        return None;
    }
    serde_yaml::to_string(&doc).ok().map(String::into_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_yaml::Value;

    fn sample_doc() -> Value {
        serde_yaml::from_str(
            r#"
proxies:
  - name: "🇭🇰 net-abc1-hk-01-xyz"
    type: vless
    server: example.com
    port: 443
  - name: "🇯🇵 net-abc2-jp-01-xyz"
    type: vless
    server: example.com
    port: 443
  - name: "🇺🇸 net-abc3-us-01-xyz"
    type: vless
    server: example.com
    port: 443
  - name: "🇩🇪 net-abc4-de-01-xyz"
    type: vless
    server: example.com
    port: 443
  - name: "🇨🇳 net-abc5-tw-01-xyz"
    type: vless
    server: example.com
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["♻️ 自动选择", "🇭🇰 香港节点", "🇺🇲 美国节点", "☑️ 手动切换", "DIRECT"]
  - name: "♻️ 自动选择"
    type: url-test
    proxies: ["🇭🇰 net-abc1-hk-01-xyz", "🇯🇵 net-abc2-jp-01-xyz", "🇺🇸 net-abc3-us-01-xyz", "🇩🇪 net-abc4-de-01-xyz", "🇨🇳 net-abc5-tw-01-xyz"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🤖 OpenAi"
    type: select
    proxies: ["🚀 节点选择", "🇺🇲 美国节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: ["DIRECT"]
    url: http://www.gstatic.com/generate_204
    interval: 300
  - name: "🇺🇲 美国节点"
    type: url-test
    proxies: ["🇺🇸 net-abc3-us-01-xyz"]
    url: http://www.gstatic.com/generate_204
    interval: 300
"#,
        )
        .unwrap()
    }

    fn group_members(doc: &Value, group_name: &str) -> Vec<String> {
        doc.get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| {
                group.get("name").and_then(Value::as_str) == Some(group_name)
            })
            .and_then(|group| group.get("proxies"))
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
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

    #[test]
    fn repairs_existing_groups_and_keeps_other_nodes() {
        let mut doc = sample_doc();
        assert!(repair_document(&mut doc, false));
        assert_eq!(
            group_members(&doc, "🇭🇰 香港节点"),
            vec!["🇭🇰 net-abc1-hk-01-xyz"]
        );
        assert_eq!(
            group_members(&doc, "🇺🇲 美国节点"),
            vec!["🇺🇸 net-abc3-us-01-xyz"]
        );
        // Existing non-DIRECT membership is preserved and only missing nodes are appended.
        assert!(!group_names(&doc).contains(&"🇯🇵 日本节点".to_string()));
    }

    #[test]
    fn allow_create_adds_missing_region_groups_and_references() {
        let mut doc = sample_doc();
        assert!(repair_document(&mut doc, true));
        let names = group_names(&doc);
        assert!(names.contains(&"🇯🇵 日本节点".to_string()), "{names:?}");
        assert!(names.contains(&"🇹🇼 台湾节点".to_string()), "{names:?}");
        assert!(names.contains(&"🇩🇪 德国节点".to_string()), "{names:?}");
        assert_eq!(
            group_members(&doc, "🇯🇵 日本节点"),
            vec!["🇯🇵 net-abc2-jp-01-xyz"]
        );
        assert_eq!(
            group_members(&doc, "🇹🇼 台湾节点"),
            vec!["🇨🇳 net-abc5-tw-01-xyz"]
        );
        assert_eq!(
            group_members(&doc, "🇩🇪 德国节点"),
            vec!["🇩🇪 net-abc4-de-01-xyz"]
        );
        let selector = group_members(&doc, "🚀 节点选择");
        assert_eq!(
            selector,
            vec![
                "♻️ 自动选择",
                "🇭🇰 香港节点",
                "🇺🇲 美国节点",
                "🇹🇼 台湾节点",
                "🇯🇵 日本节点",
                "🇩🇪 德国节点",
                "☑️ 手动切换",
                "DIRECT"
            ]
        );
        // OpenAI selector only referenced the US region group and must stay untouched.
        assert_eq!(
            group_members(&doc, "🤖 OpenAi"),
            vec!["🚀 节点选择", "🇺🇲 美国节点", "DIRECT"]
        );
        // New groups inherit url-test settings from the sibling region group.
        let jp = doc
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| group.get("name").and_then(Value::as_str) == Some("🇯🇵 日本节点"))
            .unwrap();
        assert_eq!(jp.get("type").and_then(Value::as_str), Some("url-test"));
        assert_eq!(
            jp.get("url").and_then(Value::as_str),
            Some("http://www.gstatic.com/generate_204")
        );
    }

    #[test]
    fn skips_dynamic_filter_groups_and_relay_groups() {
        let mut doc: Value = serde_yaml::from_str(
            r#"
proxies:
  - name: "🇯🇵 net-jp-01"
    type: vless
proxy-groups:
  - name: "🇯🇵 日本节点"
    type: url-test
    use: [provider]
    proxies: [DIRECT]
  - name: "🇭🇰 香港节点"
    type: select
    filter: "hk"
    proxies: [DIRECT]
  - name: "🇺🇸 美国节点"
    type: relay
    proxies: ["🇯🇵 net-jp-01"]
"#,
        )
        .unwrap();
        assert!(!repair_document(&mut doc, false));
        assert_eq!(group_members(&doc, "🇯🇵 日本节点"), vec!["DIRECT"]);
        assert_eq!(group_members(&doc, "🇭🇰 香港节点"), vec!["DIRECT"]);
    }

    #[test]
    fn does_not_autocreate_when_no_region_group_template_exists() {
        let mut doc: Value = serde_yaml::from_str(
            r#"
proxies:
  - name: "🇯🇵 net-jp-01"
    type: vless
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇯🇵 net-jp-01", "DIRECT"]
"#,
        )
        .unwrap();
        assert!(!repair_document(&mut doc, true));
        assert_eq!(group_names(&doc), vec!["🚀 节点选择"]);
    }

    #[test]
    fn avoids_false_positive_words_in_node_names() {
        assert!(match_region("🇺🇸 net-us-01").is_some_and(|r| r.id.as_str() == "us"));
        assert!(match_region("🇯🇵 net-jp-01").is_some_and(|r| r.id.as_str() == "jp"));
        assert!(match_region("🇭🇰 net-hk-01").is_some_and(|r| r.id.as_str() == "hk"));
        assert!(match_region("🇩🇪 net-de-01").is_some_and(|r| r.id.as_str() == "de"));
        assert!(match_region("🇹🇼 net-tw-01").is_some_and(|r| r.id.as_str() == "tw"));
        assert!(match_region("net-device-01").is_none());
        assert!(match_region("net-prussia-01").is_none());
        assert!(match_region("net-austrian-01").is_none());
        assert!(match_region("net-russia-01").is_some_and(|r| r.id.as_str() == "ru"));
        assert!(match_region("net-australia-01").is_some_and(|r| r.id.as_str() == "au"));
        assert!(match_region("net-usa-01").is_some_and(|r| r.id.as_str() == "us"));
        assert!(match_region("🇺🇲 美国节点").is_some_and(|r| r.id.as_str() == "us"));
        assert!(match_region("node-in-01").is_some_and(|r| r.id.as_str() == "in"));
        assert!(match_region("🇺🇸 US-HK-Relay").is_some_and(|r| r.id.as_str() == "us"));
        assert!(match_region("🇨🇳 net-tw-01").is_some_and(|r| r.id.as_str() == "tw"));
        assert!(region_for_group_name("🇭🇰 香港节点").is_some_and(|r| r.id.as_str() == "hk"));
        assert!(region_for_group_name("🇺🇲 美国节点").is_some_and(|r| r.id.as_str() == "us"));
        assert!(region_for_group_name("🇯🇵 日本媒体").is_none());
        assert!(region_for_group_name("🚀 节点选择").is_none());
        assert!(region_for_group_name("🎥 奈飞视频").is_none());
    }

    #[test]
    fn malformed_or_unrelated_yaml_is_left_untouched() {
        assert!(repair_clash_yaml(b"not: [valid", true).is_none());
        assert!(repair_clash_yaml(b"proxies:\n  - name: x\n", true).is_none());
        assert!(repair_clash_yaml(b"a: 1\n", true).is_none());
    }

    #[test]
    fn roundtrip_returns_none_when_nothing_changes() {
        let doc = sample_doc();
        let text = serde_yaml::to_string(&doc).unwrap();
        // Existing members already include all lowercase nodes; no repair needed.
        let mut clone: Value = serde_yaml::from_str(&text).unwrap();
        let groups = clone
            .get_mut("proxy-groups")
            .and_then(Value::as_sequence_mut)
            .unwrap();
        for group in groups.iter_mut() {
            let Some(obj) = group.as_mapping_mut() else { continue };
            let name = map_get(obj, "name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if name == "🇭🇰 香港节点" {
                map_set(
                    obj,
                    "proxies",
                    Value::Sequence(vec![Value::String("🇭🇰 net-abc1-hk-01-xyz".into())]),
                );
            }
            if name == "🇺🇲 美国节点" {
                map_set(
                    obj,
                    "proxies",
                    Value::Sequence(vec![Value::String("🇺🇸 net-abc3-us-01-xyz".into())]),
                );
            }
        }
        let rendered = serde_yaml::to_string(&clone).unwrap();
        assert!(repair_clash_yaml(rendered.as_bytes(), false).is_none());
    }
}
