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

#[cfg_attr(not(test), allow(dead_code))]
fn canonical_ip_addr(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
        v4 => v4,
    }
}

fn parse_ip_candidate(raw: &str) -> Option<IpAddr> {
    let trimmed = raw.trim().trim_start_matches('[').trim_end_matches(']');
    IpAddr::from_str(trimmed).ok()
}

#[derive(Debug, Clone)]
enum TrustedProxyEntry {
    Ip(IpAddr),
    Cidr(IpNet),
}

/// 预解析的可信代理列表：设置变更时解析一次，请求热路径只做数值比较。
#[derive(Debug, Clone, Default)]
pub struct TrustedProxySet {
    entries: Vec<TrustedProxyEntry>,
}

impl TrustedProxySet {
    pub fn from_strings(list: &[String]) -> Self {
        let mut entries = Vec::with_capacity(list.len());
        for raw in list {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.contains('/') {
                if let Ok(net) = trimmed.parse::<IpNet>() {
                    entries.push(TrustedProxyEntry::Cidr(net));
                }
            } else if let Some(addr) = parse_ip_candidate(trimmed) {
                entries.push(TrustedProxyEntry::Ip(canonical_ip_addr(addr)));
            }
        }
        Self { entries }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let list = parse_trusted_proxies(raw)?;
        Ok(Self::from_strings(&list))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = canonical_ip_addr(ip);
        self.entries.iter().any(|entry| match entry {
            TrustedProxyEntry::Ip(candidate) => *candidate == ip,
            TrustedProxyEntry::Cidr(net) => net.contains(&ip),
        })
    }
}

#[cfg_attr(not(test), allow(dead_code))]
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
        .split([',', '\n', '\r', '\t', ' '])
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


pub fn resolve_client_ip_with_set(
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    trust_proxy: bool,
    trusted_proxies: &TrustedProxySet,
) -> String {
    let Some(peer) = peer_ip else {
        return "unknown".to_string();
    };
    let peer_canonical = canonical_ip_addr(peer);
    let peer_str = peer_canonical.to_string();
    if !trust_proxy || trusted_proxies.is_empty() || !trusted_proxies.contains(peer_canonical) {
        return peer_str;
    }

    // Walk all X-Forwarded-For header values right-to-left past trusted proxies.
    let mut xff_chain: Vec<IpAddr> = Vec::new();
    for header_val in headers.get_all("x-forwarded-for") {
        if let Ok(xff) = header_val.to_str() {
            for part in xff.split(',') {
                if let Some(addr) = parse_ip_candidate(part).map(canonical_ip_addr) {
                    xff_chain.push(addr);
                }
            }
        }
    }
    if !xff_chain.is_empty() {
        for candidate in xff_chain.iter().rev() {
            if !trusted_proxies.contains(*candidate) {
                return candidate.to_string();
            }
        }
        if let Some(first) = xff_chain.first() {
            return first.to_string();
        }
    }

    // Fall back to X-Real-IP / CF-Connecting-IP only when X-Forwarded-For is absent.
    if let Some(real_ip) = headers.get("x-real-ip").and_then(|v| v.to_str().ok())
        && let Some(addr) = parse_ip_candidate(real_ip)
    {
        return canonical_ip_addr(addr).to_string();
    }

    if let Some(cf) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok())
        && let Some(addr) = parse_ip_candidate(cf)
    {
        return canonical_ip_addr(addr).to_string();
    }

    peer_str
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn resolve_client_ip(
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    trust_proxy: bool,
    trusted_proxies: &[String],
) -> String {
    let set = TrustedProxySet::from_strings(trusted_proxies);
    resolve_client_ip_with_set(headers, peer_ip, trust_proxy, &set)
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

        // Forged CF-Connecting-IP / X-Real-IP must NOT override X-Forwarded-For from a trusted proxy.
        headers.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.7"));
        headers.insert("x-real-ip", HeaderValue::from_static("203.0.113.42"));
        assert_eq!(
            resolve_client_ip(&headers, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "203.0.113.9"
        );

        // Multiple X-Forwarded-For header lines must be joined in order.
        let mut multi_xff = HeaderMap::new();
        multi_xff.append("x-forwarded-for", HeaderValue::from_static("198.51.100.7"));
        multi_xff.append("x-forwarded-for", HeaderValue::from_static("203.0.113.55, 10.0.0.5"));
        assert_eq!(
            resolve_client_ip(&multi_xff, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "203.0.113.55"
        );

        // Fall back to X-Real-IP / CF-Connecting-IP when X-Forwarded-For is absent.
        let mut fallback = HeaderMap::new();
        fallback.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.7"));
        assert_eq!(
            resolve_client_ip(&fallback, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "198.51.100.7"
        );
        fallback.insert("x-real-ip", HeaderValue::from_static("203.0.113.42"));
        assert_eq!(
            resolve_client_ip(&fallback, Some("10.0.0.2".parse().unwrap()), true, &trusted),
            "203.0.113.42"
        );
    }
}
