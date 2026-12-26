use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder};
use url::{Host, Url};

pub const DEFAULT_MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundPolicy {
    PublicOnly,
    AllowPrivate,
}

impl OutboundPolicy {
    pub fn from_allow_private(allow_private: bool) -> Self {
        if allow_private {
            Self::AllowPrivate
        } else {
            Self::PublicOnly
        }
    }

    pub fn allows_private(self) -> bool {
        matches!(self, Self::AllowPrivate)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundError {
    InvalidUrl,
    UnsupportedScheme,
    MissingHost,
    BlockedMetadata,
    BlockedPrivate,
    ResolvedBlocked,
    ResolveFailed,
}

impl OutboundError {
    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidUrl => "目标地址格式无效",
            Self::UnsupportedScheme => "仅支持 http 或 https 协议",
            Self::MissingHost => "目标地址缺少主机名",
            Self::BlockedMetadata => "目标地址指向受保护的元数据服务",
            Self::BlockedPrivate => "目标地址指向本地、内网或其他受保护网络",
            Self::ResolvedBlocked => "目标主机解析到了本地、内网或其他受保护地址",
            Self::ResolveFailed => "目标主机解析失败",
        }
    }
}

impl fmt::Display for OutboundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for OutboundError {}

fn is_shared_cgnat(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

fn is_benchmarking(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 198 && (18..=19).contains(&octets[1])
}

/// Clash 系列本地代理为域名合成的 fake-IP 地址段：IPv4 198.18.0.0/15（Clash /
/// Surge 默认）与 IPv6 fdfe:dcba:9876::/48（mihomo 默认）。这些地址只在本机代理栈
/// 内有效，真实目标由代理按域名转发，不能当成本地或内网目的地拦截。该判断只用于
/// 域名的解析结果，URL 中直接书写的地址仍按受保护地址处理。
pub(crate) fn is_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_benchmarking(v4),
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            segments[0] == 0xfdfe && segments[1] == 0xdcba && segments[2] == 0x9876
        }
    }
}

fn is_reserved_v4(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 0
        || octets[0] >= 240
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
        || is_benchmarking(v4)
}

fn is_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4 == Ipv4Addr::new(169, 254, 169, 254) || v4 == Ipv4Addr::new(100, 100, 100, 200)
        }
        IpAddr::V6(v6) => v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254),
    }
}

fn ip_is_allowed(ip: IpAddr, policy: OutboundPolicy) -> bool {
    if is_metadata_ip(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => ipv4_is_allowed(v4, policy),
        IpAddr::V6(v6) => ipv6_is_allowed(v6, policy),
    }
}

fn ipv4_is_allowed(v4: Ipv4Addr, policy: OutboundPolicy) -> bool {
    if is_metadata_ip(IpAddr::V4(v4)) {
        return false;
    }
    if v4.is_link_local()
        || v4.is_multicast()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || is_reserved_v4(v4)
    {
        return false;
    }
    if v4.is_loopback() || v4.is_private() || is_shared_cgnat(v4) {
        return policy.allows_private();
    }
    !v4.is_documentation()
}

fn ipv6_is_allowed(v6: Ipv6Addr, policy: OutboundPolicy) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return ipv4_is_allowed(mapped, policy);
    }
    let segments = v6.segments();
    if v6.is_unspecified()
        || v6.is_multicast()
        || (segments[0] == 0x2001 && segments[1] == 0x0db8)
        || segments[0] == 0x2002
    {
        return false;
    }
    if v6.is_loopback() || v6.is_unique_local() {
        return policy.allows_private();
    }
    if v6.is_unicast_link_local() {
        return false;
    }
    (segments[0] & 0xe000) == 0x2000
}

fn normalize_host(raw: &str) -> String {
    raw.trim_end_matches('.').to_ascii_lowercase()
}

fn host_is_always_blocked(lower: &str) -> bool {
    matches!(
        lower,
        "metadata.google.internal"
            | "metadata.goog"
            | "metadata"
            | "instance-data"
            | "instance-data.ec2.internal"
            | "metadata.azure.internal"
    )
}

fn host_is_local_name(lower: &str) -> bool {
    lower == "localhost"
        || lower == "localhost.localdomain"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || !lower.contains('.')
}

