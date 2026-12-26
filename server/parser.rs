use std::collections::HashSet;

use percent_encoding::percent_decode_str;
use url::Url;

use crate::models::SubscriptionUserInfo;

#[derive(Debug, Clone)]
pub struct ParsedSubRequest {
    pub target: String,
    pub config_url: String,
    pub sub_urls: Vec<String>,
    pub sub_domains: Vec<String>,
    pub sub_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoTarget {
    pub target: &'static str,
    pub ver: Option<&'static str>,
}

fn surge_target_version(ua: &str) -> Option<&'static str> {
    let major = ua
        .split_once("surge")
        .and_then(|(_, rest)| rest.find('/').map(|index| &rest[index + 1..]))
        .map(|rest| rest.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
        .and_then(|digits| digits.parse::<u32>().ok());
    match major {
        Some(2) => Some("2"),
        Some(3) => Some("3"),
        Some(4) => Some("4"),
        _ => Some("5"),
    }
}

/// 解析 `target=auto`：按客户端 User-Agent 选择具体输出格式，避免依赖后端
/// subconverter 有限且偏旧的 UA 猜测（现代客户端可能收到 `Invalid target!`）。
/// 无法识别或浏览器 UA 默认按 Clash 输出，保证自动模式始终返回可用配置。
pub fn resolve_auto_target(user_agent: &str) -> AutoTarget {
    let ua = user_agent.trim().to_ascii_lowercase();
    if ua.contains("surge") {
        return AutoTarget {
            target: "surge",
            ver: surge_target_version(&ua),
        };
    }
    if ua.contains("shadowrocket") {
        return AutoTarget {
            target: "mixed",
            ver: None,
        };
    }
    if ua.contains("quantumult") {
        let is_x = ua.contains("quantumult x")
            || ua.contains("quantumultx")
            || ua.contains("quantumult%20x");
        return AutoTarget {
            target: if is_x { "quanx" } else { "quan" },
            ver: None,
        };
    }
    if ua.contains("loon") {
        return AutoTarget {
            target: "loon",
            ver: None,
        };
    }
    if ua.contains("surfboard") {
        return AutoTarget {
            target: "surfboard",
            ver: None,
        };
    }
    if ua.contains("sing-box")
        || ua.contains("singbox")
        || ua.contains("hiddify")
        || ua.contains("karing")
        || ua.starts_with("sfa/")
        || ua.starts_with("sfi/")
        || ua.starts_with("sft/")
    {
        return AutoTarget {
            target: "singbox",
            ver: None,
        };
    }
    if ua.contains("v2ray") {
        return AutoTarget {
            target: "v2ray",
            ver: None,
        };
    }
    AutoTarget {
        target: "clash",
        ver: None,
    }
}

/// 将查询串中的 `target=auto` 改写为解析后的具体目标与可选版本参数；
/// 非 auto 或没有 target 参数时返回 None。其余查询参数保持原有内容与顺序。
pub fn rewrite_auto_target_query(query_raw: &str, user_agent: &str) -> Option<String> {
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query_raw.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if !pairs.iter().any(|(key, value)| {
        key.eq_ignore_ascii_case("target") && value.trim().eq_ignore_ascii_case("auto")
    }) {
        return None;
    }
    let resolved = resolve_auto_target(user_agent);
    let mut serializer = url::form_urlencoded::Serializer::new(String::with_capacity(query_raw.len() + 16));
    let mut wrote_target = false;
    for (key, value) in pairs {
        if key.eq_ignore_ascii_case("target") {
            if wrote_target {
                continue;
            }
            serializer.append_pair("target", resolved.target);
            if let Some(ver) = resolved.ver {
                serializer.append_pair("ver", ver);
            }
            wrote_target = true;
            continue;
        }
        if resolved.ver.is_some() && key.eq_ignore_ascii_case("ver") {
            continue;
        }
        serializer.append_pair(&key, &value);
    }
    wrote_target.then(|| serializer.finish())
}

/// Replace the first `config` query value while preserving all other query
/// parameters, their order and encoding. Returns None when no `config` key
/// exists or the value is unchanged.
pub fn rewrite_config_query(query_raw: &str, new_config: &str) -> Option<String> {
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query_raw.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if !pairs.iter().any(|(key, _)| key.eq_ignore_ascii_case("config")) {
        return None;
    }
    let mut serializer =
        url::form_urlencoded::Serializer::new(String::with_capacity(query_raw.len() + 32));
    let mut wrote_config = false;
    let mut changed = false;
    for (key, value) in pairs {
        if key.eq_ignore_ascii_case("config") {
            if wrote_config {
                continue;
            }
            if value.trim() != new_config.trim() {
                changed = true;
            }
            serializer.append_pair("config", new_config);
            wrote_config = true;
            continue;
        }
        serializer.append_pair(&key, &value);
    }
    changed.then(|| serializer.finish())
}

const AUTO_ID_QUERY_KEYS: &[&str] = &[
    "id",
    "sub_id",
    "subid",
    "token",
    "sub",
    "key",
    "subscribe",
];

fn extract_short_path_token(path: &str) -> Option<&str> {
    let mut segments = path.split('/').filter(|segment| !segment.is_empty()).rev();
    let last = segments.next()?;
    let parent = segments.next()?;
    let valid_len = (4..=64).contains(&last.len());
    let valid_chars = last
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    (matches!(parent, "s" | "sub" | "subscribe" | "link" | "profile")
        && valid_len
        && valid_chars)
        .then_some(last)
}

fn safe_decode(value: &str) -> String {
    let mut current = value.to_string();
    for _ in 0..2 {
        match percent_decode_str(&current).decode_utf8() {
            Ok(decoded) if decoded != current => current = decoded.into_owned(),
            _ => break,
        }
    }
    current
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let hay = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return true;
    }
    hay.windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

const NON_ID_QUERY_KEYS: &[&str] = &[
    "url",
    "config",
    "target",
    "flag",
    "file",
    "filename",
    "client",
    "type",
    "format",
];

const COMMON_ROUTE_SEGMENTS: &[&str] = &[
    "api",
    "auth",
    "client",
    "clients",
    "clash",
    "clashr",
    "config",
    "configs",
    "convert",
    "converter",
    "default",
    "download",
    "feed",
    "feeds",
    "file",
    "files",
    "format",
    "getprofile",
    "getruleset",
    "index",
    "link",
    "links",
    "login",
    "main",
    "meta",
    "mihomo",
    "mixed",
    "node",
    "nodes",
    "panel",
    "premium",
    "profile",
    "profiles",
    "proxy",
    "proxies",
    "public",
    "quan",
    "quantumult",
    "render",
    "rule",
    "rules",
    "ruleset",
    "s",
    "service",
    "services",
    "static",
    "sub",
    "subconverter",
    "subscribe",
    "subscription",
    "subscriptions",
    "surge",
    "token",
    "update",
    "user",
    "users",
    "v1",
    "v2",
    "v3",
    "v2ray",
];

fn is_route_like_segment(segment: &str) -> bool {
    if COMMON_ROUTE_SEGMENTS
        .iter()
        .any(|route| segment.eq_ignore_ascii_case(route))
    {
        return true;
    }
    let mut count = 0usize;
    for part in segment.split(['-', '_']).filter(|part| !part.is_empty()) {
        count += 1;
        if COMMON_ROUTE_SEGMENTS
            .iter()
            .any(|route| part.eq_ignore_ascii_case(route))
        {
            continue;
        }
        let bytes = part.as_bytes();
        if !bytes.is_empty() && bytes.iter().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if bytes.len() > 1
            && bytes[0].eq_ignore_ascii_case(&b'v')
            && bytes[1..].iter().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        return false;
    }
    count > 1
}

fn has_uuid_shape(segment: &str) -> bool {
    let parts: Vec<&str> = segment.split('-').collect();
    const LENS: [usize; 5] = [8, 4, 4, 4, 12];
    parts.len() == 5
        && parts
            .iter()
            .zip(LENS)
            .all(|(part, len)| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// 判断一个路径片段或参数值是否像订阅令牌。
/// 不依赖订阅链接的前缀或参数名：十六进制串、UUID、以及长度足够的混合字符随机串都会被识别，
/// 同时排除 `api/v1/client/subscribe` 这类常见路由词，避免误判。
fn looks_like_token(value: &str) -> bool {
    let trimmed = value.trim();
    let len = trimmed.len();
    if !(12..=128).contains(&len) {
        return false;
    }
    let mut has_lower = false;
    let mut has_upper = false;
    let mut has_digit = false;
    let mut has_symbol = false;
    let mut all_hex = true;
    let mut seen: u128 = 0;
    let mut unique = 0usize;
    for byte in trimmed.bytes() {
        if !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
            return false;
        }
        let bit = 1u128 << byte;
        if seen & bit == 0 {
            seen |= bit;
            unique += 1;
        }
        if byte.is_ascii_lowercase() {
            has_lower = true;
        } else if byte.is_ascii_uppercase() {
            has_upper = true;
        } else if byte.is_ascii_digit() {
            has_digit = true;
        } else {
            has_symbol = true;
        }
        if all_hex && !byte.is_ascii_hexdigit() {
            all_hex = false;
        }
    }
    if is_route_like_segment(trimmed) {
        return false;
    }
    if all_hex {
        return len >= 16;
    }
    if has_uuid_shape(trimmed) {
        return true;
    }
    if unique < 6 {
        return false;
    }
    if has_digit && (has_lower || has_upper) {
        return len >= 16 || (has_upper && has_lower) || has_symbol;
    }
    has_upper && has_lower && len >= 20 && unique >= 10
}

fn extract_auto_path_token(parsed: &Url) -> Option<String> {
    let mut candidate = None;
    for raw in parsed.path_segments()? {
        if raw.is_empty() {
            continue;
        }
        match percent_decode_str(raw).decode_utf8() {
            Ok(decoded) => {
                if looks_like_token(&decoded) {
                    candidate = Some(decoded.into_owned());
                }
            }
            Err(_) => {
                if looks_like_token(raw) {
                    candidate = Some(raw.to_string());
                }
            }
        }
    }
    candidate
}

fn is_auto_id_key(key: &str) -> bool {
    AUTO_ID_QUERY_KEYS
        .iter()
        .any(|candidate| key.eq_ignore_ascii_case(candidate))
}

fn is_non_id_query_key(key: &str) -> bool {
    NON_ID_QUERY_KEYS
        .iter()
        .any(|candidate| key.eq_ignore_ascii_case(candidate))
}

fn extract_auto_query_token(parsed: &Url) -> Option<String> {
    parsed.query_pairs().find_map(|(key, value)| {
        if is_non_id_query_key(&key) {
            return None;
        }
        let val = value.trim();
        looks_like_token(val).then(|| val.to_string())
    })
}

fn extract_ids_from_parsed(parsed: &Url) -> Vec<String> {
    let mut ids = Vec::new();
    for (k, v) in parsed.query_pairs() {
        if is_auto_id_key(&k) {
            let val = v.trim();
            if !val.is_empty() {
                ids.push(val.to_string());
            }
        }
    }
    if let Some(token) = extract_short_path_token(parsed.path()) {
        ids.push(token.to_string());
    }

    // 常见参数名与短链路径未命中时，自动分析路径或查询参数中的令牌，
    // 例如 UUID、长十六进制串、长随机混合串，无需任何人工规则。
    if ids.is_empty()
        && let Some(id) =
            extract_auto_path_token(parsed).or_else(|| extract_auto_query_token(parsed))
    {
        ids.push(id);
    }

    ids
}

fn push_unique(list: &mut Vec<String>, seen: &mut HashSet<String>, value: String) {
    if seen.insert(value.clone()) {
        list.push(value);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseKind {
    Subscription,
    Other,
}

impl ResponseKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Subscription => "subscription",
            Self::Other => "other",
        }
    }
}

fn header_value<'a>(headers: &'a [(String, String)], key: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
}

