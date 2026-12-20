use std::collections::HashSet;
use std::net::IpAddr;
use std::str::FromStr;

use axum::http::HeaderMap;
use ipnet::IpNet;

pub fn normalize_ip(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(addr) = IpAddr::from_str(trimmed) {
        return match addr {
            IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    v4.to_string()
                } else {
                    v6.to_string()
                }
            }
            IpAddr::V4(v4) => v4.to_string(),
        };
    }
    trimmed.to_lowercase()
}

pub fn parse_ip(raw: &str) -> Option<IpAddr> {
    let normalized = normalize_ip(raw);
    IpAddr::from_str(&normalized).ok()
}

pub fn is_valid_ip(raw: &str) -> bool {
    parse_ip(raw).is_some()
}

pub fn is_valid_cidr(raw: &str) -> bool {
    raw.trim().parse::<IpNet>().is_ok()
}

pub fn match_cidr(ip_raw: &str, cidr_raw: &str) -> bool {
    let Some(ip) = parse_ip(ip_raw) else {
        return false;
    };
    let Ok(net) = cidr_raw.trim().parse::<IpNet>() else {
        return false;
    };
    net.contains(&ip)
}

/// Parse a comma/whitespace separated list of trusted proxy IPs and CIDRs.
pub fn parse_trusted_proxies(raw: &str) -> Result<Vec<String>, String> {
    if raw.chars().count() > 2048 {
        return Err("可信代理列表过长（最多 2048 个字符）".into());
    }
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for token in raw
        .split(|c: char| c == ',' || c == '\n' || c == '\r' || c == '\t' || c == ' ')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if out.len() >= 64 {
            return Err("可信代理列表最多 64 项".into());
        }
        let normalized = if token.contains('/') {
            if !is_valid_cidr(token) {
                return Err(format!("可信代理网段格式不正确：{token}"));
            }
            token.to_lowercase()
        } else {
            if !is_valid_ip(token) {
                return Err(format!("可信代理 IP 格式不正确：{token}"));
            }
            normalize_ip(token)
        };
        if seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }
    Ok(out)
}

pub fn is_ip_in_list(ip_raw: &str, list: &[String]) -> bool {
    let Some(ip) = parse_ip(ip_raw) else {
        return false;
    };
    for entry in list {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('/') {
            if let Ok(net) = trimmed.parse::<IpNet>()
                && net.contains(&ip)
            {
                return true;
            }
        } else if let Some(other) = parse_ip(trimmed)
            && other == ip
        {
            return true;
        }
    }
    false
}

pub fn resolve_client_ip(
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    trust_proxy: bool,
    trusted_proxies: &[String],
) -> String {
    let peer_str = peer_ip
        .map(|a| normalize_ip(&a.to_string()))
        .unwrap_or_else(|| "unknown".to_string());

    if !trust_proxy || peer_str == "unknown" {
        return peer_str;
    }
    if trusted_proxies.is_empty() || !is_ip_in_list(&peer_str, trusted_proxies) {
        return peer_str;
    }

    // Reverse proxies such as Nginx always overwrite X-Real-IP with $remote_addr
    // (after real_ip restoration), so prefer it over client-forwardable headers.
    if let Some(real_ip) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let norm = normalize_ip(real_ip);
        if is_valid_ip(&norm) {
            return norm;
        }
    }

    if let Some(cf) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()) {
        let norm = normalize_ip(cf);
        if is_valid_ip(&norm) {
            return norm;
        }
    }

    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        let chain: Vec<String> = xff
            .split(',')
            .map(normalize_ip)
            .filter(|s| is_valid_ip(s))
            .collect();
        for candidate in chain.iter().rev() {
            if !is_ip_in_list(candidate, trusted_proxies) {
                return candidate.clone();
            }
        }
        if let Some(first) = chain.first() {
            return first.clone();
        }
    }

    peer_str
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn normalizes_and_matches_cidr() {
        assert_eq!(normalize_ip("::ffff:192.168.1.10"), "192.168.1.10");
        assert!(is_valid_ip("1.2.3.4"));
        assert!(is_valid_ip("2001:db8::1"));
        assert!(is_valid_cidr("10.0.0.0/8"));
        assert!(!is_valid_cidr("10.0.0.0/33"));
        assert!(match_cidr("192.168.1.42", "192.168.1.0/24"));
        assert!(!match_cidr("192.168.2.1", "192.168.1.0/24"));
        assert!(match_cidr("2001:db8::abcd", "2001:db8::/32"));
    }

    #[test]
    fn parses_trusted_proxy_lists() {
        let list = parse_trusted_proxies("127.0.0.1, ::1, 10.0.0.0/8,172.16.0.0/12 192.168.0.0/16,127.0.0.1").unwrap();
        assert_eq!(
            list,
            vec!["127.0.0.1", "::1", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"]
        );
        assert!(parse_trusted_proxies("not-an-ip").is_err());
        assert!(parse_trusted_proxies("10.0.0.0/33").is_err());
        assert!(parse_trusted_proxies("").unwrap().is_empty());
    }

    #[test]
    fn resolves_client_ip_safely() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("1.1.1.1, 203.0.113.9, 10.0.0.5"),
        );
        let trusted = vec!["10.0.0.0/8".to_string()];

        assert_eq!(
            resolve_client_ip(&headers, Some("198.51.100.1".parse().unwrap()), false, &trusted),
            "198.51.100.1"
        );
        assert_eq!(
            resolve_client_ip(&headers, Some("8.8.8.8".parse().unwrap()), true, &trusted),
            "8.8.8.8"
        );
        assert_eq!(
            resolve_client_ip(&headers, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "203.0.113.9"
        );
        assert_eq!(
            resolve_client_ip(&headers, Some("10.0.0.2".parse().unwrap()), true, &[]),
            "10.0.0.2"
        );

        headers.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.7"));
        assert_eq!(
            resolve_client_ip(&headers, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "198.51.100.7"
        );

        // Nginx overwrites X-Real-IP with the restored peer address; it must win
        // over a client-supplied CF-Connecting-IP / X-Forwarded-For.
        headers.insert("x-real-ip", HeaderValue::from_static("203.0.113.42"));
        assert_eq!(
            resolve_client_ip(&headers, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "203.0.113.42"
        );
    }
}
