use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use ipnet::IpNet;
use rand::Rng;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::AppState;
use crate::db::{GuardDatabase, now_ms};

const TOKEN_LEN: usize = 24;
const TOKEN_ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
const MAX_NAME_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_RULES: usize = 5000;
const MAX_RULE_LINE_CHARS: usize = 1024;
const MAX_PROXY_GROUPS: usize = 64;
const MAX_GROUP_ENTRIES: usize = 64;
const MAX_RULE_PROVIDERS: usize = 64;
const MAX_PROVIDER_URL_CHARS: usize = 1024;
const MAX_CONTENT_BYTES: usize = 2 * 1024 * 1024;
const RULE_PROFILE_COLUMNS: &str = "id, name, description, token, enabled, listed_public, sort_order, content_json, published_json, revision, published_at, last_access_at, access_count, created_at, updated_at";
const BUILTIN_TARGETS: [&str; 5] = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"];
const KNOWN_RULE_TYPES: [&str; 26] = [
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-REGEX",
    "DOMAIN-WILDCARD",
    "IP-CIDR",
    "IP-CIDR6",
    "IP-ASN",
    "SRC-IP-CIDR",
    "GEOIP",
    "SRC-GEOIP",
    "GEOSITE",
    "DST-PORT",
    "SRC-PORT",
    "PROCESS-NAME",
    "PROCESS-PATH",
    "RULE-SET",
    "MATCH",
    "FINAL",
    "AND",
    "OR",
    "NOT",
    "NETWORK",
    "UID",
    "SUB-RULE",
    "INNER",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleProxyGroup {
    pub name: String,
    pub kind: String,
    pub entries: Vec<String>,
    pub url: String,
    pub interval: i64,
    pub timeout: i64,
    pub tolerance: i64,
}

impl Default for RuleProxyGroup {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: "select".into(),
            entries: Vec::new(),
            url: String::new(),
            interval: 300,
            timeout: 0,
            tolerance: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleProvider {
    pub name: String,
    pub behavior: String,
    pub format: String,
    pub url: String,
    pub interval: i64,
}

impl Default for RuleProvider {
    fn default() -> Self {
        Self {
            name: String::new(),
            behavior: "classical".into(),
            format: "yaml".into(),
            url: String::new(),
            interval: 86_400,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleProfileContent {
    pub proxy_groups: Vec<RuleProxyGroup>,
    pub rule_providers: Vec<RuleProvider>,
    pub rules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct RulePublishSnapshot {
    name: String,
    description: String,
    content: RuleProfileContent,
    revision: i64,
    published_at: i64,
}

#[derive(Debug, Clone)]
struct RuleProfileRow {
    id: i64,
    name: String,
    description: String,
    token: String,
    enabled: bool,
    listed_public: bool,
    content: RuleProfileContent,
    published: Option<RulePublishSnapshot>,
    revision: i64,
    published_at: Option<i64>,
    last_access_at: Option<i64>,
    access_count: i64,
    created_at: i64,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleIssue {
    pub severity: String,
    pub field: String,
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RuleValidation {
    pub valid: bool,
    pub errors: Vec<RuleIssue>,
    pub warnings: Vec<RuleIssue>,
    pub rule_count: usize,
    pub proxy_group_count: usize,
    pub rule_provider_count: usize,
    pub match_policy: Option<String>,
}

#[derive(Debug, Clone)]
struct ParsedRule {
    line_number: usize,
    rule_type: String,
    payload: String,
    target: String,
    options: Vec<String>,
    logical: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleTestMatch {
    line_number: usize,
    line: String,
    rule_type: String,
    payload: String,
    target: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleTestResult {
    value: String,
    matched: Option<RuleTestMatch>,
    checked: usize,
    skipped: usize,
}

pub struct PublicRuleFile {
    pub body: String,
    pub content_type: &'static str,
}

pub struct PublishedRuleLink {
    pub name: String,
    pub path: String,
}

struct RuleFileRoute {
    token: String,
    format: &'static str,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleProfileInput {
    pub name: Option<String>,
    pub description: Option<String>,
    pub enabled: Option<bool>,
    pub listed_on_public_page: Option<bool>,
    pub content: Option<RuleProfileContent>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleValidateInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub content: RuleProfileContent,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePreviewInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub revision: Option<i64>,
    #[serde(default)]
    pub content: RuleProfileContent,
    pub format: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleTestInput {
    #[serde(default)]
    pub content: RuleProfileContent,
    pub value: String,
}

pub fn default_rule_content() -> RuleProfileContent {
    serde_json::from_str(include_str!("default_rule_content.json")).unwrap_or_default()
}

fn sanitize_inline(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn one_line(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ").trim().to_string()
}

fn generate_token() -> String {
    let mut rng = rand::rng();
    loop {
        let mut bytes = [0u8; 32];
        rng.fill_bytes(&mut bytes);
        let mut token = String::with_capacity(TOKEN_LEN);
        for byte in bytes {
            if byte >= 248 {
                continue;
            }
            token.push(TOKEN_ALPHABET[(byte % TOKEN_ALPHABET.len() as u8) as usize] as char);
            if token.len() == TOKEN_LEN {
                return token;
            }
        }
    }
}

fn valid_token(raw: &str) -> bool {
    let value = raw.trim();
    (16..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn create_unique_token(conn: &Connection) -> rusqlite::Result<String> {
    for _ in 0..8 {
        let token = generate_token();
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM rule_profiles WHERE token = ?1",
                [token.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(token);
        }
    }
    let base = generate_token();
    Ok(format!(
        "{}{:04}",
        &base[..TOKEN_LEN - 4],
        now_ms() % 10_000
    ))
}

fn normalize_profile_name(raw: &str) -> Result<String, String> {
    let name = sanitize_inline(raw);
    if name.is_empty() {
        return Err("请填写规则方案名称".into());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(format!("规则方案名称不能超过 {MAX_NAME_CHARS} 个字符"));
    }
    Ok(name)
}

fn normalize_description(raw: &str) -> Result<String, String> {
    let description = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .to_string();
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "规则说明不能超过 {MAX_DESCRIPTION_CHARS} 个字符"
        ));
    }
    Ok(description)
}

fn split_rule_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    for ch in line.chars() {
        match ch {
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth -= 1;
                current.push(ch);
            }
            ',' if depth <= 0 => {
                fields.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    fields.push(current.trim().to_string());
    fields
}

fn target_builtin(raw: &str) -> Option<&'static str> {
    let upper = raw.trim().to_ascii_uppercase();
    BUILTIN_TARGETS
        .iter()
        .copied()
        .find(|builtin| *builtin == upper)
}

fn canonicalize_target(raw: &str) -> String {
    let trimmed = raw.trim();
    target_builtin(trimmed).unwrap_or(trimmed).to_string()
}

fn normalize_rule_line(line: &str) -> String {
    let mut fields = split_rule_fields(line);
    if fields.is_empty() {
        return String::new();
    }
    fields[0] = fields[0].trim().to_ascii_uppercase();
    let target_index = if matches!(fields[0].as_str(), "MATCH" | "FINAL") {
        1
    } else {
        2
    };
    if let Some(target) = fields.get_mut(target_index) {
        *target = canonicalize_target(target);
    }
    fields.join(",")
}

fn normalize_content(mut content: RuleProfileContent) -> Result<RuleProfileContent, String> {
    if content.proxy_groups.len() > MAX_PROXY_GROUPS {
        return Err(format!("策略组最多 {MAX_PROXY_GROUPS} 个"));
    }
    if content.rule_providers.len() > MAX_RULE_PROVIDERS {
        return Err(format!("规则集引用最多 {MAX_RULE_PROVIDERS} 个"));
    }
    let mut groups = Vec::with_capacity(content.proxy_groups.len());
    for mut group in content.proxy_groups {
        group.name = sanitize_inline(&group.name);
        if group.name.chars().count() > MAX_NAME_CHARS {
            return Err(format!(
                "策略组名称不能超过 {MAX_NAME_CHARS} 个字符"
            ));
        }
        group.kind = group.kind.trim().to_ascii_lowercase();
        if group.kind.is_empty() {
            group.kind = "select".into();
        }
        if group.entries.len() > MAX_GROUP_ENTRIES {
            return Err(format!("策略组成员最多 {MAX_GROUP_ENTRIES} 个"));
        }
        let mut entries: Vec<String> = Vec::new();
        for entry in group.entries {
            let entry = sanitize_inline(&entry);
            if entry.is_empty() {
                continue;
            }
            if entry.chars().count() > 200 {
                return Err("策略组成员内容过长".into());
            }
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        group.entries = entries;
        group.url = sanitize_inline(&group.url);
        if group.url.chars().count() > MAX_PROVIDER_URL_CHARS {
            return Err("策略组测试地址过长".into());
        }
        group.interval = if group.interval <= 0 {
            300
        } else {
            group.interval.clamp(1, 86_400)
        };
        group.timeout = group.timeout.clamp(0, 3_600);
        group.tolerance = group.tolerance.clamp(0, 100_000);
        groups.push(group);
    }
    content.proxy_groups = groups;

    let mut providers = Vec::with_capacity(content.rule_providers.len());
    for mut provider in content.rule_providers {
        provider.name = sanitize_inline(&provider.name);
        if provider.name.chars().count() > MAX_NAME_CHARS {
            return Err(format!("规则集名称不能超过 {MAX_NAME_CHARS} 个字符"));
        }
        provider.behavior = provider.behavior.trim().to_ascii_lowercase();
        if provider.behavior.is_empty() {
            provider.behavior = "classical".into();
        }
        provider.format = provider.format.trim().to_ascii_lowercase();
        if provider.format.is_empty() {
            provider.format = "yaml".into();
        }
        provider.url = sanitize_inline(&provider.url);
        if provider.url.chars().count() > MAX_PROVIDER_URL_CHARS {
            return Err("规则集地址过长".into());
        }
        provider.interval = if provider.interval <= 0 {
            86_400
        } else {
            provider.interval.clamp(60, 604_800)
        };
        providers.push(provider);
    }
    content.rule_providers = providers;

    let mut rules = Vec::new();
    for raw in content.rules {
        for raw_line in raw.lines() {
            let line = raw_line.trim();
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with(';')
                || line.starts_with("//")
            {
                continue;
            }
            if line.chars().count() > MAX_RULE_LINE_CHARS {
                return Err(format!(
                    "单条规则不能超过 {MAX_RULE_LINE_CHARS} 个字符"
                ));
            }
            let normalized = normalize_rule_line(line);
            if normalized.is_empty() {
                continue;
            }
            if rules.len() >= MAX_RULES {
                return Err(format!("规则最多 {MAX_RULES} 条"));
            }
            rules.push(normalized);
        }
    }
    content.rules = rules;
    let encoded = serde_json::to_string(&content).map_err(|err| err.to_string())?;
    if encoded.len() > MAX_CONTENT_BYTES {
        return Err("规则方案内容过大".into());
    }
    Ok(content)
}

fn logical_payload_valid(payload: &str) -> bool {
    let trimmed = payload.trim();
    if !trimmed.starts_with('(') || !trimmed.ends_with(')') {
        return false;
    }
    let mut depth = 0i32;
    for ch in trimmed.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn port_token_valid(raw: &str) -> bool {
    let parse_port = |token: &str| token.parse::<u16>().ok().filter(|port| *port > 0);
    if let Some((start, end)) = raw.split_once('-') {
        match (parse_port(start.trim()), parse_port(end.trim())) {
            (Some(start), Some(end)) => start <= end,
            _ => false,
        }
    } else {
        parse_port(raw.trim()).is_some()
    }
}

fn valid_http_url(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
    })
}

fn parse_rule_line(line: &str, line_number: usize) -> Result<ParsedRule, String> {
    let fields = split_rule_fields(line);
    if fields.len() < 2 {
        return Err(format!(
            "第 {line_number} 行：规则格式无效，至少需要「类型,内容」"
        ));
    }
    let rule_type = fields[0].trim().to_ascii_uppercase();
    if rule_type.is_empty() {
        return Err(format!("第 {line_number} 行：规则类型不能为空"));
    }
    if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
        if fields.len() > 2 {
            return Err(format!(
                "第 {line_number} 行：兜底规则只能包含类型与策略"
            ));
        }
        let target = canonicalize_target(&fields[1]);
        if target.is_empty() {
            return Err(format!("第 {line_number} 行：请填写策略或策略组"));
        }
        return Ok(ParsedRule {
            line_number,
            rule_type,
            payload: String::new(),
            target,
            options: Vec::new(),
            logical: false,
        });
    }
    if fields.len() < 3 {
        return Err(format!(
            "第 {line_number} 行：规则格式无效，需要「类型,内容,策略」"
        ));
    }
    let payload = fields[1].trim().to_string();
    if payload.is_empty() {
        return Err(format!("第 {line_number} 行：匹配内容不能为空"));
    }
    let target = canonicalize_target(&fields[2]);
    if target.is_empty() {
        return Err(format!("第 {line_number} 行：请填写策略或策略组"));
    }
    let options: Vec<String> = fields[3..]
        .iter()
        .map(|option| option.trim().to_ascii_lowercase())
        .filter(|option| !option.is_empty())
        .collect();
    match rule_type.as_str() {
        "IP-CIDR" | "SRC-IP-CIDR" => {
            let Ok(net) = payload.parse::<IpNet>() else {
                return Err(format!("第 {line_number} 行：IP 网段格式无效"));
            };
            if !net.addr().is_ipv4() {
                return Err(format!(
                    "第 {line_number} 行：IP-CIDR 需要使用 IPv4 网段"
                ));
            }
        }
        "IP-CIDR6" => {
            let Ok(net) = payload.parse::<IpNet>() else {
                return Err(format!("第 {line_number} 行：IP 网段格式无效"));
            };
            if !net.addr().is_ipv6() {
                return Err(format!(
                    "第 {line_number} 行：IP-CIDR6 需要使用 IPv6 网段"
                ));
            }
        }
        "IP-ASN" => {
            if payload.parse::<u32>().ok().filter(|asn| *asn > 0).is_none() {
                return Err(format!("第 {line_number} 行：IP-ASN 需为正整数"));
            }
        }
        "DST-PORT" | "SRC-PORT" => {
            if !port_token_valid(&payload) {
                return Err(format!(
                    "第 {line_number} 行：端口需为 1–65535 的整数或范围"
                ));
            }
        }
        "GEOIP" | "SRC-GEOIP" | "GEOSITE" => {
            let valid = !payload.is_empty()
                && payload
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '!' | '.'));
            if !valid {
                return Err(format!("第 {line_number} 行：地理规则内容格式无效"));
            }
        }
        "AND" | "OR" | "NOT" => {
            if !logical_payload_valid(&payload) {
                return Err(format!("第 {line_number} 行：逻辑规则需要完整的括号"));
            }
        }
        "RULE-SET" if !options.is_empty() => {
            return Err(format!(
                "第 {line_number} 行：RULE-SET 不支持附加选项"
            ));
        }
        _ => {}
    }
    let logical = matches!(rule_type.as_str(), "AND" | "OR" | "NOT");
    Ok(ParsedRule {
        line_number,
        rule_type,
        payload,
        target,
        options,
        logical,
    })
}

fn make_issue(
    severity: &str,
    field: &str,
    line: Option<usize>,
    message: String,
) -> RuleIssue {
    RuleIssue {
        severity: severity.into(),
        field: field.into(),
        line,
        message: crate::i18n::localize(&message),
    }
}

fn validate_content(content: &RuleProfileContent) -> RuleValidation {
    let mut errors: Vec<RuleIssue> = Vec::new();
    let mut warnings: Vec<RuleIssue> = Vec::new();

    let mut group_names: HashSet<String> = HashSet::new();
    for (index, group) in content.proxy_groups.iter().enumerate() {
        let number = index + 1;
        let name = group.name.trim();
        if name.is_empty() {
            errors.push(make_issue(
                "error",
                "proxyGroups",
                None,
                format!("第 {number} 个策略组：名称不能为空"),
            ));
        } else if !group_names.insert(name.to_string()) {
            errors.push(make_issue(
                "error",
                "proxyGroups",
                None,
                format!("策略组名称「{name}」重复"),
            ));
        }
        if !matches!(
            group.kind.as_str(),
            "select" | "url-test" | "fallback" | "load-balance"
        ) {
            errors.push(make_issue(
                "error",
                "proxyGroups",
                None,
                format!("第 {number} 个策略组：类型无效"),
            ));
        }
        if group.entries.is_empty() {
            errors.push(make_issue(
                "error",
                "proxyGroups",
                None,
                format!("第 {number} 个策略组：至少需要一个成员或匹配规则"),
            ));
        }
        if group.kind != "select" && !group.kind.is_empty() && !valid_http_url(&group.url) {
            errors.push(make_issue(
                "error",
                "proxyGroups",
                None,
                format!("第 {number} 个策略组：测试地址需为有效的 http(s) 链接"),
            ));
        }
    }

    let mut provider_names: HashSet<String> = HashSet::new();
    let mut providers_behavior: HashMap<String, String> = HashMap::new();
    let mut providers_format: HashMap<String, String> = HashMap::new();
    for (index, provider) in content.rule_providers.iter().enumerate() {
        let number = index + 1;
        let name = provider.name.trim();
        if name.is_empty() {
            errors.push(make_issue(
                "error",
                "ruleProviders",
                None,
                format!("第 {number} 个规则集：名称不能为空"),
            ));
        } else if !provider_names.insert(name.to_string()) {
            errors.push(make_issue(
                "error",
                "ruleProviders",
                None,
                format!("规则集名称「{name}」重复"),
            ));
        } else {
            providers_behavior.insert(name.to_string(), provider.behavior.clone());
            providers_format.insert(name.to_string(), provider.format.clone());
        }
        if !matches!(
            provider.behavior.as_str(),
            "classical" | "domain" | "ipcidr"
        ) {
            errors.push(make_issue(
                "error",
                "ruleProviders",
                None,
                format!("第 {number} 个规则集：行为仅支持 classical、domain 或 ipcidr"),
            ));
        }
        if !matches!(provider.format.as_str(), "yaml" | "text") {
            errors.push(make_issue(
                "error",
                "ruleProviders",
                None,
                format!("第 {number} 个规则集：格式仅支持 yaml 或 text"),
            ));
        }
        if !valid_http_url(&provider.url) {
            errors.push(make_issue(
                "error",
                "ruleProviders",
                None,
                format!("第 {number} 个规则集：地址需为有效的 http(s) 链接"),
            ));
        }
    }

    let mut parsed_rules: Vec<ParsedRule> = Vec::new();
    let mut duplicates: HashSet<String> = HashSet::new();
    let mut match_line: Option<usize> = None;
    let mut warned_yaml_providers: HashSet<String> = HashSet::new();
    let last_index = content.rules.len();
    let mut has_rule_set_or_logic = false;
    let mut has_domain_regex = false;
    let mut has_logical = false;

    for (index, raw_line) in content.rules.iter().enumerate() {
        let line_number = index + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parsed = match parse_rule_line(line, line_number) {
            Ok(parsed) => parsed,
            Err(message) => {
                errors.push(make_issue("error", "rules", Some(line_number), message));
                continue;
            }
        };
        if !BUILTIN_TARGETS.contains(&parsed.target.as_str())
            && !group_names.contains(&parsed.target)
        {
            errors.push(make_issue(
                "error",
                "rules",
                Some(line_number),
                format!(
                    "第 {line_number} 行：策略「{}」未在策略组中定义",
                    parsed.target
                ),
            ));
        }
        if parsed.rule_type == "RULE-SET" {
            has_rule_set_or_logic = true;
            if !provider_names.contains(&parsed.payload) {
                errors.push(make_issue(
                    "error",
                    "rules",
                    Some(line_number),
                    format!(
                        "第 {line_number} 行：规则引用的规则集「{}」未定义",
                        parsed.payload
                    ),
                ));
            } else if providers_format
                .get(&parsed.payload)
                .is_some_and(|format| format == "yaml")
                && warned_yaml_providers.insert(parsed.payload.clone())
            {
                warnings.push(make_issue(
                    "warning",
                    "rules",
                    Some(line_number),
                    format!(
                        "第 {line_number} 行：规则集「{}」为 YAML 格式，subconverter 外部配置通常需使用文本规则列表",
                        parsed.payload
                    ),
                ));
            }
        }
        if parsed.logical {
            has_rule_set_or_logic = true;
            has_logical = true;
        }
        if parsed.rule_type == "DOMAIN-REGEX" {
            has_domain_regex = true;
        }
        if matches!(parsed.rule_type.as_str(), "MATCH" | "FINAL") {
            if match_line.is_some() {
                errors.push(make_issue(
                    "error",
                    "rules",
                    Some(line_number),
                    format!("第 {line_number} 行：MATCH 或 FINAL 必须是最后一条规则"),
                ));
            }
            match_line = Some(line_number);
            if index + 1 != last_index {
                errors.push(make_issue(
                    "error",
                    "rules",
                    Some(line_number),
                    format!("第 {line_number} 行：MATCH 或 FINAL 必须是最后一条规则"),
                ));
            }
        }
        if !KNOWN_RULE_TYPES.contains(&parsed.rule_type.as_str()) {
            warnings.push(make_issue(
                "warning",
                "rules",
                Some(line_number),
                format!(
                    "第 {line_number} 行：规则类型「{}」未内置校验，将按原样输出",
                    parsed.rule_type
                ),
            ));
        }
        if !duplicates.insert(line.to_string()) {
            warnings.push(make_issue(
                "warning",
                "rules",
                Some(line_number),
                format!("第 {line_number} 行：规则重复"),
            ));
        }
        parsed_rules.push(parsed);
    }

    if parsed_rules.is_empty() && errors.is_empty() {
        errors.push(make_issue(
            "error",
            "rules",
            None,
            "规则方案至少需要一条分流规则".into(),
        ));
    } else if match_line.is_none() && !parsed_rules.is_empty() {
        errors.push(make_issue(
            "error",
            "rules",
            None,
            "最后一条规则需为 MATCH 或 FINAL 兜底规则".into(),
        ));
    }
    if has_domain_regex {
        warnings.push(make_issue(
            "warning",
            "rules",
            None,
            "DOMAIN-REGEX 仅原样输出，未校验表达式".into(),
        ));
    }
    if has_logical {
        warnings.push(make_issue(
            "warning",
            "rules",
            None,
            "逻辑规则可能不被旧版 subconverter 或客户端支持".into(),
        ));
    }
    if has_rule_set_or_logic {
        warnings.push(make_issue(
            "warning",
            "rules",
            None,
            "导出为 Clash 规则集时会跳过 RULE-SET 与逻辑规则".into(),
        ));
    }

    let match_policy = parsed_rules
        .iter()
        .find(|rule| matches!(rule.rule_type.as_str(), "MATCH" | "FINAL"))
        .map(|rule| rule.target.clone());

    RuleValidation {
        valid: errors.is_empty(),
        errors,
        warnings,
        rule_count: content.rules.len(),
        proxy_group_count: content.proxy_groups.len(),
        rule_provider_count: content.rule_providers.len(),
        match_policy,
    }
}

fn validate_profile_fields(
    name: Option<&str>,
    description: Option<&str>,
    content: &RuleProfileContent,
) -> RuleValidation {
    let mut validation = validate_content(content);
    if let Some(name) = name {
        let trimmed = name.trim();
        let issue = if trimmed.is_empty() {
            Some("请填写规则方案名称".to_string())
        } else if trimmed.chars().count() > MAX_NAME_CHARS {
            Some(format!("规则方案名称不能超过 {MAX_NAME_CHARS} 个字符"))
        } else {
            None
        };
        if let Some(message) = issue {
            validation
                .errors
                .insert(0, make_issue("error", "name", None, message));
        }
    }
    if let Some(description) = description
        && description.chars().count() > MAX_DESCRIPTION_CHARS
    {
        validation.errors.insert(
            0,
            make_issue(
                "error",
                "description",
                None,
                format!("规则说明不能超过 {MAX_DESCRIPTION_CHARS} 个字符"),
            ),
        );
    }
    validation.valid = validation.errors.is_empty();
    validation
}

fn validation_for_input(
    name: Option<&str>,
    description: Option<&str>,
    raw_content: &RuleProfileContent,
) -> RuleValidation {
    match normalize_content(raw_content.clone()) {
        Ok(normalized) => validate_profile_fields(name, description, &normalized),
        Err(message) => RuleValidation {
            valid: false,
            errors: vec![make_issue("error", "general", None, message)],
            warnings: Vec::new(),
            rule_count: raw_content.rules.len(),
            proxy_group_count: raw_content.proxy_groups.len(),
            rule_provider_count: raw_content.rule_providers.len(),
            match_policy: None,
        },
    }
}

fn prepare_render_content(
    content: &RuleProfileContent,
) -> Result<(RuleProfileContent, Vec<ParsedRule>), String> {
    let normalized = normalize_content(content.clone())?;
    let validation = validate_profile_fields(None, None, &normalized);
    if !validation.valid {
        return Err("规则校验未通过，无法生成配置".into());
    }
    let mut parsed = Vec::with_capacity(normalized.rules.len());
    for (index, line) in normalized.rules.iter().enumerate() {
        parsed.push(parse_rule_line(line, index + 1)?);
    }
    Ok((normalized, parsed))
}

fn format_proxy_group_line(group: &RuleProxyGroup, group_names: &HashSet<String>) -> String {
    let entries: Vec<String> = group
        .entries
        .iter()
        .map(|entry| {
            let trimmed = entry.trim();
            if trimmed.starts_with("[]") || trimmed.starts_with("!!") || trimmed.starts_with('!') {
                trimmed.to_string()
            } else if target_builtin(trimmed).is_some() || group_names.contains(trimmed) {
                format!("[]{trimmed}")
            } else {
                trimmed.to_string()
            }
        })
        .collect();
    if group.kind == "select" {
        return format!(
            "custom_proxy_group={}`select`{}",
            group.name,
            entries.join("`")
        );
    }
    let mut timing = group.interval.to_string();
    if group.timeout > 0 || group.tolerance > 0 {
        timing.push(',');
        if group.timeout > 0 {
            timing.push_str(&group.timeout.to_string());
        }
        if group.tolerance > 0 {
            timing.push(',');
            timing.push_str(&group.tolerance.to_string());
        }
    }
    format!(
        "custom_proxy_group={}`{}`{}`{}`{}",
        group.name,
        group.kind,
        entries.join("`"),
        group.url,
        timing
    )
}

fn render_ini_rule(rule: &ParsedRule, providers: &HashMap<String, RuleProvider>) -> Result<String, String> {
    if matches!(rule.rule_type.as_str(), "MATCH" | "FINAL") {
        return Ok(format!("ruleset={},[]FINAL", rule.target));
    }
    if rule.rule_type == "RULE-SET" {
        let provider = providers
            .get(&rule.payload)
            .ok_or_else(|| "规则引用的规则集未定义".to_string())?;
        let prefix = match provider.behavior.as_str() {
            "domain" => "clash-domain",
            "ipcidr" => "clash-ipcidr",
            _ => "clash-classic",
        };
        let mut line = format!("ruleset={},{}:{}", rule.target, prefix, provider.url);
        if provider.interval > 0 {
            line.push_str(&format!(",{}", provider.interval));
        }
        return Ok(line);
    }
    let mut parts = vec![rule.rule_type.clone(), rule.payload.clone()];
    parts.extend(rule.options.clone());
    Ok(format!("ruleset={},[]{}", rule.target, parts.join(",")))
}

fn generate_ini(
    profile_name: &str,
    revision: i64,
    content: &RuleProfileContent,
) -> Result<String, String> {
    let (normalized, parsed) = prepare_render_content(content)?;
    let group_names: HashSet<String> = normalized
        .proxy_groups
        .iter()
        .map(|group| group.name.clone())
        .collect();
    let providers: HashMap<String, RuleProvider> = normalized
        .rule_providers
        .iter()
        .map(|provider| (provider.name.clone(), provider.clone()))
        .collect();
    let mut output = String::new();
    output.push_str(&format!(
        "# Subgate rule profile: {} (rev {revision})\n",
        one_line(profile_name)
    ));
    output.push_str("[custom]\n");
    output.push_str("enable_rule_generator=false\n");
    output.push_str("overwrite_original_rules=true\n\n");
    if !normalized.proxy_groups.is_empty() {
        output.push_str("# Proxy groups\n");
        for group in &normalized.proxy_groups {
            output.push_str(&format_proxy_group_line(group, &group_names));
            output.push('\n');
        }
        output.push('\n');
    }
    output.push_str("# Rules\n");
    for rule in &parsed {
        output.push_str(&render_ini_rule(rule, &providers)?);
        output.push('\n');
    }
    Ok(output)
}

fn rule_set_payload_lines(parsed: &[ParsedRule]) -> Vec<String> {
    parsed
        .iter()
        .filter(|rule| {
            !matches!(
                rule.rule_type.as_str(),
                "MATCH" | "FINAL" | "RULE-SET" | "AND" | "OR" | "NOT"
            ) && !rule.logical
        })
        .map(|rule| {
            let mut parts = vec![rule.rule_type.clone(), rule.payload.clone()];
            parts.extend(rule.options.clone());
            parts.join(",")
        })
        .collect()
}

fn generate_rule_set_yaml(
    profile_name: &str,
    revision: i64,
    content: &RuleProfileContent,
) -> Result<String, String> {
    let (_, parsed) = prepare_render_content(content)?;
    let items: Vec<serde_yaml::Value> = rule_set_payload_lines(&parsed)
        .into_iter()
        .map(serde_yaml::Value::String)
        .collect();
    let mut mapping = serde_yaml::Mapping::new();
    mapping.insert(
        serde_yaml::Value::String("payload".into()),
        serde_yaml::Value::Sequence(items),
    );
    let body = serde_yaml::to_string(&serde_yaml::Value::Mapping(mapping))
        .map_err(|err| err.to_string())?;
    Ok(format!(
        "# Subgate ruleset: {} (rev {revision})\n{body}",
        one_line(profile_name)
    ))
}

fn generate_rule_set_list(content: &RuleProfileContent) -> Result<String, String> {
    let (_, parsed) = prepare_render_content(content)?;
    let lines = rule_set_payload_lines(&parsed);
    if lines.is_empty() {
        return Ok(String::new());
    }
    let mut output = lines.join("\n");
    output.push('\n');
    Ok(output)
}

fn rule_set_export_preview(
    format: &str,
    profile_name: &str,
    revision: i64,
    content: &RuleProfileContent,
) -> Result<String, String> {
    match format {
        "ini" => generate_ini(profile_name, revision, content),
        "yaml" | "yml" => generate_rule_set_yaml(profile_name, revision, content),
        "list" => generate_rule_set_list(content),
        _ => Err("不支持的导出格式".into()),
    }
}

fn normalize_test_target(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请输入要测试的域名或 IP".into());
    }
    let host = if trimmed.contains("://") {
        url::Url::parse(trimmed)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_default()
    } else {
        trimmed
            .split('/')
            .next()
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return Err("请输入要测试的域名或 IP".into());
    }
    Ok(host)
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

fn simulate_rule_match(
    content: &RuleProfileContent,
    raw_value: &str,
) -> Result<RuleTestResult, String> {
    let normalized = normalize_content(content.clone())?;
    let value = normalize_test_target(raw_value)?;
    let ip: Option<IpAddr> = value.parse::<IpAddr>().ok();
    let mut skipped = 0usize;
    let mut checked = 0usize;
    for (index, line) in normalized.rules.iter().enumerate() {
        let parsed = match parse_rule_line(line, index + 1) {
            Ok(parsed) => parsed,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        checked += 1;
        let matched = match parsed.rule_type.as_str() {
            "MATCH" | "FINAL" => true,
            "DOMAIN" => value == parsed.payload.to_ascii_lowercase(),
            "DOMAIN-SUFFIX" => {
                let suffix = parsed
                    .payload
                    .trim_start_matches('.')
                    .to_ascii_lowercase();
                !suffix.is_empty()
                    && (value == suffix || value.ends_with(&format!(".{suffix}")))
            }
            "DOMAIN-KEYWORD" => value.contains(&parsed.payload.to_ascii_lowercase()),
            "DOMAIN-WILDCARD" => {
                wildcard_match(&parsed.payload.to_ascii_lowercase(), &value)
            }
            "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR" => match (ip, parsed.payload.parse::<IpNet>()) {
                (Some(ip), Ok(net)) => net.contains(&ip),
                (None, Ok(_)) => {
                    skipped += 1;
                    false
                }
                (_, Err(_)) => {
                    skipped += 1;
                    false
                }
            },
            _ => {
                skipped += 1;
                false
            }
        };
        if matched {
            return Ok(RuleTestResult {
                value,
                matched: Some(RuleTestMatch {
                    line_number: parsed.line_number,
                    line: line.clone(),
                    rule_type: parsed.rule_type,
                    payload: parsed.payload,
                    target: parsed.target,
                }),
                checked,
                skipped,
            });
        }
    }
    Ok(RuleTestResult {
        value,
        matched: None,
        checked,
        skipped,
    })
}

fn map_profile_row(row: &Row<'_>) -> rusqlite::Result<RuleProfileRow> {
    let content_json: String = row.get(7)?;
    let published_json: Option<String> = row.get(8)?;
    Ok(RuleProfileRow {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        token: row.get(3)?,
        enabled: row.get::<_, i64>(4)? != 0,
        listed_public: row.get::<_, i64>(5)? != 0,
        content: serde_json::from_str(&content_json).unwrap_or_default(),
        published: published_json.and_then(|raw| serde_json::from_str(&raw).ok()),
        revision: row.get(9)?,
        published_at: row.get(10)?,
        last_access_at: row.get(11)?,
        access_count: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn list_profiles_conn(conn: &Connection) -> rusqlite::Result<Vec<RuleProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {RULE_PROFILE_COLUMNS} FROM rule_profiles ORDER BY sort_order ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], map_profile_row)?;
    rows.collect()
}

fn get_profile_conn(conn: &Connection, id: i64) -> rusqlite::Result<Option<RuleProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {RULE_PROFILE_COLUMNS} FROM rule_profiles WHERE id = ?1"
    ))?;
    let mut rows = stmt.query_map([id], map_profile_row)?;
    rows.next().transpose()
}

fn get_profile_by_token_conn(
    conn: &Connection,
    token: &str,
) -> rusqlite::Result<Option<RuleProfileRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {RULE_PROFILE_COLUMNS} FROM rule_profiles WHERE token = ?1"
    ))?;
    let mut rows = stmt.query_map([token], map_profile_row)?;
    rows.next().transpose()
}

#[allow(clippy::too_many_arguments)]
fn insert_profile_conn(
    conn: &Connection,
    name: &str,
    description: &str,
    content: &RuleProfileContent,
    enabled: bool,
    listed_public: bool,
    now: i64,
) -> rusqlite::Result<RuleProfileRow> {
    let sort_order: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM rule_profiles",
        [],
        |row| row.get(0),
    )?;
    let token = create_unique_token(conn)?;
    let content_json = serde_json::to_string(content).unwrap_or_else(|_| "{}".into());
    conn.execute(
        "INSERT INTO rule_profiles (name, description, token, enabled, listed_public, sort_order, content_json, revision, access_count, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0, ?8, ?8)",
        params![
            name,
            description,
            token,
            if enabled { 1 } else { 0 },
            if listed_public { 1 } else { 0 },
            sort_order,
            content_json,
            now
        ],
    )?;
    let id = conn.last_insert_rowid();
    get_profile_conn(conn, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn update_profile_conn(
    conn: &Connection,
    id: i64,
    row: &RuleProfileRow,
    now: i64,
) -> rusqlite::Result<Option<RuleProfileRow>> {
    let content_json = serde_json::to_string(&row.content).unwrap_or_else(|_| "{}".into());
    conn.execute(
        "UPDATE rule_profiles SET name = ?1, description = ?2, enabled = ?3, listed_public = ?4, content_json = ?5, updated_at = ?6 WHERE id = ?7",
        params![
            row.name,
            row.description,
            if row.enabled { 1 } else { 0 },
            if row.listed_public { 1 } else { 0 },
            content_json,
            now,
            id
        ],
    )?;
    get_profile_conn(conn, id)
}

fn delete_profile_conn(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    let affected = conn.execute("DELETE FROM rule_profiles WHERE id = ?1", [id])?;
    Ok(affected > 0)
}

fn publish_profile_conn(
    conn: &Connection,
    id: i64,
    now: i64,
) -> rusqlite::Result<Option<RuleProfileRow>> {
    let Some(current) = get_profile_conn(conn, id)? else {
        return Ok(None);
    };
    let revision = current.revision + 1;
    let snapshot = RulePublishSnapshot {
        name: current.name.clone(),
        description: current.description.clone(),
        content: current.content.clone(),
        revision,
        published_at: now,
    };
    let published_json = serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".into());
    conn.execute(
        "UPDATE rule_profiles SET published_json = ?1, revision = ?2, published_at = ?3, updated_at = ?3 WHERE id = ?4",
        params![published_json, revision, now, id],
    )?;
    get_profile_conn(conn, id)
}

fn unpublish_profile_conn(
    conn: &Connection,
    id: i64,
    now: i64,
) -> rusqlite::Result<Option<RuleProfileRow>> {
    conn.execute(
        "UPDATE rule_profiles SET published_json = NULL, updated_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    get_profile_conn(conn, id)
}

fn reset_token_conn(
    conn: &Connection,
    id: i64,
    now: i64,
) -> rusqlite::Result<Option<RuleProfileRow>> {
    let token = create_unique_token(conn)?;
    conn.execute(
        "UPDATE rule_profiles SET token = ?1, updated_at = ?2 WHERE id = ?3",
        params![token, now, id],
    )?;
    get_profile_conn(conn, id)
}

fn profile_status(row: &RuleProfileRow) -> &'static str {
    if !row.enabled {
        "disabled"
    } else if row.published.is_some() {
        "published"
    } else if row.revision > 0 || row.published_at.is_some() {
        "offline"
    } else {
        "draft"
    }
}

fn rule_links(token: &str) -> Value {
    json!({
        "ini": format!("/rules/{token}.ini"),
        "yaml": format!("/rules/{token}.yaml"),
        "list": format!("/rules/{token}.list"),
    })
}

fn profile_summary_value(row: &RuleProfileRow) -> Value {
    let validation = validate_profile_fields(Some(&row.name), Some(&row.description), &row.content);
    let has_unpublished_changes = row.published.as_ref().is_some_and(|snapshot| {
        snapshot.name != row.name
            || snapshot.description != row.description
            || snapshot.content != row.content
    });
    json!({
        "id": row.id,
        "name": row.name,
        "description": row.description,
        "token": row.token,
        "enabled": row.enabled,
        "listedOnPublicPage": row.listed_public,
        "status": profile_status(row),
        "hasUnpublishedChanges": has_unpublished_changes,
        "revision": row.revision,
        "publishedAt": row.published_at,
        "publishedName": row.published.as_ref().map(|snapshot| snapshot.name.clone()),
        "publishedRevision": row.published.as_ref().map(|snapshot| snapshot.revision),
        "lastAccessAt": row.last_access_at,
        "accessCount": row.access_count,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
        "ruleCount": row.content.rules.len(),
        "proxyGroupCount": row.content.proxy_groups.len(),
        "ruleProviderCount": row.content.rule_providers.len(),
        "valid": validation.valid,
        "errorCount": validation.errors.len(),
        "warningCount": validation.warnings.len(),
        "links": rule_links(&row.token),
    })
}

fn profile_detail_value(row: &RuleProfileRow, base_url: &str) -> Value {
    let validation = validate_profile_fields(Some(&row.name), Some(&row.description), &row.content);
    let mut value = profile_summary_value(row);
    if let Some(map) = value.as_object_mut() {
        map.insert(
            "content".into(),
            serde_json::to_value(&row.content).unwrap_or(Value::Null),
        );
        map.insert(
            "validation".into(),
            serde_json::to_value(&validation).unwrap_or(Value::Null),
        );
        map.insert("publicBaseUrl".into(), json!(base_url));
    }
    value
}

fn public_base_url(state: &AppState) -> String {
    state
        .get_settings()
        .short_link_public_base_url
        .trim()
        .trim_end_matches('/')
        .to_string()
}

fn api_error(status: StatusCode, message: &str) -> Response {
    let message = crate::i18n::localize(message);
    (status, Json(json!({ "error": message }))).into_response()
}

fn load_profile(state: &AppState, id: i64) -> Result<Option<RuleProfileRow>, String> {
    state
        .db
        .with_conn(|conn| get_profile_conn(conn, id))
        .map_err(|err| err.to_string())
}

fn build_export_json(
    row: &RuleProfileRow,
    name: &str,
    description: &str,
    content: &RuleProfileContent,
    source: &str,
) -> Value {
    json!({
        "format": "subgate.rule-profile",
        "version": 1,
        "exportedAt": now_ms(),
        "source": source,
        "profile": {
            "name": name,
            "description": description,
            "enabled": row.enabled,
            "listedOnPublicPage": row.listed_public,
            "content": content,
        },
    })
}

pub async fn list_profiles_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match state.db.with_conn(list_profiles_conn) {
        Ok(rows) => {
            let items: Vec<Value> = rows.iter().map(profile_summary_value).collect();
            Json(json!({
                "items": items,
                "publicBaseUrl": public_base_url(&state),
                "defaultContent": default_rule_content(),
            }))
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn create_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RuleProfileInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let name = match normalize_profile_name(input.name.as_deref().unwrap_or("")) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let description = match normalize_description(input.description.as_deref().unwrap_or("")) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let raw_content = input.content.unwrap_or_else(default_rule_content);
    let content = match normalize_content(raw_content) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let enabled = input.enabled.unwrap_or(true);
    let listed_public = input.listed_on_public_page.unwrap_or(true);
    let now = now_ms();
    match state.db.with_conn(|conn| {
        insert_profile_conn(
            conn,
            &name,
            &description,
            &content,
            enabled,
            listed_public,
            now,
        )
    }) {
        Ok(row) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.create",
                &format!("#{} {}", row.id, row.name),
                &format!(
                    "enabled={} listed={} rules={}",
                    row.enabled,
                    row.listed_public,
                    row.content.rules.len()
                ),
            );
            (
                StatusCode::CREATED,
                Json(profile_detail_value(&row, &public_base_url(&state))),
            )
                .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn get_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match load_profile(&state, id) {
        Ok(Some(row)) => Json(profile_detail_value(&row, &public_base_url(&state))).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn update_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<RuleProfileInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let current = match load_profile(&state, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("规则方案操作失败：{err}"),
            );
        }
    };
    let mut next = current;
    if let Some(name) = input.name.as_deref() {
        match normalize_profile_name(name) {
            Ok(value) => next.name = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(description) = input.description.as_deref() {
        match normalize_description(description) {
            Ok(value) => next.description = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    if let Some(enabled) = input.enabled {
        next.enabled = enabled;
    }
    if let Some(listed_public) = input.listed_on_public_page {
        next.listed_public = listed_public;
    }
    if let Some(content) = input.content {
        match normalize_content(content) {
            Ok(value) => next.content = value,
            Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
        }
    }
    let now = now_ms();
    match state
        .db
        .with_conn(|conn| update_profile_conn(conn, id, &next, now))
    {
        Ok(Some(row)) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.update",
                &format!("#{} {}", row.id, row.name),
                &format!(
                    "enabled={} listed={} rules={}",
                    row.enabled,
                    row.listed_public,
                    row.content.rules.len()
                ),
            );
            Json(profile_detail_value(&row, &public_base_url(&state))).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn delete_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    match state.db.with_conn(|conn| delete_profile_conn(conn, id)) {
        Ok(true) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.delete",
                &format!("id={id}"),
                "deleted",
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn publish_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let current = match load_profile(&state, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("规则方案操作失败：{err}"),
            );
        }
    };
    let validation =
        validate_profile_fields(Some(&current.name), Some(&current.description), &current.content);
    if !validation.valid {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": crate::i18n::localize("规则校验未通过，请修复错误后发布"),
                "validation": validation,
            })),
        )
            .into_response();
    }
    let now = now_ms();
    match state
        .db
        .with_conn(|conn| publish_profile_conn(conn, id, now))
    {
        Ok(Some(row)) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.publish",
                &format!("#{} {}", row.id, row.name),
                &format!("rev={} rules={}", row.revision, row.content.rules.len()),
            );
            Json(profile_detail_value(&row, &public_base_url(&state))).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn unpublish_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let now = now_ms();
    match state
        .db
        .with_conn(|conn| unpublish_profile_conn(conn, id, now))
    {
        Ok(Some(row)) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.unpublish",
                &format!("#{} {}", row.id, row.name),
                "offline",
            );
            Json(profile_detail_value(&row, &public_base_url(&state))).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn reset_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let now = now_ms();
    match state
        .db
        .with_conn(|conn| reset_token_conn(conn, id, now))
    {
        Ok(Some(row)) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.reset_token",
                &format!("#{} {}", row.id, row.name),
                "token reset",
            );
            Json(profile_detail_value(&row, &public_base_url(&state))).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

pub async fn validate_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RuleValidateInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let _ = &state;
    let validation = validation_for_input(
        input.name.as_deref(),
        input.description.as_deref(),
        &input.content,
    );
    Json(json!({ "validation": validation })).into_response()
}

pub async fn preview_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RulePreviewInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let format = input.format.trim().to_ascii_lowercase();
    if !matches!(format.as_str(), "ini" | "yaml" | "yml" | "list") {
        return api_error(StatusCode::BAD_REQUEST, "不支持的预览格式");
    }
    let normalized_format = if format == "yml" { "yaml" } else { format.as_str() };
    let validation = validation_for_input(None, None, &input.content);
    if !validation.valid {
        return Json(json!({
            "format": normalized_format,
            "content": "",
            "validation": validation,
        }))
        .into_response();
    }
    let normalized = match normalize_content(input.content) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Subgate rule profile");
    let revision = input.revision.unwrap_or(0).max(0);
    match rule_set_export_preview(normalized_format, name, revision, &normalized) {
        Ok(content) => Json(json!({
            "format": normalized_format,
            "content": content,
            "validation": validation,
        }))
        .into_response(),
        Err(message) => api_error(StatusCode::BAD_REQUEST, &message),
    }
}

pub async fn test_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RuleTestInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let _ = &state;
    match simulate_rule_match(&input.content, &input.value) {
        Ok(result) => Json(json!({ "result": result })).into_response(),
        Err(message) => api_error(StatusCode::BAD_REQUEST, &message),
    }
}

pub async fn export_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let row = match load_profile(&state, id) {
        Ok(Some(row)) => row,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "规则方案不存在"),
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("规则方案操作失败：{err}"),
            );
        }
    };
    let format = query
        .get("format")
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "json".into());
    let source = query
        .get("source")
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "draft".into());
    let (name, description, content, revision, is_published) = if source == "published" {
        let Some(snapshot) = row.published.as_ref() else {
            return api_error(StatusCode::NOT_FOUND, "规则尚未发布");
        };
        (
            snapshot.name.clone(),
            snapshot.description.clone(),
            snapshot.content.clone(),
            snapshot.revision,
            true,
        )
    } else {
        (
            row.name.clone(),
            row.description.clone(),
            row.content.clone(),
            row.revision,
            false,
        )
    };
    let (body, content_type, extension) = match format.as_str() {
        "json" => {
            let payload = build_export_json(
                &row,
                &name,
                &description,
                &content,
                if is_published { "published" } else { "draft" },
            );
            match serde_json::to_string_pretty(&payload) {
                Ok(body) => (body, "application/json; charset=utf-8", "json"),
                Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
            }
        }
        "ini" | "yaml" | "yml" | "list" => {
            let validation = validate_profile_fields(Some(&name), Some(&description), &content);
            if !validation.valid {
                return api_error(StatusCode::BAD_REQUEST, "规则校验未通过，请修复错误后导出");
            }
            let normalized_format = if format == "yml" { "yaml" } else { format.as_str() };
            match rule_set_export_preview(normalized_format, &name, revision, &content) {
                Ok(body) => {
                    let (content_type, extension) = match normalized_format {
                        "ini" => ("text/plain; charset=utf-8", "ini"),
                        "yaml" => ("text/yaml; charset=utf-8", "yaml"),
                        _ => ("text/plain; charset=utf-8", "list"),
                    };
                    (body, content_type, extension)
                }
                Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
            }
        }
        _ => return api_error(StatusCode::BAD_REQUEST, "不支持的导出格式"),
    };
    let disposition = format!("attachment; filename=\"rule-profile-{id}.{extension}\"");
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_DISPOSITION, disposition)
        .body(Body::from(body))
        .unwrap_or_else(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "规则方案操作失败"))
}

