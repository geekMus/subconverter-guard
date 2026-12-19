use std::collections::HashSet;
use std::sync::OnceLock;

use percent_encoding::percent_decode_str;
use regex::Regex;
use url::Url;

use crate::models::SubscriptionUserInfo;

#[derive(Debug, Clone)]
pub struct ParsedSubRequest {
    pub path: String,
    pub query_raw: String,
    pub target: String,
    pub config_url: String,
    pub sub_urls: Vec<String>,
    pub sub_domains: Vec<String>,
    pub sub_ids: Vec<String>,
}

fn short_path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)/(?:s|sub|subscribe|link|profile)/([A-Za-z0-9_-]{4,64})/?$")
            .expect("valid static regex")
    })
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

pub fn compile_sub_id_regex(pattern: &str) -> Option<Regex> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return None;
    }
    Regex::new(trimmed).ok()
}

fn extract_hostname(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    parsed.host_str().map(|h| h.to_lowercase())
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
    let lower = segment.to_ascii_lowercase();
    if COMMON_ROUTE_SEGMENTS.contains(&lower.as_str()) {
        return true;
    }
    let parts: Vec<&str> = lower
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .collect();
    parts.len() > 1
        && parts.iter().all(|part| {
            COMMON_ROUTE_SEGMENTS.contains(part)
                || part.chars().all(|c| c.is_ascii_digit())
                || (part.len() > 1
                    && part.starts_with('v')
                    && part[1..].chars().all(|c| c.is_ascii_digit()))
        })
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
/// 不依赖订阅地址的前缀或参数名：十六进制串、UUID、以及长度足够的混合字符随机串都会被识别，
/// 同时排除 `api/v1/client/subscribe` 这类常见路由词，避免误判。
fn looks_like_token(value: &str) -> bool {
    let trimmed = value.trim();
    let len = trimmed.len();
    if !(12..=128).contains(&len) {
        return false;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return false;
    }
    if is_route_like_segment(trimmed) {
        return false;
    }
    if trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return len >= 16;
    }
    if has_uuid_shape(trimmed) {
        return true;
    }
    let has_lower = trimmed.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = trimmed.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
    let has_symbol = trimmed.contains(['_', '-']);
    let unique = trimmed.chars().collect::<HashSet<_>>().len();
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
        let decoded = percent_decode_str(raw)
            .decode_utf8()
            .map(|value| value.into_owned())
            .unwrap_or_else(|_| raw.to_string());
        if looks_like_token(&decoded) {
            candidate = Some(decoded);
        }
    }
    candidate
}

fn extract_auto_query_token(parsed: &Url) -> Option<String> {
    parsed.query_pairs().find_map(|(key, value)| {
        let lower = key.to_ascii_lowercase();
        if NON_ID_QUERY_KEYS.contains(&lower.as_str()) {
            return None;
        }
        let val = value.trim();
        looks_like_token(val).then(|| val.to_string())
    })
}

fn extract_ids_from_url(
    raw_url: &str,
    sub_id_params: &HashSet<String>,
    custom_regex: Option<&Regex>,
) -> Vec<String> {
    let mut ids = Vec::new();
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return ids;
    }

    let parsed = Url::parse(trimmed).ok();
    if let Some(parsed) = &parsed {
        for (k, v) in parsed.query_pairs() {
            if sub_id_params.contains(&k.to_lowercase()) {
                let val = v.trim();
                if !val.is_empty() {
                    ids.push(val.to_string());
                }
            }
        }
        if let Some(cap) = short_path_regex().captures(parsed.path())
            && let Some(m) = cap.get(1)
        {
            ids.push(m.as_str().to_string());
        }
    }

    if let Some(re) = custom_regex
        && let Some(caps) = re.captures(trimmed)
        && let Some(m) = caps.get(1).or_else(|| caps.get(0))
    {
        let val = m.as_str().trim();
        if !val.is_empty() {
            ids.push(val.to_string());
        }
    }

    // 配置参数、常见短链路径和自定义正则都没命中时，退回到通用令牌分析：
    // 例如 https://cdn.heiying.xyz/heiying/<32位令牌>、任意前缀的 UUID/随机串路径，
    // 或未列入参数名但值本身是长随机串的查询参数。
    if ids.is_empty()
        && let Some(parsed) = &parsed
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

