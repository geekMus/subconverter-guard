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

    if let Ok(parsed) = Url::parse(trimmed) {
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

    ids
}

fn push_unique(list: &mut Vec<String>, seen: &mut HashSet<String>, value: String) {
    if seen.insert(value.clone()) {
        list.push(value);
    }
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
}