pub(crate) fn is_subscription_link_line(line: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "vmess://",
        "vless://",
        "trojan://",
        "ss://",
        "ssr://",
        "hysteria://",
        "hysteria2://",
        "hy2://",
        "tuic://",
        "anytls://",
        "socks://",
    ];
    let trimmed = line.trim_start();
    PREFIXES
        .iter()
        .any(|prefix| starts_with_ignore_ascii_case(trimmed, prefix))
}

fn text_contains_subscription_link(text: &str) -> bool {
    text.lines().any(is_subscription_link_line)
}

fn json_looks_like_subscription(value: &serde_json::Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    let has_array = |key: &str| obj.get(key).is_some_and(|item| item.is_array());
    has_array("outbounds")
        || has_array("proxies")
        || has_array("servers")
        || (obj.contains_key("server") && obj.contains_key("server_port"))
}

fn decode_base64_loose_limited(input: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let capacity = (input.len() * 3 / 4).min(max_bytes);
    let mut out = Vec::with_capacity(capacity);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if out.len() < max_bytes {
                out.push(((buffer >> bits) & 0xff) as u8);
            }
        }
    }
    Some(out)
}

pub(crate) fn decode_base64_loose(input: &str) -> Option<Vec<u8>> {
    decode_base64_loose_limited(input, usize::MAX)
}

