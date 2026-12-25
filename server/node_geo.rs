use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::geo::IpGeoResolver;
use crate::models::{IpGeoInfo, RuntimeSettings};
use crate::region_policy::{GeoConfidence, GeoDecision};
use crate::regions;

/// Total wall-clock budget for node geo enrichment per conversion request.
pub const ENRICH_TIMEOUT_MS: u64 = 2_000;
const HOST_CACHE_TTL: Duration = Duration::from_secs(600);
const HOST_NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(180);
const HOST_CACHE_MAX: usize = 4_096;
const DNS_TIMEOUT: Duration = Duration::from_millis(1_200);
const DNS_CONCURRENCY: usize = 8;
const ONLINE_MAX_HOSTS_PER_REQUEST: usize = 12;
const LOCAL_MAX_HOSTS_PER_REQUEST: usize = 64;

/// ASNs of CDN / Anycast networks whose IP geolocation does not identify the
/// node exit region.
const CDN_ASNS: &[u32] = &[
    13335, 209242, // Cloudflare
    54113, // Fastly
    20940, 16625, // Akamai
    15133, // Edgecast / Verizon
    19551, // Incapsula / Imperva
    22822, // Limelight
    60068, // CDN77
    200325, // Bunny.net
    199524, // Gcore
];
const CDN_KEYWORDS: &[&str] = &[
    "cloudflare",
    "fastly",
    "akamai",
    "cloudfront",
    "incapsula",
    "imperva",
    "cdn77",
    "bunny.net",
    "stackpath",
    "edgecast",
    "limelight",
    "gcore",
    "vercel",
    "netlify",
];

#[derive(Clone)]
struct CacheEntry {
    decision: GeoDecision,
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct GeoEnrichment {
    pub decisions: HashMap<String, GeoDecision>,
    pub lookups: u32,
    pub cache_hits: u32,
    pub degraded: bool,
}

pub struct NodeGeoResolver {
    cache: Mutex<HashMap<String, CacheEntry>>,
}

impl Default for NodeGeoResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeGeoResolver {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }


    pub async fn enrich(
        &self,
        candidate_servers: &[String],
        geo: &IpGeoResolver,
        settings: &RuntimeSettings,
    ) -> GeoEnrichment {
        if !settings.region_policy_geo_fallback
            || settings.geo_mode.trim().eq_ignore_ascii_case("off")
        {
            return GeoEnrichment::default();
        }
        let now = Instant::now();
        let mut decisions: HashMap<String, GeoDecision> = HashMap::new();
        let mut missing: Vec<String> = Vec::new();
        let mut cache_hits = 0u32;
        {
            let mut cache = match self.cache.lock() {
                Ok(guard) => guard,
                Err(_) => return GeoEnrichment::default(),
            };
            cache.retain(|_, entry| entry.expires_at > now);
            for server in candidate_servers {
                let key = normalize_host_key(server);
                if key.is_empty() {
                    continue;
                }
                if let Some(entry) = cache.get(&key) {
                    decisions.insert(key, entry.decision.clone());
                    cache_hits += 1;
                } else if !missing.contains(&key) {
                    missing.push(key);
                }
            }
        }
        if missing.is_empty() {
            return GeoEnrichment {
                decisions,
                lookups: 0,
                cache_hits,
                degraded: false,
            };
        }
        let max_hosts = if settings.geo_mode.trim().eq_ignore_ascii_case("local") {
            LOCAL_MAX_HOSTS_PER_REQUEST
        } else {
            ONLINE_MAX_HOSTS_PER_REQUEST
        };
        let batch: Vec<String> = missing.into_iter().take(max_hosts).collect();
        let resolved = resolve_hosts_batch(&batch).await;

        let mut unique_ips: Vec<String> = Vec::new();
        let mut seen_ips: HashSet<String> = HashSet::new();
        for host in &batch {
            if let Some(ips) = resolved.get(host) {
                for ip in ips {
                    let raw = ip.to_string();
                    if seen_ips.insert(raw.clone()) {
                        unique_ips.push(raw);
                    }
                }
            }
        }
        let geo_by_ip: HashMap<String, IpGeoInfo> = if unique_ips.is_empty() {
            HashMap::new()
        } else {
            geo.resolve_many(
                &unique_ips,
                &settings.geo_mode,
                &settings.geo_local_db_path,
            )
            .await
            .into_iter()
            .map(|info| (normalize_ip_key(&info.ip), info))
            .collect()
        };

        let mut cache = match self.cache.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return GeoEnrichment {
                    decisions,
                    lookups: batch.len() as u32,
                    cache_hits,
                    degraded: true,
                };
            }
        };
        if cache.len() > HOST_CACHE_MAX {
            cache.clear();
        }
        for host in &batch {
            let ips = resolved.get(host).cloned().unwrap_or_default();
            let infos: Vec<&IpGeoInfo> = ips
                .iter()
                .filter_map(|ip| geo_by_ip.get(&normalize_ip_key(&ip.to_string())))
                .collect();
            let decision = decision_from_infos(&ips, &infos);
            let expired = matches!(decision.confidence, GeoConfidence::Unknown);
            let ttl = if expired {
                HOST_NEGATIVE_CACHE_TTL
            } else {
                HOST_CACHE_TTL
            };
            cache.insert(
                host.clone(),
                CacheEntry {
                    decision: decision.clone(),
                    expires_at: Instant::now() + ttl,
                },
            );
            decisions.insert(host.clone(), decision);
        }
        GeoEnrichment {
            decisions,
            lookups: batch.len() as u32,
            cache_hits,
            degraded: false,
        }
    }
}

