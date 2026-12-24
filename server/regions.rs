use std::sync::OnceLock;

use serde::Deserialize;

/// Unified region lexicon shared by the conversion region policy engine and
/// subscription aggregation. Data lives in a JSON asset so localization and
/// alias maintenance stay out of Rust source.
#[derive(Debug, Clone, Deserialize)]
pub struct RegionDef {
    pub iso2: String,
    /// Kept for future exports/diagnostics; matching uses ISO2 plus aliases.
    #[allow(dead_code)]
    pub iso3: String,
    pub flag: String,
    pub name_zh: String,
    #[allow(dead_code)]
    pub name_en: String,
    #[serde(default)]
    pub priority: u32,
    #[serde(default)]
    pub strong: Vec<String>,
    #[serde(default)]
    pub weak: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RegionData {
    #[serde(default)]
    regions: Vec<RegionDef>,
    #[serde(default)]
    non_region_group_hints: Vec<String>,
}

fn region_data() -> &'static RegionData {
    static DATA: OnceLock<RegionData> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("regions.json"))
            .unwrap_or_else(|_| RegionData::default())
    })
}

pub fn all_regions() -> &'static [RegionDef] {
    &region_data().regions
}

pub fn is_non_region_group_hint(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let trimmed = lower.trim();
    region_data().non_region_group_hints.iter().any(|hint| {
        if let Some(exact) = hint.strip_prefix('=') {
            trimmed == exact
        } else if hint.is_ascii() {
            lower.contains(hint.as_str())
        } else {
            name.contains(hint.as_str())
        }
    })
}

pub fn region_by_iso2(iso2: &str) -> Option<&'static RegionDef> {
    let needle = iso2.trim();
    if needle.is_empty() {
        return None;
    }
    all_regions()
        .iter()
        .find(|region| region.iso2.eq_ignore_ascii_case(needle))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchStrength {
    Strong,
    Weak,
}

#[derive(Debug, Clone)]
pub struct NameRegionMatch {
    pub region: &'static RegionDef,
    pub strength: MatchStrength,
    pub via_flag: bool,
}

fn is_regional_indicator(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

/// Find the first flag emoji (a pair of regional indicator symbols) in text.
pub fn leading_flag(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .windows(2)
        .find(|pair| is_regional_indicator(pair[0]) && is_regional_indicator(pair[1]))
        .map(|pair| pair.iter().collect())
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
        let lower = token.to_ascii_lowercase();
        ascii_token_matches(lower_ascii, &lower)
    } else {
        original.contains(token)
    }
}

fn flag_region(flag: &str) -> Option<&'static RegionDef> {
    all_regions().iter().find(|region| {
        region.flag == flag || region.strong.iter().any(|token| token == flag)
    })
}

fn token_region(
    original: &str,
    lower_ascii: &str,
    tokens: impl Fn(&'static RegionDef) -> &'static [String],
    strength: MatchStrength,
) -> Option<NameRegionMatch> {
    for region in all_regions() {
        for token in tokens(region) {
            if token_matches(original, lower_ascii, token) {
                return Some(NameRegionMatch {
                    region,
                    strength,
                    via_flag: false,
                });
            }
        }
    }
    None
}

/// Classify a node or group name into a region.
///
/// Precedence: leading/embedded flag emoji > explicit country names and common
/// aliases > weak signals such as ISO codes, cities and airport codes.
pub fn classify_name(text: &str) -> Option<NameRegionMatch> {
    if let Some(flag) = leading_flag(text)
        && let Some(region) = flag_region(&flag)
    {
        return Some(NameRegionMatch {
            region,
            strength: MatchStrength::Strong,
            via_flag: true,
        });
    }
    let lower = text.to_ascii_lowercase();
    if let Some(found) = token_region(text, &lower, |region| region.strong.as_slice(), MatchStrength::Strong) {
        return Some(found);
    }
    token_region(text, &lower, |region| region.weak.as_slice(), MatchStrength::Weak)
}

/// Validate and de-duplicate an administrator-supplied ISO2 priority list.
pub fn normalize_priority_codes<I, S>(codes: I) -> Result<Vec<String>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = Vec::new();
    for raw in codes {
        let code = raw.as_ref().trim().to_ascii_uppercase();
        if code.is_empty() {
            continue;
        }
        if region_by_iso2(&code).is_none() {
            return Err(format!("地区优先级包含未知地区代码：{code}"));
        }
        if !out.contains(&code) {
            out.push(code);
        }
    }
    Ok(out)
}

