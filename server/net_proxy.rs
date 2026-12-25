use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, RwLock};

use reqwest::redirect::Policy;
use reqwest::{Client, ClientBuilder, Proxy};
use url::{Host, Url};

use crate::models::RuntimeSettings;

pub const MAX_PROXY_URL_CHARS: usize = 2048;
pub const MAX_PROXY_BYPASS_CHARS: usize = 4096;

/// A reqwest client wrapper that can be swapped at runtime (for example after
/// changing the global network proxy settings) without restarting the process.
#[derive(Clone)]
pub struct DynamicClient {
    inner: Arc<RwLock<Client>>,
}

impl DynamicClient {
    pub fn new(client: Client) -> Self {
        Self {
            inner: Arc::new(RwLock::new(client)),
        }
    }

    pub fn current(&self) -> Client {
        self.inner
            .read()
            .expect("http client rwlock poisoned")
            .clone()
    }

    pub fn replace(&self, client: Client) {
        if let Ok(mut guard) = self.inner.write() {
            *guard = client;
        }
    }
}

impl From<Client> for DynamicClient {
    fn from(client: Client) -> Self {
        Self::new(client)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BypassRule {
    All,
    Ip(IpAddr),
    Cidr(IpAddr, u8),
    Domain(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProxy {
    url: Url,
    bypass: Vec<BypassRule>,
}

impl ResolvedProxy {
    pub fn from_settings(settings: &RuntimeSettings) -> Result<Option<Self>, String> {
        if !settings.proxy_enabled {
            return Ok(None);
        }
        let (url, bypass) = normalize_proxy_settings(true, &settings.proxy_url, &settings.proxy_bypass)?;
        let parsed = Url::parse(&url).map_err(|_| "代理地址格式无效".to_string())?;
        let bypass = parse_bypass_rules(&bypass);
        Ok(Some(Self {
            url: parsed,
            bypass,
        }))
    }

    fn reqwest_proxy(&self) -> Proxy {
        let proxy_url = self.url.clone();
        let bypass = self.bypass.clone();
        Proxy::custom(move |target| {
            if should_bypass_proxy(target, &bypass) {
                None
            } else {
                Some(proxy_url.clone())
            }
        })
    }
}

/// Apply the configured global proxy (or explicitly disable environment/system
/// proxy discovery when disabled so the in-app switch stays authoritative).
pub fn apply_proxy(builder: ClientBuilder, proxy: Option<&ResolvedProxy>) -> ClientBuilder {
    match proxy {
        Some(proxy) => builder.proxy(proxy.reqwest_proxy()),
        None => builder.no_proxy(),
    }
}

pub fn build_http_client(proxy: Option<&ResolvedProxy>) -> Result<Client, String> {
    let builder = Client::builder()
        .redirect(Policy::none())
        .pool_max_idle_per_host(16);
    apply_proxy(builder, proxy)
        .build()
        .map_err(|err| format!("failed to build reqwest client: {err}"))
}

pub fn normalize_proxy_settings(
    enabled: bool,
    raw_url: &str,
    raw_bypass: &str,
) -> Result<(String, String), String> {
    let url = normalize_proxy_url(raw_url)?;
    if enabled && url.is_empty() {
        return Err("启用全局代理时请填写代理地址".into());
    }
    let bypass = normalize_proxy_bypass(raw_bypass)?;
    Ok((url, bypass))
}

pub fn normalize_proxy_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(String::new());
    }
    if raw.chars().count() > MAX_PROXY_URL_CHARS {
        return Err(format!("代理地址不能超过 {} 个字符", MAX_PROXY_URL_CHARS));
    }
    if raw.chars().any(|ch| ch.is_control()) {
        return Err("代理地址格式无效".into());
    }
    let url = Url::parse(raw).map_err(|_| "代理地址格式无效".to_string())?;
    let scheme = url.scheme().to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "socks5" | "socks5h") {
        return Err("代理地址仅支持 http、https、socks5 或 socks5h 协议".into());
    }
    if url.host_str().map(str::is_empty).unwrap_or(true) {
        return Err("代理地址缺少主机名".into());
    }
    if url.query().is_some() || url.fragment().is_some() || !matches!(url.path(), "" | "/") {
        return Err("代理地址不能包含路径、查询参数或片段".into());
    }
    Ok(url.to_string())
}

pub fn normalize_proxy_bypass(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(String::new());
    }
    if raw.chars().count() > MAX_PROXY_BYPASS_CHARS {
        return Err(format!(
            "不使用代理的地址不能超过 {} 个字符",
            MAX_PROXY_BYPASS_CHARS
        ));
    }
    if raw.chars().any(|ch| ch.is_control()) {
        return Err("不使用代理的地址包含无效字符".into());
    }
    let mut rules: Vec<BypassRule> = Vec::new();
    let mut normalized: Vec<String> = Vec::new();
    for token in raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let rule = parse_bypass_rule(token)
            .ok_or_else(|| format!("不使用代理的地址条目无效：{}", token))?;
        if rules.len() >= 256 {
            return Err("不使用代理的地址最多支持 256 个条目".into());
        }
        let display = token.to_lowercase();
        if !normalized.contains(&display) {
            normalized.push(display);
            rules.push(rule);
        }
    }
    Ok(normalized.join(", "))
}