fn body_looks_like_subscription(body: &[u8]) -> bool {
    if body.is_empty() {
        return false;
    }
    let sample_len = body.len().min(64 * 1024);
    let sample = String::from_utf8_lossy(&body[..sample_len]);
    let trimmed = sample.trim_start_matches('\u{feff}').trim_start();
    if trimmed.is_empty() {
        return false;
    }
    if starts_with_ignore_ascii_case(trimmed, "<!doctype html")
        || starts_with_ignore_ascii_case(trimmed, "<html")
    {
        return false;
    }
    for line in trimmed.lines() {
        let line_trimmed = line.trim_start();
        if starts_with_ignore_ascii_case(line_trimmed, "proxies:")
            || starts_with_ignore_ascii_case(line_trimmed, "proxy-groups:")
            || starts_with_ignore_ascii_case(line_trimmed, "proxy-providers:")
            || starts_with_ignore_ascii_case(line_trimmed, "rule-providers:")
            || starts_with_ignore_ascii_case(line_trimmed, "[proxy]")
            || starts_with_ignore_ascii_case(line_trimmed, "[proxy group]")
            || starts_with_ignore_ascii_case(line_trimmed, "[server_local]")
            || starts_with_ignore_ascii_case(line_trimmed, "[policy]")
            || starts_with_ignore_ascii_case(line_trimmed, "#!managed-config")
            || is_subscription_link_line(line_trimmed)
        {
            return true;
        }
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && body.len() <= 4 * 1024 * 1024
        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(body)
        && json_looks_like_subscription(&value)
    {
        return true;
    }
    if (16..=512 * 1024).contains(&trimmed.len())
        && let Some(decoded) = decode_base64_loose_limited(trimmed, 8192)
    {
        let decoded_text = String::from_utf8_lossy(&decoded);
        if text_contains_subscription_link(&decoded_text) {
            return true;
        }
    }
    false
}

fn count_clash_proxies(text: &str) -> Option<usize> {
    let mut in_proxies = false;
    let mut item_indent: Option<usize> = None;
    let mut count = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        if indent == 0 {
            if in_proxies {
                if trimmed == "-" || trimmed.starts_with("- ") {
                    let target = *item_indent.get_or_insert(0);
                    if indent == target {
                        count += 1;
                    }
                    continue;
                }
                break;
            }
            if starts_with_ignore_ascii_case(trimmed, "proxies:") {
                let rest = trimmed["proxies:".len()..].trim();
                if rest.is_empty() || rest.starts_with('#') {
                    in_proxies = true;
                    continue;
                }
                if rest == "[]" {
                    return Some(0);
                }
                if rest.starts_with('[') && rest.ends_with(']') {
                    let inner = rest[1..rest.len() - 1].trim();
                    if inner.is_empty() {
                        return Some(0);
                    }
                    let mut depth = 0i32;
                    let mut items = 1usize;
                    let mut quote_char = '\0';
                    for ch in inner.chars() {
                        if quote_char != '\0' {
                            if ch == quote_char {
                                quote_char = '\0';
                            }
                            continue;
                        }
                        match ch {
                            '"' | '\'' => quote_char = ch,
                            '[' | '{' => depth += 1,
                            ']' | '}' => depth -= 1,
                            ',' if depth == 0 => items += 1,
                            _ => {}
                        }
                    }
                    return Some(items);
                }
                return None;
            }
            continue;
        }
        if in_proxies && (trimmed == "-" || trimmed.starts_with("- ")) {
            let target = *item_indent.get_or_insert(indent);
            if indent == target {
                count += 1;
            }
        }
    }
    in_proxies.then_some(count)
}