fn normalize_host_key(server: &str) -> String {
    server.trim().to_ascii_lowercase()
}

fn normalize_ip_key(raw: &str) -> String {
    let trimmed = raw.trim();
    IpAddr::from_str(trimmed)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| trimmed.to_ascii_lowercase())
}

/// Resolve hosts in small concurrent chunks with a per-host timeout. Literal
/// IPs bypass DNS and are filtered by public-address checks.
async fn resolve_hosts_batch(hosts: &[String]) -> HashMap<String, Vec<IpAddr>> {
    let mut out: HashMap<String, Vec<IpAddr>> = HashMap::new();
    let mut dns_hosts: Vec<String> = Vec::new();
    for host in hosts {
        if let Ok(ip) = IpAddr::from_str(host.trim_matches(['[', ']'])) {
            out.insert(
                host.clone(),
                if is_usable_geo_ip(ip) { vec![ip] } else { Vec::new() },
            );
        } else if !host.trim().is_empty() {
            dns_hosts.push(host.clone());
        }
    }
    for chunk in dns_hosts.chunks(DNS_CONCURRENCY) {
        let mut set = tokio::task::JoinSet::new();
        for host in chunk {
            let host = host.clone();
            set.spawn(async move {
                let ips = resolve_one_host(&host).await;
                (host, ips)
            });
        }
        while let Some(result) = set.join_next().await {
            if let Ok((host, ips)) = result {
                out.insert(host, ips);
            }
        }
    }
    out
}

async fn resolve_one_host(host: &str) -> Vec<IpAddr> {
    let query = host.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let lookup = tokio::net::lookup_host((query, 0));
    let Ok(Ok(addrs)) = tokio::time::timeout(DNS_TIMEOUT, lookup).await else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for addr in addrs {
        let ip = addr.ip();
        if is_usable_geo_ip(ip) && seen.insert(ip) {
            out.push(ip);
        }
    }
    out
}

pub(crate) fn is_usable_geo_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_usable_ipv4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || (v6.segments()[0] & 0xffc0) == 0xfec0
            {
                return false;
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_usable_ipv4(v4);
            }
            true
        }
    }
}

fn is_usable_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    if ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || a >= 224
    {
        return false;
    }
    // Shared CGNAT, documentation ranges and benchmarking ranges.
    if a == 100 && (64..128).contains(&b) {
        return false;
    }
    if (a == 192 && b == 0 && ip.octets()[2] == 2)
        || (a == 198 && b == 51 && ip.octets()[2] == 100)
        || (a == 203 && b == 0 && ip.octets()[2] == 113)
        || (a == 198 && (b == 18 || b == 19))
    {
        return false;
    }
    true
}