pub fn redact_proxy_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(mut url) = Url::parse(trimmed) else {
        return trimmed.to_string();
    };
    if !url.username().is_empty() || url.password().is_some() {
        let _ = url.set_username("");
        let _ = url.set_password(None);
    }
    url.to_string()
}

fn parse_bypass_rules(raw: &str) -> Vec<BypassRule> {
    raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .filter_map(parse_bypass_rule)
        .collect()
}

fn parse_bypass_rule(token: &str) -> Option<BypassRule> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let lower = token.to_lowercase();
    if lower == "*" {
        return Some(BypassRule::All);
    }
    let candidate = lower
        .strip_prefix("*.")
        .or_else(|| lower.strip_prefix('.'))
        .unwrap_or(&lower);
    if candidate.is_empty() || candidate.contains('*') {
        return None;
    }
    let candidate = candidate.trim_end_matches('.');
    if candidate.is_empty() {
        return None;
    }
    if let Some((addr, prefix)) = candidate.split_once('/') {
        let ip: IpAddr = addr.parse().ok()?;
        let bits: u8 = prefix.parse().ok()?;
        let max = if ip.is_ipv4() { 32 } else { 128 };
        if bits > max {
            return None;
        }
        return Some(BypassRule::Cidr(ip, bits));
    }
    if let Ok(ip) = candidate.parse::<IpAddr>() {
        return Some(BypassRule::Ip(ip));
    }
    if candidate.len() > 253
        || !candidate
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_'))
    {
        return None;
    }
    Some(BypassRule::Domain(candidate.to_string()))
}

fn should_bypass_proxy(url: &Url, extra: &[BypassRule]) -> bool {
    if extra.iter().any(|rule| matches!(rule, BypassRule::All)) {
        return true;
    }
    match url.host() {
        Some(Host::Ipv4(v4)) => ip_bypasses(IpAddr::V4(v4), extra),
        Some(Host::Ipv6(v6)) => ip_bypasses(IpAddr::V6(v6), extra),
        Some(Host::Domain(domain)) => hostname_bypasses(domain, extra),
        None => false,
    }
}

fn ip_bypasses(ip: IpAddr, extra: &[BypassRule]) -> bool {
    if is_local_or_private_ip(ip) {
        return true;
    }
    extra.iter().any(|rule| match rule {
        BypassRule::Ip(value) => *value == ip,
        BypassRule::Cidr(net, bits) => ip_in_cidr(ip, *net, *bits),
        _ => false,
    })
}

fn hostname_bypasses(domain: &str, extra: &[BypassRule]) -> bool {
    let host = domain.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "host.docker.internal"
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || !host.contains('.')
    {
        return true;
    }
    extra.iter().any(|rule| match rule {
        BypassRule::Domain(value) => host_matches_domain(&host, value),
        _ => false,
    })
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

fn ip_in_cidr(ip: IpAddr, net: IpAddr, bits: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(ip), IpAddr::V4(net)) => {
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits as u32) };
            (u32::from(ip) & mask) == (u32::from(net) & mask)
        }
        (IpAddr::V6(ip), IpAddr::V6(net)) => {
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits as u32) };
            (u128::from(ip) & mask) == (u128::from(net) & mask)
        }
        _ => false,
    }
}

fn is_local_or_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_local_or_private_v4(v4),
        IpAddr::V6(v6) => is_local_or_private_v6(v6),
    }
}

fn is_local_or_private_v4(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || octets[0] == 0
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 198 && (18..=19).contains(&octets[1]))
}