fn count_ini_proxy_lines(text: &str) -> Option<usize> {
    let mut in_proxy_section = false;
    let mut found_section = false;
    let mut count = 0usize;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with(';')
            || line.starts_with("//")
        {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_proxy_section = line.eq_ignore_ascii_case("[proxy]")
                || line.eq_ignore_ascii_case("[server_local]");
            if in_proxy_section {
                found_section = true;
            }
            continue;
        }
        if !in_proxy_section {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty()
            || value.is_empty()
            || name.eq_ignore_ascii_case("direct")
            || name.eq_ignore_ascii_case("reject")
            || value.eq_ignore_ascii_case("direct")
            || value.eq_ignore_ascii_case("reject")
        {
            continue;
        }
        count += 1;
    }
    found_section.then_some(count)
}

fn json_node_count(value: &serde_json::Value) -> Option<u32> {
    let clamp_count = |count: usize| Some(count.min(u32::MAX as usize) as u32);
    match value {
        serde_json::Value::Array(items) => {
            if items.is_empty() || !items.iter().all(|item| item.is_object()) {
                return None;
            }
            clamp_count(items.len())
        }
        serde_json::Value::Object(obj) => {
            if let Some(proxies) = obj.get("proxies").and_then(|item| item.as_array()) {
                return clamp_count(proxies.len());
            }
            if let Some(outbounds) = obj.get("outbounds").and_then(|item| item.as_array()) {
                const EXCLUDED: &[&str] = &[
                    "direct",
                    "block",
                    "dns",
                    "selector",
                    "urltest",
                    "freedom",
                    "blackhole",
                    "loopback",
                ];
                let count = outbounds
                    .iter()
                    .filter(|item| {
                        let outbound_type = item
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let tag = item.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                        !EXCLUDED
                            .iter()
                            .any(|entry| outbound_type.eq_ignore_ascii_case(entry))
                            && !tag.eq_ignore_ascii_case("direct")
                            && !tag.eq_ignore_ascii_case("block")
                            && !tag.eq_ignore_ascii_case("dns-out")
                    })
                    .count();
                return clamp_count(count);
            }
            if let Some(servers) = obj.get("servers").and_then(|item| item.as_array()) {
                return clamp_count(servers.len());
            }
            None
        }
        _ => None,
    }
}