pub async fn import_profile_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let profile_value = body.get("profile").cloned().unwrap_or(body);
    let Some(object) = profile_value.as_object() else {
        return api_error(StatusCode::BAD_REQUEST, "导入文件格式无效");
    };
    let name_raw = object.get("name").and_then(Value::as_str).unwrap_or("");
    if name_raw.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "导入文件缺少规则方案名称");
    }
    let name = match normalize_profile_name(name_raw) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let description = match normalize_description(
        object
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or(""),
    ) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let Some(content_value) = object.get("content") else {
        return api_error(StatusCode::BAD_REQUEST, "导入文件缺少规则内容");
    };
    let Ok(raw_content) = serde_json::from_value::<RuleProfileContent>(content_value.clone()) else {
        return api_error(StatusCode::BAD_REQUEST, "导入文件格式无效");
    };
    let content = match normalize_content(raw_content) {
        Ok(value) => value,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let enabled = object.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let listed_public = object
        .get("listedOnPublicPage")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let now = now_ms();
    match state.db.with_conn(|conn| {
        insert_profile_conn(
            conn,
            &name,
            &description,
            &content,
            enabled,
            listed_public,
            now,
        )
    }) {
        Ok(row) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "rules.profile.import",
                &format!("#{} {}", row.id, row.name),
                &format!("rules={}", row.content.rules.len()),
            );
            (
                StatusCode::CREATED,
                Json(profile_detail_value(&row, &public_base_url(&state))),
            )
                .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("规则方案操作失败：{err}"),
        ),
    }
}