pub fn validate_url_syntax(url: &Url, policy: OutboundPolicy) -> Result<(), OutboundError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(OutboundError::UnsupportedScheme);
    }
    let host = url.host().ok_or(OutboundError::MissingHost)?;
    match host {
        Host::Ipv4(v4) => {
            if is_metadata_ip(IpAddr::V4(v4)) {
                return Err(OutboundError::BlockedMetadata);
            }
            if ipv4_is_allowed(v4, policy) {
                Ok(())
            } else {
                Err(OutboundError::BlockedPrivate)
            }
        }
        Host::Ipv6(v6) => {
            if is_metadata_ip(IpAddr::V6(v6)) {
                return Err(OutboundError::BlockedMetadata);
            }
            if ipv6_is_allowed(v6, policy) {
                Ok(())
            } else {
                Err(OutboundError::BlockedPrivate)
            }
        }
        Host::Domain(domain) => {
            let lower = normalize_host(domain);
            if lower.is_empty() {
                return Err(OutboundError::MissingHost);
            }
            if host_is_always_blocked(&lower) {
                return Err(OutboundError::BlockedMetadata);
            }
            if !policy.allows_private() && host_is_local_name(&lower) {
                return Err(OutboundError::BlockedPrivate);
            }
            Ok(())
        }
    }
}

pub fn parse_and_validate_url(
    raw: &str,
    policy: OutboundPolicy,
) -> Result<Url, OutboundError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(OutboundError::InvalidUrl);
    }
    let url = Url::parse(trimmed).map_err(|_| OutboundError::InvalidUrl)?;
    validate_url_syntax(&url, policy)?;
    Ok(url)
}

pub fn is_direct_link_scheme(source: &str) -> bool {
    let lower = source.trim_start().to_ascii_lowercase();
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
        "anytls://",
        "socks://",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

pub fn validate_forward_targets(
    sub_urls: &[String],
    config_url: &str,
    policy: OutboundPolicy,
) -> Result<(), OutboundError> {
    for raw in sub_urls {
        let trimmed = raw.trim();
        let trimmed = if let Some(rest) = trimmed.strip_prefix("tag:")
            && let Some((_, inner)) = rest.split_once(',')
        {
            inner.trim()
        } else {
            trimmed
        };
        if trimmed.is_empty()
            || is_direct_link_scheme(trimmed)
            || trimmed.to_ascii_lowercase().starts_with("data:")
        {
            continue;
        }
        parse_and_validate_url(trimmed, policy)?;
    }
    if !config_url.trim().is_empty() {
        parse_and_validate_url(config_url, policy)?;
    }
    Ok(())
}

async fn resolve_host_ips(
    host: &str,
    policy: OutboundPolicy,
) -> Result<Vec<IpAddr>, OutboundError> {
    let trimmed = host.trim_matches(['[', ']']);
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        if is_metadata_ip(ip) {
            return Err(OutboundError::BlockedMetadata);
        }
        if !ip_is_allowed(ip, policy) {
            return Err(OutboundError::BlockedPrivate);
        }
        return Ok(vec![ip]);
    }
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host((trimmed, 0))
        .await
        .map_err(|_| OutboundError::ResolveFailed)?
        .collect();
    if resolved.is_empty() {
        return Err(OutboundError::ResolveFailed);
    }
    resolve_domain_ips(resolved.into_iter().map(|addr| addr.ip()), policy)
}

/// 校验域名解析结果。fake-IP 合成地址保留给连接层，由本地代理按域名转发；
/// 同一响应里只要出现真实的受保护地址仍然拒绝，避免 DNS 同时返回内网地址绕过防护。
fn resolve_domain_ips(
    resolved: impl IntoIterator<Item = IpAddr>,
    policy: OutboundPolicy,
) -> Result<Vec<IpAddr>, OutboundError> {
    let mut ips: Vec<IpAddr> = Vec::new();
    for ip in resolved {
        if !is_fake_ip(ip) && !ip_is_allowed(ip, policy) {
            return Err(OutboundError::ResolvedBlocked);
        }
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    if ips.is_empty() {
        return Err(OutboundError::ResolveFailed);
    }
    Ok(ips)
}

struct SafeResolver {
    policy: OutboundPolicy,
}

impl Resolve for SafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let policy = self.policy;
        Box::pin(async move {
            let ips = resolve_host_ips(&host, policy)
                .await
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?;
            let addrs = ips.into_iter().map(|ip| SocketAddr::new(ip, 0));
            let boxed: Addrs = Box::new(addrs);
            Ok(boxed)
        })
    }
}