/// 从后端订阅响应体中提取节点数量，支持 Clash/Surge/Quantumult X、
/// sing-box / V2Ray JSON、明文与 Base64 节点链接；无法识别的格式返回 None。
pub fn extract_node_count(headers: &[(String, String)], body: &[u8]) -> Option<u32> {
    if body.is_empty() {
        return None;
    }
    if header_value(headers, "content-type")
        .is_some_and(|value| contains_ignore_ascii_case(value, "text/html"))
    {
        return None;
    }
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    if starts_with_ignore_ascii_case(trimmed, "<!doctype html")
        || starts_with_ignore_ascii_case(trimmed, "<html")
    {
        return None;
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && trimmed.len() <= 8 * 1024 * 1024
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(count) = json_node_count(&value)
    {
        return Some(count);
    }
    if let Some(count) = count_clash_proxies(trimmed) {
        return Some(count.min(u32::MAX as usize) as u32);
    }
    let link_count = trimmed
        .lines()
        .filter(|line| is_subscription_link_line(line))
        .count();
    if link_count > 0 {
        return Some(link_count.min(u32::MAX as usize) as u32);
    }
    if (16..=512 * 1024).contains(&trimmed.len())
        && let Some(decoded) = decode_base64_loose(trimmed)
    {
        let decoded_text = String::from_utf8_lossy(&decoded);
        let count = decoded_text
            .lines()
            .filter(|line| is_subscription_link_line(line))
            .count();
        if count > 0 {
            return Some(count.min(u32::MAX as usize) as u32);
        }
    }
    if let Some(count) = count_ini_proxy_lines(trimmed) {
        return Some(count.min(u32::MAX as usize) as u32);
    }
    None
}

/// 根据后端返回的状态码、响应头与内容判断它是否是订阅转换结果：
/// 包含 `Subscription-UserInfo` / `Profile-Update-Interval` 头，或正文是
/// Clash / Surge / Quantumult X / sing-box / V2Ray / SSD / 节点链接等订阅配置。
pub fn classify_upstream_response(
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
) -> ResponseKind {
    if !(200..300).contains(&status) {
        return ResponseKind::Other;
    }
    if parse_subscription_userinfo(header_value(headers, "subscription-userinfo")).is_some()
        || header_value(headers, "profile-update-interval").is_some_and(|v| !v.trim().is_empty())
    {
        return ResponseKind::Subscription;
    }
    let content_type = header_value(headers, "content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.contains("text/html") {
        return ResponseKind::Other;
    }
    if body_looks_like_subscription(body) {
        return ResponseKind::Subscription;
    }
    ResponseKind::Other
}

pub fn parse_subscription_request(path: &str, query_raw: &str) -> ParsedSubRequest {
    let mut target = String::new();
    let mut config_url = String::new();
    let mut sub_urls = Vec::new();
    let mut sub_domains = Vec::new();
    let mut domain_seen = HashSet::new();
    let mut sub_ids = Vec::new();
    let mut id_seen = HashSet::new();
    let mut fallback_id: Option<String> = None;
    let is_getprofile = path == "/getprofile";

    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        let val = value.trim();
        if key.eq_ignore_ascii_case("target") && target.is_empty() {
            target = val.to_lowercase();
            continue;
        }
        if key.eq_ignore_ascii_case("config") && config_url.is_empty() {
            config_url = safe_decode(val);
            continue;
        }
        if key.eq_ignore_ascii_case("url") {
            let decoded = safe_decode(val);
            for part in decoded.split('|').map(str::trim).filter(|s| !s.is_empty()) {
                sub_urls.push(part.to_string());
                let candidate = if let Some(rest) = part.strip_prefix("tag:")
                    && let Some((_, inner)) = rest.split_once(',')
                {
                    inner.trim()
                } else {
                    part
                };
                if let Ok(parsed_url) = Url::parse(candidate) {
                    if let Some(host) = parsed_url.host_str() {
                        push_unique(
                            &mut sub_domains,
                            &mut domain_seen,
                            host.trim_end_matches('.').to_ascii_lowercase(),
                        );
                    }
                    for id in extract_ids_from_parsed(&parsed_url) {
                        push_unique(&mut sub_ids, &mut id_seen, id);
                    }
                }
            }
            continue;
        }
        if is_getprofile && key.eq_ignore_ascii_case("name") && !val.is_empty() {
            push_unique(&mut sub_ids, &mut id_seen, val.to_string());
        }
        if is_auto_id_key(&key) && !val.is_empty() {
            push_unique(&mut sub_ids, &mut id_seen, val.to_string());
        }
        if fallback_id.is_none()
            && !is_non_id_query_key(&key)
            && !key.eq_ignore_ascii_case("name")
            && looks_like_token(val)
        {
            fallback_id = Some(val.to_string());
        }
    }

    if sub_ids.is_empty()
        && let Some(id) = fallback_id
    {
        push_unique(&mut sub_ids, &mut id_seen, id);
    }

    ParsedSubRequest {
        target,
        config_url,
        sub_urls,
        sub_domains,
        sub_ids,
    }
}