fn parse_rule_file_route(requested: &str) -> Option<RuleFileRoute> {
    let trimmed = requested.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return None;
    }
    let (raw_token, raw_ext) = match trimmed.rsplit_once('.') {
        Some((token, ext)) => (token, ext.to_ascii_lowercase()),
        None => (trimmed, "ini".to_string()),
    };
    let format = match raw_ext.as_str() {
        "ini" => "ini",
        "yaml" | "yml" => "yaml",
        "list" => "list",
        _ => return None,
    };
    let token = raw_token.to_ascii_lowercase();
    if !valid_token(&token) {
        return None;
    }
    Some(RuleFileRoute { token, format })
}

pub fn serve_published_rule_file(
    db: &GuardDatabase,
    requested: &str,
    now: i64,
) -> Result<Option<PublicRuleFile>, String> {
    let Some(route) = parse_rule_file_route(requested) else {
        return Ok(None);
    };
    let row = db
        .with_conn(|conn| get_profile_by_token_conn(conn, &route.token))
        .map_err(|err| err.to_string())?;
    let Some(row) = row else {
        return Ok(None);
    };
    if !row.enabled {
        return Ok(None);
    }
    let Some(snapshot) = row.published.clone() else {
        return Ok(None);
    };
    let body = rule_set_export_preview(
        route.format,
        &snapshot.name,
        snapshot.revision,
        &snapshot.content,
    )?;
    let content_type = if route.format == "yaml" {
        "text/yaml; charset=utf-8"
    } else {
        "text/plain; charset=utf-8"
    };
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE rule_profiles SET last_access_at = ?1, access_count = access_count + 1 WHERE id = ?2",
            params![now, row.id],
        )?;
        Ok(())
    })
    .map_err(|err| err.to_string())?;
    Ok(Some(PublicRuleFile { body, content_type }))
}