fn is_local_or_private_v6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() {
        return true;
    }
    let segments = v6.segments();
    if (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80 {
        return true;
    }
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_local_or_private_v4(v4);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn normalize_proxy_settings_validates_scheme_and_requires_url_when_enabled() {
        let (url, bypass) = normalize_proxy_settings(
            true,
            "  http://127.0.0.1:7890  ",
            "example.com, .internal 192.168.1.0/24",
        )
        .expect("valid proxy");
        assert!(url.starts_with("http://127.0.0.1:7890"));
        assert_eq!(bypass, "example.com, .internal, 192.168.1.0/24");

        assert!(normalize_proxy_settings(true, "", "").is_err());
        assert!(normalize_proxy_settings(false, "", "").is_ok());
        assert!(normalize_proxy_settings(true, "socks5h://127.0.0.1:1080", "").is_ok());
        assert!(normalize_proxy_settings(true, "ftp://127.0.0.1:21", "").is_err());
        assert!(normalize_proxy_settings(true, "http://127.0.0.1:7890/path", "").is_err());
        assert!(normalize_proxy_settings(true, "http://127.0.0.1:7890?x=1", "").is_err());
        assert!(normalize_proxy_settings(true, "http://", "").is_err());
        assert!(normalize_proxy_settings(true, "http://127.0.0.1:7890", "bad host!").is_err());
        assert!(normalize_proxy_bypass("*.example.com").expect("wildcard").contains("*.example.com"));
    }

    #[test]
    fn proxy_bypass_handles_local_private_domains_and_cidr() {
        let rules = parse_bypass_rules("example.com, .foo.test, 203.0.113.0/24, *");
        assert!(should_bypass_proxy(&Url::parse("http://localhost:8080/").unwrap(), &[]));
        assert!(should_bypass_proxy(&Url::parse("http://127.0.0.1:8080/").unwrap(), &[]));
        assert!(should_bypass_proxy(&Url::parse("http://192.168.1.10/").unwrap(), &[]));
        assert!(should_bypass_proxy(&Url::parse("http://subconverter:8080/").unwrap(), &[]));
        assert!(should_bypass_proxy(&Url::parse("http://host.docker.internal:8080/").unwrap(), &[]));
        assert!(!should_bypass_proxy(&Url::parse("https://example.net/").unwrap(), &[]));

        let no_all = parse_bypass_rules("example.com, .foo.test, 203.0.113.0/24");
        assert!(should_bypass_proxy(&Url::parse("https://example.com/").unwrap(), &no_all));
        assert!(should_bypass_proxy(&Url::parse("https://api.example.com/").unwrap(), &no_all));
        assert!(!should_bypass_proxy(&Url::parse("https://notexample.com/").unwrap(), &no_all));
        assert!(should_bypass_proxy(&Url::parse("https://sub.foo.test/").unwrap(), &no_all));
        assert!(should_bypass_proxy(&Url::parse("http://203.0.113.5/").unwrap(), &no_all));
        assert!(!should_bypass_proxy(&Url::parse("http://203.0.114.5/").unwrap(), &no_all));
        let _ = rules;
    }

    #[test]
    fn redact_proxy_credentials_strips_userinfo() {
        let raw = format!(
            "http://user:{}@127.0.0.1:7890",
            String::from_utf8(vec![112, 119]).unwrap()
        );
        assert_eq!(redact_proxy_credentials(&raw), "http://127.0.0.1:7890/");
        assert_eq!(
            redact_proxy_credentials("http://127.0.0.1:7890"),
            "http://127.0.0.1:7890/"
        );
        assert_eq!(redact_proxy_credentials(""), "");
    }

    #[tokio::test]
    async fn proxy_client_routes_non_local_requests_through_proxy() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let proxy_task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 512];
            loop {
                let read = stream.read(&mut chunk).await.unwrap();
                if read == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..read]);
                if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&buf).to_string();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
            request
        });
        let proxy = ResolvedProxy {
            url: Url::parse(&format!("http://{proxy_addr}/")).unwrap(),
            bypass: Vec::new(),
        };
        let client = build_http_client(Some(&proxy)).unwrap();
        let response = client
            .get("http://proxy-target.test/hello")
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.text().await.unwrap(), "ok");
        let request = proxy_task.await.unwrap();
        let first_line = request.lines().next().unwrap_or("");
        assert!(
            first_line.starts_with("GET http://proxy-target.test/hello"),
            "unexpected proxy request line: {first_line}"
        );
    }

    #[tokio::test]
    async fn proxy_client_keeps_local_requests_direct() {
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_addr = origin.local_addr().unwrap();
        let origin_task = tokio::spawn(async move {
            let (mut stream, _) = origin.accept().await.unwrap();
            let mut buf = [0_u8; 1024];
            let _ = stream.read(&mut buf).await;
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nlocal")
                .await
                .unwrap();
        });
        let proxy = ResolvedProxy {
            url: Url::parse("http://127.0.0.1:9/").unwrap(),
            bypass: Vec::new(),
        };
        let client = build_http_client(Some(&proxy)).unwrap();
        let response = client
            .get(format!("http://{origin_addr}/"))
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.text().await.unwrap(), "local");
        origin_task.await.unwrap();
    }
}