fn is_subscription_link_line(line: &str) -> bool {
    let lower = line.trim_start().to_ascii_lowercase();
    [
        "vmess://",
        "vless://",
        "trojan://",
        "ss://",
        "ssr://",
        "hysteria://",
        "hysteria2://",
        "hy2://",
        "tuic://",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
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

fn decode_base64_loose(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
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
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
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
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        return false;
    }
    for line in trimmed.lines() {
        let lower_line = line.trim_start().to_ascii_lowercase();
        if lower_line.starts_with("proxies:")
            || lower_line.starts_with("proxy-groups:")
            || lower_line.starts_with("proxy-providers:")
            || lower_line.starts_with("rule-providers:")
            || lower_line.starts_with("[proxy]")
            || lower_line.starts_with("[proxy group]")
            || lower_line.starts_with("[server_local]")
            || lower_line.starts_with("[policy]")
            || lower_line.starts_with("#!managed-config")
            || is_subscription_link_line(line)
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
        && let Some(decoded) = decode_base64_loose(trimmed)
    {
        let decoded_sample_len = decoded.len().min(8192);
        let decoded_text = String::from_utf8_lossy(&decoded[..decoded_sample_len]);
        if text_contains_subscription_link(&decoded_text) {
            return true;
        }
    }
    false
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

pub fn parse_subscription_request(
    path: &str,
    query_raw: &str,
    sub_id_params_list: &[String],
    sub_id_regex_str: &str,
) -> ParsedSubRequest {
    let sub_id_params: HashSet<String> = sub_id_params_list
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let custom_regex = compile_sub_id_regex(sub_id_regex_str);

    let mut target = String::new();
    let mut config_url = String::new();
    let mut sub_urls = Vec::new();
    let mut sub_domains = Vec::new();
    let mut domain_seen = HashSet::new();
    let mut sub_ids = Vec::new();
    let mut id_seen = HashSet::new();

    for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        let lower_key = key.to_lowercase();
        let val = value.trim();

        match lower_key.as_str() {
            "target" if target.is_empty() => target = val.to_lowercase(),
            "config" if config_url.is_empty() => config_url = safe_decode(val),
            "url" => {
                let decoded = safe_decode(val);
                for part in decoded.split('|').map(str::trim).filter(|s| !s.is_empty()) {
                    sub_urls.push(part.to_string());
                    if let Some(host) = extract_hostname(part) {
                        push_unique(&mut sub_domains, &mut domain_seen, host);
                    }
                    for id in extract_ids_from_url(part, &sub_id_params, custom_regex.as_ref()) {
                        push_unique(&mut sub_ids, &mut id_seen, id);
                    }
                }
            }
            _ => {
                if path == "/getprofile" && lower_key == "name" && !val.is_empty() {
                    push_unique(&mut sub_ids, &mut id_seen, val.to_string());
                }
                if sub_id_params.contains(&lower_key) && !val.is_empty() {
                    push_unique(&mut sub_ids, &mut id_seen, val.to_string());
                }
            }
        }
    }

    if sub_ids.is_empty() {
        for (key, value) in url::form_urlencoded::parse(query_raw.as_bytes()) {
            let lower_key = key.to_lowercase();
            if NON_ID_QUERY_KEYS.contains(&lower_key.as_str()) || lower_key == "name" {
                continue;
            }
            let val = value.trim();
            if looks_like_token(val) {
                push_unique(&mut sub_ids, &mut id_seen, val.to_string());
                break;
            }
        }
    }

    ParsedSubRequest {
        path: path.to_string(),
        query_raw: query_raw.to_string(),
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
        match k.trim().to_lowercase().as_str() {
            "upload" => {
                info.upload = Some(num);
                found = true;
            }
            "download" => {
                info.download = Some(num);
                found = true;
            }
            "total" => {
                info.total = Some(num);
                found = true;
            }
            "expire" => {
                info.expire = Some(num);
                found = true;
            }
            _ => {}
        }
    }

    found.then_some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_url_and_ids() {
        let params = vec![
            "id".to_string(),
            "sub_id".to_string(),
            "token".to_string(),
        ];
        let query = "target=clash&url=https%3A%2F%2Fsub-a.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dtok_alpha123%7Chttps%3A%2F%2Fsub-b.example.org%2Fs%2FmyShortId9&config=https%3A%2F%2Fcfg.example.net%2Frule.ini";
        let parsed = parse_subscription_request("/sub", query, &params, "");

        assert_eq!(parsed.target, "clash");
        assert_eq!(parsed.config_url, "https://cfg.example.net/rule.ini");
        assert_eq!(parsed.sub_urls.len(), 2);
        assert_eq!(parsed.sub_domains, vec!["sub-a.example.com", "sub-b.example.org"]);
        assert_eq!(parsed.sub_ids, vec!["tok_alpha123", "myShortId9"]);
    }

    #[test]
    fn parses_profile_and_custom_regex() {
        let params = vec!["token".to_string()];
        let p = parse_subscription_request("/getprofile", "name=vip_01&token=sec99", &params, "");
        assert!(p.sub_ids.contains(&"vip_01".to_string()));
        assert!(p.sub_ids.contains(&"sec99".to_string()));

        let c = parse_subscription_request(
            "/sub",
            "target=singbox&url=https%3A%2F%2Fnode.test%2Ffeed%2Fcustom-42",
            &params,
            r"/feed/([a-z0-9-]+)",
        );
        assert!(c.sub_ids.contains(&"custom-42".to_string()));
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
        let params = vec!["token".to_string()];

        // 非预设前缀的 32 位十六进制路径令牌（例如 https://cdn.heiying.xyz/heiying/<令牌>）
        let p = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fcdn.heiying.xyz%2Fheiying%2Ff400c54473c8beec7f01289f70307269",
            &params,
            "",
        );
        assert_eq!(p.sub_domains, vec!["cdn.heiying.xyz"]);
        assert_eq!(p.sub_ids, vec!["f400c54473c8beec7f01289f70307269"]);

        // 路径后还有格式片段时仍能识别令牌
        let trailing = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fcdn.example.com%2Ftenant%2Ff400c54473c8beec7f01289f70307269%2Fclash",
            &params,
            "",
        );
        assert_eq!(trailing.sub_ids, vec!["f400c54473c8beec7f01289f70307269"]);

        // 任意路径中的 UUID
        let uuid = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fu%2F550e8400-e29b-41d4-a716-446655440000",
            &params,
            "",
        );
        assert_eq!(uuid.sub_ids, vec!["550e8400-e29b-41d4-a716-446655440000"]);

        // 未配置的参数名，但值是长随机串
        let query = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fapi.example.com%2Ffeed%3Fauth%3D9f86d081884c7d659a2feaa0c55ad015",
            &params,
            "",
        );
        assert_eq!(query.sub_ids, vec!["9f86d081884c7d659a2feaa0c55ad015"]);

        // 顶层请求中未配置的参数名，值为长随机串
        let top_level = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fapi.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe&auth=9f86d081884c7d659a2feaa0c55ad015",
            &params,
            "",
        );
        assert_eq!(top_level.sub_ids, vec!["9f86d081884c7d659a2feaa0c55ad015"]);

        // 常见路由词与格式参数不会被误识别为订阅 ID
        let route = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fapi.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Fflag%3Dclash",
            &params,
            "",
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
}