pub fn listed_public_links(db: &GuardDatabase) -> Vec<PublishedRuleLink> {
    let rows = db.with_conn(list_profiles_conn).unwrap_or_default();
    rows.into_iter()
        .filter(|row| row.enabled && row.listed_public)
        .filter_map(|row| {
            let snapshot = row.published?;
            Some(PublishedRuleLink {
                name: snapshot.name,
                path: format!("/rules/{}.ini", row.token),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_content() -> RuleProfileContent {
        let mut content = default_rule_content();
        content.rule_providers.push(RuleProvider {
            name: "ads".into(),
            behavior: "classical".into(),
            format: "text".into(),
            url: "https://example.com/ads.list".into(),
            interval: 86_400,
        });
        content.rules.insert(0, "RULE-SET,ads,🛑 全球拦截".into());
        content.rules.insert(1, "DOMAIN-SUFFIX,example.com,🚀 节点选择".into());
        content.rules.insert(2, "IP-CIDR,203.0.113.0/24,DIRECT,no-resolve".into());
        content
    }

    #[test]
    fn default_content_validates_and_renders_expected_formats() {
        let content = normalize_content(default_rule_content()).unwrap();
        let validation = validate_profile_fields(Some("默认规则"), Some(""), &content);
        assert!(validation.valid, "errors: {:?}", validation.errors);
        assert_eq!(validation.match_policy.as_deref(), Some("🐟 漏网之鱼"));

        let ini = generate_ini("默认规则", 1, &content).unwrap();
        assert!(ini.contains("[custom]"));
        assert!(ini.contains("enable_rule_generator=false"));
        assert!(ini.contains("overwrite_original_rules=true"));
        assert!(ini.contains("custom_proxy_group=🚀 节点选择`select`[]♻️ 自动选择`[]DIRECT`.*"));
        assert!(ini.contains(
            "custom_proxy_group=♻️ 自动选择`url-test`.*`http://www.gstatic.com/generate_204`300,,50"
        ));
        assert!(ini.contains("ruleset=🎯 全球直连,[]GEOIP,CN"));
        assert!(ini.contains("ruleset=🐟 漏网之鱼,[]FINAL"));

        let yaml = generate_rule_set_yaml("默认规则", 1, &content).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
        let payload = parsed["payload"].as_sequence().unwrap();
        assert!(payload.iter().any(|item| item.as_str() == Some("IP-CIDR,10.0.0.0/8,no-resolve")));
        assert!(!yaml.contains("MATCH"));
        assert!(!yaml.contains("节点选择"));

        let list = generate_rule_set_list(&content).unwrap();
        assert!(list.contains("DOMAIN-SUFFIX,local\n"));
        assert!(!list.contains("MATCH"));
    }

    #[test]
    fn providers_render_to_ini_and_are_skipped_in_rule_sets() {
        let content = normalize_content(sample_content()).unwrap();
        let validation = validate_profile_fields(Some("带规则集"), Some(""), &content);
        assert!(validation.valid, "errors: {:?}", validation.errors);

        let ini = generate_ini("带规则集", 2, &content).unwrap();
        assert!(ini.contains(
            "ruleset=🛑 全球拦截,clash-classic:https://example.com/ads.list,86400"
        ));
        assert!(ini.contains("ruleset=🚀 节点选择,[]DOMAIN-SUFFIX,example.com"));

        let yaml = generate_rule_set_yaml("带规则集", 2, &content).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
        let payload = parsed["payload"].as_sequence().unwrap();
        assert!(payload.iter().any(|item| item.as_str() == Some("DOMAIN-SUFFIX,example.com")));
        assert!(payload.iter().any(|item| item.as_str() == Some("IP-CIDR,203.0.113.0/24,no-resolve")));
        assert!(!yaml.contains("RULE-SET"));
        assert!(!yaml.contains("🎯 全球直连"));
    }

    #[test]
    fn validation_reports_structural_and_semantic_problems() {
        let content = normalize_content(RuleProfileContent {
            proxy_groups: vec![
                RuleProxyGroup {
                    name: "Proxy".into(),
                    kind: "select".into(),
                    entries: vec!["DIRECT".into()],
                    ..RuleProxyGroup::default()
                },
                RuleProxyGroup {
                    name: "Proxy".into(),
                    kind: "weird".into(),
                    entries: Vec::new(),
                    url: "ftp://example.com".into(),
                    ..RuleProxyGroup::default()
                },
            ],
            rule_providers: vec![RuleProvider {
                name: "remote".into(),
                behavior: "invalid".into(),
                format: "xml".into(),
                url: "not-a-url".into(),
                interval: 86_400,
            }],
            rules: vec![
                "domain-suffix,example.com,Missing".into(),
                "IP-CIDR,not-a-cidr,DIRECT".into(),
                "IP-CIDR6,10.0.0.0/8,DIRECT".into(),
                "RULE-SET,missing,Proxy".into(),
                "FOO,bar,Proxy".into(),
                "MATCH,Proxy".into(),
                "DOMAIN-SUFFIX,dup.com,Proxy".into(),
                "DOMAIN-SUFFIX,dup.com,Proxy".into(),
            ],
        })
        .unwrap();
        let validation = validate_profile_fields(Some(""), None, &content);
        assert!(!validation.valid);
        let errors: Vec<String> = validation
            .errors
            .iter()
            .map(|issue| issue.message.clone())
            .collect();
        assert!(errors.iter().any(|msg| msg.contains("请填写规则方案名称")));
        assert!(errors.iter().any(|msg| msg.contains("策略组名称「Proxy」重复")));
        assert!(errors.iter().any(|msg| msg.contains("类型无效")));
        assert!(errors.iter().any(|msg| msg.contains("行为仅支持")));
        assert!(errors.iter().any(|msg| msg.contains("格式仅支持")));
        assert!(errors.iter().any(|msg| msg.contains("地址需为有效的 http(s) 链接")));
        assert!(errors.iter().any(|msg| msg.contains("策略「Missing」未在策略组中定义")));
        assert!(errors.iter().any(|msg| msg.contains("IP 网段格式无效")));
        assert!(errors.iter().any(|msg| msg.contains("IP-CIDR6 需要使用 IPv6 网段")));
        assert!(errors.iter().any(|msg| msg.contains("规则引用的规则集「missing」未定义")));
        assert!(errors.iter().any(|msg| msg.contains("MATCH 或 FINAL 必须是最后一条规则")));
        let warnings: Vec<String> = validation
            .warnings
            .iter()
            .map(|issue| issue.message.clone())
            .collect();
        assert!(warnings.iter().any(|msg| msg.contains("FOO") && msg.contains("未内置校验")));
        assert!(warnings.iter().any(|msg| msg.contains("规则重复")));
        assert_eq!(content.rules[0], "DOMAIN-SUFFIX,example.com,Missing");
        assert_eq!(content.rules[5], "MATCH,Proxy");
    }

    #[test]
    fn simulate_rule_match_handles_domains_ip_cidr_wildcard_and_skip() {
        let mut content = default_rule_content();
        content.rules = vec![
            "RULE-SET,ads,🛑 全球拦截".into(),
            "DOMAIN-SUFFIX,example.com,🚀 节点选择".into(),
            "DOMAIN-WILDCARD,*.wild.test,DIRECT".into(),
            "IP-CIDR,203.0.113.0/24,DIRECT,no-resolve".into(),
            "GEOIP,CN,🎯 全球直连".into(),
            "MATCH,🐟 漏网之鱼".into(),
        ];
        content.rule_providers.push(RuleProvider {
            name: "ads".into(),
            behavior: "classical".into(),
            format: "text".into(),
            url: "https://example.com/ads.list".into(),
            interval: 86_400,
        });
        let normalized = normalize_content(content).unwrap();
        assert!(validate_profile_fields(None, None, &normalized).valid);

        let suffix = simulate_rule_match(&normalized, "https://sub.example.com/path").unwrap();
        assert_eq!(suffix.value, "sub.example.com");
        let matched = suffix.matched.unwrap();
        assert_eq!(matched.line_number, 2);
        assert_eq!(matched.target, "🚀 节点选择");
        assert_eq!(suffix.skipped, 1);

        let ip = simulate_rule_match(&normalized, "203.0.113.9").unwrap();
        let matched = ip.matched.unwrap();
        assert_eq!(matched.line_number, 4);
        assert_eq!(matched.target, "DIRECT");

        let wildcard = simulate_rule_match(&normalized, "api.wild.test").unwrap();
        assert_eq!(wildcard.matched.unwrap().target, "DIRECT");

        let fallback = simulate_rule_match(&normalized, "8.8.8.8").unwrap();
        let matched = fallback.matched.unwrap();
        assert_eq!(matched.rule_type, "MATCH");
        assert_eq!(matched.target, "🐟 漏网之鱼");
        assert_eq!(fallback.skipped, 2);

        assert!(simulate_rule_match(&normalized, "   ").is_err());
    }

    #[test]
    fn db_publish_unpublish_reset_and_public_serving() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let content = normalize_content(sample_content()).unwrap();
        let row = db
            .with_conn(|conn| {
                insert_profile_conn(conn, "测试方案", "说明", &content, true, true, 100)
            })
            .unwrap();
        assert!(valid_token(&row.token));
        assert_eq!(profile_status(&row), "draft");
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", row.token), 100)
                .unwrap()
                .is_none()
        );

        let mut edited = row.clone();
        edited.content.rules.insert(
            edited.content.rules.len() - 1,
            "DOMAIN-SUFFIX,draft-only.example,🚀 节点选择".into(),
        );
        let updated = db
            .with_conn(|conn| update_profile_conn(conn, row.id, &edited, 110))
            .unwrap()
            .unwrap();
        assert_eq!(profile_status(&updated), "draft");
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", row.token), 110)
                .unwrap()
                .is_none()
        );

        let published = db
            .with_conn(|conn| publish_profile_conn(conn, row.id, 120))
            .unwrap()
            .unwrap();
        assert_eq!(published.revision, 1);
        assert_eq!(profile_status(&published), "published");
        assert!(published.published.is_some());
        let ini = serve_published_rule_file(&db, &format!("{}.ini", row.token), 121)
            .unwrap()
            .unwrap();
        assert_eq!(ini.content_type, "text/plain; charset=utf-8");
        assert!(ini.body.contains("ruleset=🚀 节点选择,[]DOMAIN-SUFFIX,example.com"));
        assert!(ini.body.contains("draft-only.example"));
        let yaml = serve_published_rule_file(&db, &format!("{}.yaml", row.token), 122)
            .unwrap()
            .unwrap();
        assert_eq!(yaml.content_type, "text/yaml; charset=utf-8");
        assert!(yaml.body.contains("payload:"));
        let list = serve_published_rule_file(
            &db,
            &format!("{}.list", row.token.to_ascii_uppercase()),
            123,
        )
        .unwrap()
        .unwrap();
        assert!(list.body.contains("DOMAIN-SUFFIX,example.com"));
        assert!(
            serve_published_rule_file(&db, &format!("{}.txt", row.token), 124)
                .unwrap()
                .is_none()
        );

        let mut draft2 = published.clone();
        draft2
            .content
            .rules
            .insert(draft2.content.rules.len() - 1, "DOMAIN-SUFFIX,second.example,DIRECT".into());
        db.with_conn(|conn| update_profile_conn(conn, row.id, &draft2, 130))
            .unwrap();
        let still_old = serve_published_rule_file(&db, &format!("{}.ini", row.token), 131)
            .unwrap()
            .unwrap();
        assert!(!still_old.body.contains("second.example"));
        let published2 = db
            .with_conn(|conn| publish_profile_conn(conn, row.id, 140))
            .unwrap()
            .unwrap();
        assert_eq!(published2.revision, 2);
        let now_new = serve_published_rule_file(&db, &format!("{}.ini", row.token), 141)
            .unwrap()
            .unwrap();
        assert!(now_new.body.contains("second.example"));

        let offline = db
            .with_conn(|conn| unpublish_profile_conn(conn, row.id, 150))
            .unwrap()
            .unwrap();
        assert_eq!(profile_status(&offline), "offline");
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", row.token), 151)
                .unwrap()
                .is_none()
        );

        let reset = db
            .with_conn(|conn| reset_token_conn(conn, row.id, 160))
            .unwrap()
            .unwrap();
        assert_ne!(reset.token, row.token);
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", row.token), 161)
                .unwrap()
                .is_none()
        );
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", reset.token), 161)
                .unwrap()
                .is_none()
        );
        db.with_conn(|conn| publish_profile_conn(conn, row.id, 170))
            .unwrap()
            .unwrap();
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", reset.token), 171)
                .unwrap()
                .is_some()
        );
        let refreshed = db
            .with_conn(|conn| get_profile_conn(conn, row.id))
            .unwrap()
            .unwrap();
        assert!(refreshed.access_count >= 1);
        assert_eq!(refreshed.last_access_at, Some(171));

        let loaded = db.with_conn(list_profiles_conn).unwrap();
        let public = listed_public_links(&db);
        assert_eq!(public.len(), 1);
        assert_eq!(public[0].path, format!("/rules/{}.ini", reset.token));
        assert_eq!(public[0].name, "测试方案");
        assert_eq!(loaded.len(), 1);

        assert!(db.with_conn(|conn| delete_profile_conn(conn, row.id)).unwrap());
        assert!(db.with_conn(list_profiles_conn).unwrap().is_empty());
        assert!(
            serve_published_rule_file(&db, &format!("{}.ini", reset.token), 180)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn helper_validators_cover_edge_cases() {
        assert!(port_token_valid("80"));
        assert!(port_token_valid("8000-9000"));
        assert!(!port_token_valid("0"));
        assert!(!port_token_valid("9000-8000"));
        assert!(!port_token_valid("abc"));
        assert!(logical_payload_valid("((DOMAIN,a.com),(DOMAIN,b.com))"));
        assert!(!logical_payload_valid("((DOMAIN,a.com)"));
        assert!(wildcard_match("*.example.com", "api.example.com"));
        assert!(!wildcard_match("*.example.com", "example.com"));
        assert!(valid_http_url("https://example.com/a.list"));
        assert!(!valid_http_url("ftp://example.com/a.list"));
        assert_eq!(
            normalize_rule_line(" domain-suffix , example.com , direct , no-resolve "),
            "DOMAIN-SUFFIX,example.com,DIRECT,no-resolve"
        );
        assert_eq!(normalize_rule_line("final,reject"), "FINAL,REJECT");
        assert_eq!(
            split_rule_fields("AND,((DOMAIN,a.com),(DOMAIN,b.com)),DIRECT"),
            vec!["AND", "((DOMAIN,a.com),(DOMAIN,b.com))", "DIRECT"]
        );
        assert!(parse_rule_line("MATCH,DIRECT,extra", 1).is_err());
        assert!(parse_rule_line("RULE-SET,ads,DIRECT,no-resolve", 1).is_err());
    }
}