fn redirect_policy(policy: OutboundPolicy) -> Policy {
    Policy::custom(move |attempt| {
        if attempt.previous().len() > DEFAULT_MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        match validate_url_syntax(attempt.url(), policy) {
            Ok(()) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    })
}

fn build_outbound_proxy_client(
    policy: OutboundPolicy,
    proxy: Option<&crate::net_proxy::ResolvedProxy>,
) -> Result<Option<Client>, String> {
    let Some(proxy) = proxy else {
        return Ok(None);
    };
    let builder = Client::builder()
        .redirect(redirect_policy(policy))
        .dns_resolver(Arc::new(SafeResolver { policy }))
        .pool_max_idle_per_host(8);
    let client = crate::net_proxy::apply_proxy(builder, Some(proxy))
        .build()
        .map_err(|err| format!("failed to build outbound proxy HTTP client: {err}"))?;
    Ok(Some(client))
}

#[derive(Clone)]
pub struct OutboundClient {
    policy: OutboundPolicy,
    http: Client,
    proxied: Arc<std::sync::RwLock<Option<Client>>>,
}

impl OutboundClient {
    pub fn new(
        policy: OutboundPolicy,
        proxy: Option<&crate::net_proxy::ResolvedProxy>,
    ) -> Result<Self, String> {
        let http = Client::builder()
            .no_proxy()
            .redirect(redirect_policy(policy))
            .dns_resolver(Arc::new(SafeResolver { policy }))
            .pool_max_idle_per_host(8)
            .build()
            .map_err(|err| format!("failed to build outbound HTTP client: {err}"))?;
        let proxied = build_outbound_proxy_client(policy, proxy)?;
        Ok(Self {
            policy,
            http,
            proxied: Arc::new(std::sync::RwLock::new(proxied)),
        })
    }

    /// Rebuild the proxy-backed client after global network settings change.
    /// Passing None switches back to direct connections.
    pub fn set_proxy(&self, proxy: Option<&crate::net_proxy::ResolvedProxy>) -> Result<(), String> {
        let proxied = build_outbound_proxy_client(self.policy, proxy)?;
        if let Ok(mut guard) = self.proxied.write() {
            *guard = proxied;
        }
        Ok(())
    }

    fn current_proxied(&self) -> Option<Client> {
        self.proxied.read().ok().and_then(|guard| guard.clone())
    }

    pub fn policy(&self) -> OutboundPolicy {
        self.policy
    }

    pub fn validate_url(&self, url: &Url) -> Result<(), OutboundError> {
        validate_url_syntax(url, self.policy)
    }

    pub fn validate_target(&self, raw: &str) -> Result<Url, OutboundError> {
        parse_and_validate_url(raw, self.policy)
    }

    pub async fn check_resolved(&self, url: &Url) -> Result<Vec<IpAddr>, OutboundError> {
        validate_url_syntax(url, self.policy)?;
        let host = url.host_str().ok_or(OutboundError::MissingHost)?;
        match resolve_host_ips(host, self.policy).await {
            Ok(ips) => Ok(ips),
            // With the global proxy enabled, DNS resolution is delegated to the proxy;
            // private/metadata literals and locally resolved protected addresses stay blocked.
            Err(OutboundError::ResolveFailed) if self.current_proxied().is_some() => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    /// Whether outbound requests currently go through a configured proxy.
    /// With a proxy the DNS answer is made by the proxy, so a locally resolved
    /// fake-IP result is only a symptom of the container network setup.
    pub fn proxy_active(&self) -> bool {
        self.current_proxied().is_some()
    }

    pub fn get(&self, url: &Url) -> Result<RequestBuilder, OutboundError> {
        self.validate_url(url)?;
        let target = self.current_proxied().unwrap_or_else(|| self.http.clone());
        Ok(target.get(url.clone()))
    }

    pub fn post(&self, url: &Url) -> Result<RequestBuilder, OutboundError> {
        self.validate_url(url)?;
        let target = self.current_proxied().unwrap_or_else(|| self.http.clone());
        Ok(target.post(url.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_blocked(raw: &str, policy: OutboundPolicy) -> OutboundError {
        parse_and_validate_url(raw, policy).unwrap_err()
    }

    #[test]
    fn public_policy_blocks_private_loopback_metadata_and_local_names() {
        for raw in [
            "http://127.0.0.1/sub",
            "http://10.0.0.8/sub",
            "http://172.16.0.1/sub",
            "http://192.168.1.10/sub",
            "http://100.64.0.1/sub",
            "http://0.0.0.0/sub",
            "http://169.254.169.254/latest/meta-data",
            "http://100.100.100.200/latest/meta-data",
            "http://[::1]/sub",
            "http://[fc00::1]/sub",
            "http://[fe80::1]/sub",
            "http://[::ffff:127.0.0.1]/sub",
            "http://localhost/sub",
            "http://node.localhost/sub",
            "http://service.local/sub",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://metadata/computeMetadata/v1/",
            "http://intranet/sub",
            "file:///etc/passwd",
            "ftp://example.com/sub",
        ] {
            let err = check_blocked(raw, OutboundPolicy::PublicOnly);
            assert!(
                matches!(
                    err,
                    OutboundError::UnsupportedScheme
                        | OutboundError::MissingHost
                        | OutboundError::BlockedMetadata
                        | OutboundError::BlockedPrivate
                ),
                "{raw} -> {err:?}"
            );
        }
    }

    #[test]
    fn public_policy_allows_public_targets() {
        for raw in [
            "https://sub.example.com/api/v1/subscribe",
            "http://1.1.1.1/sub",
            "https://[2606:4700:4700::1111]/sub",
            "https://example.com:8443/sub?token=abc",
        ] {
            assert!(parse_and_validate_url(raw, OutboundPolicy::PublicOnly).is_ok(), "{raw}");
        }
    }

    #[test]
    fn fake_ip_dns_answers_are_allowed_for_domains_but_not_literals() {
        let policy = OutboundPolicy::PublicOnly;
        let fake: Vec<IpAddr> = vec![
            "198.18.0.7".parse().unwrap(),
            "198.19.255.1".parse().unwrap(),
            "fdfe:dcba:9876::1".parse().unwrap(),
        ];
        assert_eq!(resolve_domain_ips(fake.clone(), policy).unwrap(), fake);
        assert_eq!(
            resolve_domain_ips(
                vec!["198.18.0.7".parse().unwrap(), "1.1.1.1".parse().unwrap()],
                policy
            )
            .unwrap()
            .len(),
            2
        );
        // A real protected address next to a fake answer still blocks the host.
        assert!(matches!(
            resolve_domain_ips(
                vec!["198.18.0.7".parse().unwrap(), "10.0.0.8".parse().unwrap()],
                policy
            ),
            Err(OutboundError::ResolvedBlocked)
        ));
        assert!(matches!(
            resolve_domain_ips(
                vec!["fdfe:dcba:9876::1".parse().unwrap(), "fe80::1".parse().unwrap()],
                policy
            ),
            Err(OutboundError::ResolvedBlocked)
        ));
        // Fake-IP literals typed into a URL stay blocked.
        for raw in ["http://198.18.0.7/sub", "http://[fdfe:dcba:9876::1]/sub"] {
            assert!(
                matches!(
                    parse_and_validate_url(raw, policy),
                    Err(OutboundError::BlockedPrivate)
                ),
                "{raw}"
            );
        }
    }

    #[test]
    fn allow_private_policy_keeps_metadata_and_link_local_blocked() {
        for raw in [
            "http://127.0.0.1:8080/sub",
            "http://10.0.0.8/sub",
            "http://192.168.1.2/sub",
            "http://100.64.0.1/sub",
            "http://localhost:9000/hook",
            "http://[::1]:8080/sub",
        ] {
            assert!(parse_and_validate_url(raw, OutboundPolicy::AllowPrivate).is_ok(), "{raw}");
        }
        for raw in [
            "http://169.254.169.254/latest/meta-data",
            "http://[fe80::1]/sub",
            "http://100.100.100.200/latest/meta-data",
            "http://[::ffff:100.100.100.200]/latest/meta-data",
            "http://metadata.google.internal/computeMetadata/v1/",
        ] {
            let err = check_blocked(raw, OutboundPolicy::AllowPrivate);
            assert!(
                matches!(err, OutboundError::BlockedMetadata | OutboundError::BlockedPrivate),
                "{raw} -> {err:?}"
            );
        }
    }

    #[test]
    fn forwarded_targets_reject_protected_urls() {
        let urls = vec!["https://sub.example.com/a".to_string(), "http://127.0.0.1/b".to_string()];
        assert!(matches!(
            validate_forward_targets(&urls, "", OutboundPolicy::PublicOnly),
            Err(OutboundError::BlockedPrivate)
        ));
        assert!(validate_forward_targets(&["https://sub.example.com/a".into()], "https://cfg.example.com/x", OutboundPolicy::PublicOnly).is_ok());
        assert!(matches!(
            validate_forward_targets(&[], "http://169.254.169.254/latest", OutboundPolicy::AllowPrivate),
            Err(OutboundError::BlockedMetadata)
        ));
        assert!(
            validate_forward_targets(
                &["vmess://example".into(), "data:text/plain,abc".into()],
                "",
                OutboundPolicy::PublicOnly
            )
            .is_ok()
        );
        assert!(matches!(
            validate_forward_targets(&["file:///etc/passwd".into()], "", OutboundPolicy::AllowPrivate),
            Err(OutboundError::UnsupportedScheme)
        ));
    }

    #[tokio::test]
    async fn outbound_client_blocks_protected_redirect() {
        fn redirector() -> axum::Router {
            axum::Router::new().route(
                "/go",
                axum::routing::get(|| async {
                    (
                        axum::http::StatusCode::FOUND,
                        [(axum::http::header::LOCATION, "http://169.254.169.254/latest/meta-data")],
                    )
                }),
            )
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, redirector()).await.unwrap();
        });
        let client = OutboundClient::new(OutboundPolicy::AllowPrivate, None).unwrap();
        let url = Url::parse(&format!("http://{addr}/go")).unwrap();
        let err = client.get(&url).unwrap().send().await.unwrap_err();
        assert!(err.is_redirect() || err.to_string().contains("元数据") || err.to_string().contains("metadata"), "{err}");
    }
}