pub fn parse_subscription_userinfo(header_value: Option<&str>) -> Option<SubscriptionUserInfo> {
    let raw = header_value?.trim();
    if raw.is_empty() {
        return None;
    }

    let mut info = SubscriptionUserInfo {
        upload: None,
        download: None,
        total: None,
        expire: None,
        raw: raw.to_string(),
    };
    let mut found = false;

    for pair in raw.split(';') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let Ok(num) = v.trim().parse::<u64>() else {
            continue;
        };
        let key = k.trim();
        if key.eq_ignore_ascii_case("upload") {
            info.upload = Some(num);
            found = true;
        } else if key.eq_ignore_ascii_case("download") {
            info.download = Some(num);
            found = true;
        } else if key.eq_ignore_ascii_case("total") {
            info.total = Some(num);
            found = true;
        } else if key.eq_ignore_ascii_case("expire") {
            info.expire = Some(num);
            found = true;
        }
    }

    found.then_some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_url_and_ids() {
        let query = "target=clash&url=https%3A%2F%2Fsub-a.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dtok_alpha123%7Chttps%3A%2F%2Fsub-b.example.org%2Fs%2FmyShortId9&config=https%3A%2F%2Fcfg.example.net%2Frule.ini";
        let parsed = parse_subscription_request("/sub", query);

        assert_eq!(parsed.target, "clash");
        assert_eq!(parsed.config_url, "https://cfg.example.net/rule.ini");
        assert_eq!(parsed.sub_urls.len(), 2);
        assert_eq!(parsed.sub_domains, vec!["sub-a.example.com", "sub-b.example.org"]);
        assert_eq!(parsed.sub_ids, vec!["tok_alpha123", "myShortId9"]);
    }

    #[test]
    fn rewrite_config_query_replaces_only_config() {
        let query = "target=clash&url=https%3A%2F%2Fexample.com%2Fsub&config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fsubgate-online-full-cf.ini&flag=1";
        let rewritten = rewrite_config_query(query, "https://raw.githubusercontent.com/cmliu/ACL4SSR/main/Clash/config/ACL4SSR_Online_Full_CF.ini").unwrap();
        let parsed = url::form_urlencoded::parse(rewritten.as_bytes()).collect::<std::collections::HashMap<_, _>>();
        assert!(parsed.get("config").unwrap().ends_with("ACL4SSR_Online_Full_CF.ini"));
        assert_eq!(parsed.get("target").map(|v| v.as_ref()), Some("clash"));
        assert_eq!(parsed.get("url").map(|v| v.as_ref()), Some("https://example.com/sub"));
        assert_eq!(parsed.get("flag").map(|v| v.as_ref()), Some("1"));
        assert!(rewrite_config_query("target=clash&url=x", "https://example.com/a.ini").is_none());
        assert!(rewrite_config_query("config=https://example.com/a.ini", "https://example.com/a.ini").is_none());
    }

    #[test]
    fn parses_profile_and_auto_ids() {
        let p = parse_subscription_request("/getprofile", "name=vip_01&token=sec99");
        assert!(p.sub_ids.contains(&"vip_01".to_string()));
        assert!(p.sub_ids.contains(&"sec99".to_string()));

        let c = parse_subscription_request(
            "/sub",
            "target=singbox&url=https%3A%2F%2Fnode.test%2Ffeed%2FcustomToken42xAb",
        );
        assert!(c.sub_ids.contains(&"customToken42xAb".to_string()));
    }

    #[test]
    fn parses_userinfo_header() {
        let info = parse_subscription_userinfo(Some(
            "upload=1024; download=2048; total=1048576; expire=1893456000",
        ))
        .unwrap();
        assert_eq!(info.upload, Some(1024));
        assert_eq!(info.download, Some(2048));
        assert_eq!(info.total, Some(1048576));
        assert_eq!(info.expire, Some(1893456000));
        assert!(parse_subscription_userinfo(None).is_none());
    }

    #[test]
    fn parses_arbitrary_path_and_query_tokens() {
        // 非预设前缀的 32 位十六进制路径令牌（例如 https://cdn.heiying.xyz/heiying/<令牌>）
        let p = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fcdn.heiying.xyz%2Fheiying%2Ff400c54473c8beec7f01289f70307269",
        );
        assert_eq!(p.sub_domains, vec!["cdn.heiying.xyz"]);
        assert_eq!(p.sub_ids, vec!["f400c54473c8beec7f01289f70307269"]);

        // 路径后还有格式片段时仍能识别令牌
        let trailing = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fcdn.example.com%2Ftenant%2Ff400c54473c8beec7f01289f70307269%2Fclash",
        );
        assert_eq!(trailing.sub_ids, vec!["f400c54473c8beec7f01289f70307269"]);

        // 任意路径中的 UUID
        let uuid = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fu%2F550e8400-e29b-41d4-a716-446655440000",
        );
        assert_eq!(uuid.sub_ids, vec!["550e8400-e29b-41d4-a716-446655440000"]);

        // 自动识别的查询参数，值为长随机串
        let query = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fapi.example.com%2Ffeed%3Fauth%3D9f86d081884c7d659a2feaa0c55ad015",
        );
        assert_eq!(query.sub_ids, vec!["9f86d081884c7d659a2feaa0c55ad015"]);

        // 顶层请求中的长随机参数值
        let top_level = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fapi.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe&auth=9f86d081884c7d659a2feaa0c55ad015",
        );
        assert_eq!(top_level.sub_ids, vec!["9f86d081884c7d659a2feaa0c55ad015"]);

        // 常见路由词与格式参数不会被误识别为订阅 ID
        let route = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fapi.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Fflag%3Dclash",
        );
        assert!(route.sub_ids.is_empty(), "unexpected ids: {:?}", route.sub_ids);
    }

    #[test]
    fn classifies_subscription_responses_from_backend() {
        let clash = b"mixed-port: 7890\nproxies:\n  - name: node-1\n";
        assert_eq!(
            classify_upstream_response(200, &[], clash),
            ResponseKind::Subscription
        );

        let surge = b"[General]\nmode = rule\n[Proxy]\nDIRECT = direct\n";
        assert_eq!(
            classify_upstream_response(200, &[], surge),
            ResponseKind::Subscription
        );

        let json = br#"{"outbounds":[{"type":"vmess","tag":"proxy"}]}"#;
        assert_eq!(
            classify_upstream_response(200, &[], json),
            ResponseKind::Subscription
        );

        // 整段 Base64 的节点链接（v2rayN 订阅）
        let encoded_links = b"dm1lc3M6Ly9hYmMxMjM=";
        assert_eq!(
            classify_upstream_response(200, &[], encoded_links),
            ResponseKind::Subscription
        );

        // 后端返回的订阅流量头
        let userinfo_headers = vec![(
            "Subscription-UserInfo".into(),
            "upload=1; download=2; total=100; expire=1893456000".into(),
        )];
        assert_eq!(
            classify_upstream_response(200, &userinfo_headers, b""),
            ResponseKind::Subscription
        );

        // HTML 挑战页 / 错误文本 / 非 2xx 响应不算订阅
        let html = b"<!doctype html><html><body>Just a moment...</body></html>";
        assert_eq!(
            classify_upstream_response(200, &[], html),
            ResponseKind::Other
        );
        assert_eq!(
            classify_upstream_response(200, &[], b"No nodes were found!"),
            ResponseKind::Other
        );
        assert_eq!(
            classify_upstream_response(400, &[], clash),
            ResponseKind::Other
        );
    }

    #[test]
    fn extracts_node_counts_from_common_subscription_formats() {
        let clash = b"port: 7890\nproxies:\n  - name: a\n    type: ss\n  - name: b\n    type: vmess\nproxy-groups:\n  - name: g\n";
        assert_eq!(extract_node_count(&[], clash), Some(2));
        // YAML 允许块序列与键同级，脱敏还原后的 Clash 输出即采用该形式
        let unindented = b"proxies:\n- name: a\n  type: ss\n- name: b\n  type: ss\n";
        assert_eq!(extract_node_count(&[], unindented), Some(2));
        assert_eq!(extract_node_count(&[], b"proxies: []\n"), Some(0));

        let surge = b"[General]\nmode = rule\n[Proxy]\nA = ss, 1.2.3.4, 443\nB = trojan, 1.2.3.5, 443\n[Proxy Group]\nG = select, A, B\n";
        assert_eq!(extract_node_count(&[], surge), Some(2));

        let sing_box = br#"{"outbounds":[{"type":"vmess","tag":"a"},{"type":"vless","tag":"b"},{"type":"direct","tag":"direct"},{"type":"selector","tag":"select"}]}"#;
        assert_eq!(extract_node_count(&[], sing_box), Some(2));

        assert_eq!(extract_node_count(&[], b"ss://abc\ntrojan://def\n"), Some(2));
        assert_eq!(extract_node_count(&[], b"dm1lc3M6Ly9hYmMxMjM="), Some(1));
        assert_eq!(extract_node_count(&[], b"No nodes were found!"), None);
        assert_eq!(
            extract_node_count(&[], b"<!doctype html><html><body>Just a moment...</body></html>"),
            None
        );
        assert_eq!(extract_node_count(&[], b""), None);
    }

    #[test]
    fn resolves_auto_target_from_client_user_agents() {
        let cases: &[(&str, &str, Option<&str>)] = &[
            ("clash-verge/v2.6.0", "clash", None),
            ("ClashMetaForAndroid/2.11.1", "clash", None),
            ("mihomo/1.19.0", "clash", None),
            ("FlClash/0.8.80", "clash", None),
            ("Stash/2.5.1", "clash", None),
            ("SFA/1.11.0 (sing-box 1.11.0; android)", "singbox", None),
            ("sing-box/1.11.0", "singbox", None),
            ("Hiddify/2.5.7", "singbox", None),
            ("Karing/1.0.0", "singbox", None),
            ("Shadowrocket/2.2.0 (iPhone; iOS 17.0)", "mixed", None),
            ("v2rayN/7.10.0", "v2ray", None),
            ("v2rayNG/1.9.0", "v2ray", None),
            ("Surge iOS/5.8.0", "surge", Some("5")),
            ("Surge Mac/6.1.0", "surge", Some("5")),
            ("Surge iOS/4.10.0", "surge", Some("4")),
            ("Surge/3.2", "surge", Some("3")),
            ("Loon/3.2.0", "loon", None),
            ("Quantumult%20X/1.0.2", "quanx", None),
            ("Quantumult X/1.0.2", "quanx", None),
            ("Quantumult/1.0", "quan", None),
            ("Surfboard/2.0.0", "surfboard", None),
            ("Mozilla/5.0 (Windows NT 10.0; Win64; x64)", "clash", None),
            ("UnknownClient/1.0", "clash", None),
        ];
        for &(ua, target, ver) in cases {
            let resolved = resolve_auto_target(ua);
            assert_eq!(resolved.target, target, "ua={ua}");
            assert_eq!(resolved.ver, ver, "ua={ua}");
        }
    }

    #[test]
    fn rewrites_auto_target_query_and_preserves_other_params() {
        let rewritten = rewrite_auto_target_query(
            "target=auto&url=https%3A%2F%2Fexample.com%2Fsub&flag=meta&target=clash",
            "SFA/1.11.0",
        )
        .expect("auto query should be rewritten");
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(rewritten.as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(
            pairs.iter().filter(|(key, _)| key == "target").count(),
            1
        );
        assert!(pairs.contains(&("target".to_string(), "singbox".to_string())));
        assert!(pairs.contains(&("url".to_string(), "https://example.com/sub".to_string())));
        assert!(pairs.contains(&("flag".to_string(), "meta".to_string())));

        let surge = rewrite_auto_target_query("target=auto&url=x&ver=4", "Surge iOS/6.0")
            .expect("surge auto query should be rewritten");
        let surge_pairs: Vec<(String, String)> = url::form_urlencoded::parse(surge.as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(
            surge_pairs.iter().filter(|(key, _)| key == "target").count(),
            1
        );
        assert!(surge_pairs.contains(&("target".to_string(), "surge".to_string())));
        assert_eq!(
            surge_pairs.iter().filter(|(key, _)| key == "ver").count(),
            1
        );
        assert!(surge_pairs.contains(&("ver".to_string(), "5".to_string())));

        assert_eq!(
            rewrite_auto_target_query("target=clash&url=x", "FlClash/0.8.80"),
            None
        );
        assert_eq!(
            rewrite_auto_target_query("url=x", "FlClash/0.8.80"),
            None
        );
    }
}