/// Format the conventional dynamic region group name.
pub fn group_name(region: &RegionDef) -> String {
    format!("{} {}节点", region.flag, region.name_zh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso_of(text: &str) -> Option<&'static str> {
        classify_name(text).map(|m| m.region.iso2.as_str())
    }

    #[test]
    fn lexicon_covers_iso_countries_with_valid_flags() {
        assert!(all_regions().len() >= 249, "count={}", all_regions().len());
        let mut seen = std::collections::HashSet::new();
        for region in all_regions() {
            assert_eq!(region.iso2.len(), 2, "bad iso2 for {}", region.iso2);
            assert!(seen.insert(region.iso2.as_str()), "duplicate {}", region.iso2);
            assert!(!region.name_zh.is_empty(), "missing zh name {}", region.iso2);
            assert!(!region.name_en.is_empty(), "missing en name {}", region.iso2);
            assert_eq!(region.flag.chars().count(), 2, "bad flag {}", region.iso2);
            assert!(region.flag.chars().all(is_regional_indicator), "bad flag {}", region.iso2);
            assert!(region.strong.iter().any(|t| t == &region.flag), "flag token {}", region.iso2);
        }
        for expected in ["HK", "TW", "JP", "SG", "US", "KR", "GB", "DE", "FR", "CA", "AU", "NL", "RU", "IN", "TR", "BR", "AE", "ID"] {
            assert!(region_by_iso2(expected).is_some(), "missing {expected}");
        }
    }

    #[test]
    fn classifies_flags_names_and_aliases() {
        assert_eq!(iso_of("🇩🇪 德国 01"), Some("DE"));
        assert_eq!(iso_of("TR Istanbul"), Some("TR"));
        assert_eq!(iso_of("node-in-01"), Some("IN"));
        assert_eq!(iso_of("🇭🇰 net-abc1-hk-01-xyz"), Some("HK"));
        assert_eq!(iso_of("🇺🇲 美国节点"), Some("US"));
        assert_eq!(iso_of("net-russia-01"), Some("RU"));
        assert_eq!(iso_of("net-australia-01"), Some("AU"));
        assert_eq!(iso_of("net-usa-01"), Some("US"));
        assert_eq!(iso_of("東京 01"), Some("JP"));
        assert_eq!(iso_of("新加坡 02"), Some("SG"));
        assert_eq!(iso_of("土耳其 伊斯坦布尔"), Some("TR"));
        assert_eq!(iso_of("印度 孟买"), Some("IN"));
    }

    #[test]
    fn prefers_leading_flag_over_later_token() {
        assert_eq!(iso_of("🇺🇸 US-HK-Relay"), Some("US"));
        assert_eq!(iso_of("🇨🇳 net-tw-01"), Some("CN"));
        let matched = classify_name("🇩🇪 德国 01").unwrap();
        assert!(matched.via_flag);
        assert_eq!(matched.strength, MatchStrength::Strong);
    }

    #[test]
    fn avoids_false_positive_words() {
        assert_eq!(iso_of("net-device-01"), None);
        assert_eq!(iso_of("net-prussia-01"), None);
        assert_eq!(iso_of("net-austrian-01"), None);
        assert_eq!(iso_of("net-unknown-01"), None);
    }

    #[test]
    fn exact_hints_exclude_ambiguous_service_codes() {
        assert!(is_non_region_group_hint("AI"));
        assert!(is_non_region_group_hint("ai"));
        assert!(is_non_region_group_hint("AI 服务"));
        assert!(!is_non_region_group_hint("Taipei"));
        assert!(!is_non_region_group_hint("🇦🇮 安圭拉节点"));
    }

    #[test]
    fn strong_match_beats_weak_codes() {
        let matched = classify_name("US 01").unwrap();
        assert_eq!(matched.region.iso2, "US");
        assert_eq!(matched.strength, MatchStrength::Weak);
        let matched = classify_name("美国 US").unwrap();
        assert_eq!(matched.strength, MatchStrength::Strong);
    }

    #[test]
    fn group_name_uses_flag_and_chinese_name() {
        let de = region_by_iso2("DE").unwrap();
        assert_eq!(group_name(de), "🇩🇪 德国节点");
    }
}