fn info_is_cdn_or_anycast(info: &IpGeoInfo) -> bool {
    if let Some(asn) = info.asn
        && CDN_ASNS.contains(&asn)
    {
        return true;
    }
    let hay = format!(
        "{} {}",
        info.organization.as_deref().unwrap_or(""),
        info.isp.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    CDN_KEYWORDS.iter().any(|keyword| hay.contains(keyword))
}

/// Decide the country for a host from its resolved IP list and their geo rows.
/// Mixed-country answers and CDN/Anycast networks are kept as low confidence so
/// the region compiler ignores them.
pub(crate) fn decision_from_infos(ips: &[IpAddr], infos: &[&IpGeoInfo]) -> GeoDecision {
    if ips.is_empty() || infos.len() != ips.len() {
        return GeoDecision::default();
    }
    let mut countries: Vec<String> = Vec::new();
    for info in infos {
        if info.special.is_some() {
            return GeoDecision::default();
        }
        let Some(code) = info
            .country_code
            .as_deref()
            .map(str::trim)
            .filter(|code| code.len() == 2 && code.chars().all(|ch| ch.is_ascii_alphabetic()))
        else {
            return GeoDecision::default();
        };
        let code = code.to_ascii_uppercase();
        if !countries.contains(&code) {
            countries.push(code);
        }
    }
    let Some(first) = countries.first().cloned() else {
        return GeoDecision::default();
    };
    if regions::region_by_iso2(&first).is_none() {
        return GeoDecision::default();
    }
    if countries.len() > 1 || infos.iter().any(|info| info_is_cdn_or_anycast(info)) {
        return GeoDecision {
            iso2: Some(first),
            confidence: GeoConfidence::Low,
        };
    }
    GeoDecision {
        iso2: Some(first),
        confidence: GeoConfidence::High,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::IpGeoInfo;
    use std::sync::Arc;

    fn geo_info(ip: &str, code: &str, org: Option<&str>, asn: Option<u32>) -> IpGeoInfo {
        IpGeoInfo {
            ip: ip.into(),
            country: None,
            country_code: Some(code.into()),
            region: None,
            city: None,
            isp: None,
            organization: org.map(str::to_string),
            asn,
            timezone: None,
            postal_code: None,
            special: None,
            source: None,
        }
    }

    #[test]
    fn private_and_reserved_ips_are_rejected() {
        for raw in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
        ] {
            assert!(!is_usable_geo_ip(raw.parse().unwrap()), "{raw}");
        }
        assert!(is_usable_geo_ip("81.2.69.142".parse().unwrap()));
        assert!(is_usable_geo_ip("2001:218::".parse().unwrap()));
    }

    #[test]
    fn cdn_and_multi_country_answers_are_low_confidence() {
        let ip: IpAddr = "81.2.69.142".parse().unwrap();
        let gb = geo_info("81.2.69.142", "GB", Some("Some ISP"), Some(12345));
        let high = decision_from_infos(&[ip], &[&gb]);
        assert_eq!(high.confidence, GeoConfidence::High);
        assert_eq!(high.iso2.as_deref(), Some("GB"));

        let cloudflare = geo_info("81.2.69.142", "GB", Some("Cloudflare, Inc."), Some(13335));
        let low = decision_from_infos(&[ip], &[&cloudflare]);
        assert_eq!(low.confidence, GeoConfidence::Low);

        let ip2: IpAddr = "1.1.1.1".parse().unwrap();
        let us = geo_info("1.1.1.1", "US", None, Some(999));
        let mixed = decision_from_infos(&[ip, ip2], &[&gb, &us]);
        assert_eq!(mixed.confidence, GeoConfidence::Low);

        let missing = decision_from_infos(&[ip], &[]);
        assert_eq!(missing.confidence, GeoConfidence::Unknown);
        let special = IpGeoInfo {
            special: Some("内网地址".into()),
            ..gb.clone()
        };
        assert_eq!(
            decision_from_infos(&[ip], &[&special]).confidence,
            GeoConfidence::Unknown
        );
    }

    #[tokio::test]
    async fn enrich_uses_local_mmdb_and_host_cache() {
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("server/tests/fixtures/GeoIP2-City-Test.mmdb");
        let path = fixture.to_string_lossy().into_owned();
        let db = Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let geo = IpGeoResolver::new(db, reqwest::Client::new());
        let settings = RuntimeSettings {
            geo_mode: "local".into(),
            geo_local_db_path: path,
            region_policy_geo_fallback: true,
            ..RuntimeSettings::default()
        };
        let resolver = NodeGeoResolver::new();
        let candidates = vec!["81.2.69.142".to_string(), "127.0.0.1".to_string()];
        let first = resolver.enrich(&candidates, &geo, &settings).await;
        assert_eq!(first.lookups, 2);
        assert_eq!(first.cache_hits, 0);
        assert_eq!(
            first.decisions.get("81.2.69.142").map(|d| (d.confidence, d.iso2.as_deref())),
            Some((GeoConfidence::High, Some("GB")))
        );
        assert_eq!(
            first.decisions.get("127.0.0.1").map(|d| d.confidence),
            Some(GeoConfidence::Unknown)
        );
        let second = resolver.enrich(&candidates, &geo, &settings).await;
        assert_eq!(second.lookups, 0);
        assert_eq!(second.cache_hits, 2);
        assert_eq!(
            second.decisions.get("81.2.69.142").map(|d| d.iso2.as_deref()),
            Some(Some("GB"))
        );

        let off = RuntimeSettings {
            geo_mode: "off".into(),
            geo_local_db_path: settings.geo_local_db_path.clone(),
            ..RuntimeSettings::default()
        };
        let disabled = resolver.enrich(&candidates, &geo, &off).await;
        assert!(disabled.decisions.is_empty());
        let fallback_off = RuntimeSettings {
            geo_mode: "local".into(),
            geo_local_db_path: settings.geo_local_db_path.clone(),
            region_policy_geo_fallback: false,
            ..RuntimeSettings::default()
        };
        let disabled = resolver.enrich(&candidates, &geo, &fallback_off).await;
        assert!(disabled.decisions.is_empty());
    }

    #[test]
    fn geo_candidates_prioritize_unnamed_nodes_and_dedupe_servers() {
        let yaml = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
  - name: "专线 01"
    type: vless
    server: unknown.example.com
  - name: "node-in-01"
    type: vless
    server: in.example.com
  - name: "专线 02"
    type: vless
    server: UNKNOWN.example.com
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇩🇪 德国 01"]
"#;
        let cfg = crate::region_policy::RegionPolicyConfig::default();
        let candidates = crate::region_policy::collect_geo_candidates(yaml.as_bytes(), &cfg);
        assert_eq!(
            candidates,
            vec![
                "unknown.example.com".to_string(),
                "in.example.com".to_string(),
                "de.example.com".to_string()
            ]
        );
        assert!(crate::region_policy::collect_geo_candidates(b"not: [valid", &cfg).is_empty());
    }
}
