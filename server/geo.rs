use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::Client;
use serde_json::Value;

use crate::db::{GuardDatabase, now_ms};
use crate::ip::normalize_ip;
use crate::models::IpGeoInfo;

const GEO_CACHE_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const GEO_FAILURE_TTL: Duration = Duration::from_secs(300);
const GEO_REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const GEO_MAX_CONCURRENCY_CHUNK: usize = 6;

#[derive(Clone, Copy)]
enum GeoProvider {
    IpWhoIs,
    Ip2Location,
    IpInfo,
    IpSb,
    GeoJs,
}

#[derive(Clone)]
pub struct IpGeoResolver {
    client: Client,
    db: Arc<GuardDatabase>,
    failed: Arc<Mutex<HashMap<String, Instant>>>,
}

impl IpGeoResolver {
    pub fn new(db: Arc<GuardDatabase>, client: Client) -> Self {
        Self {
            client,
            db,
            failed: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Drop both the in-memory failure cache and the persisted IP geo cache.
    pub fn clear_cache(&self) -> rusqlite::Result<usize> {
        if let Ok(mut failed) = self.failed.lock() {
            failed.clear();
        }
        self.db.clear_ip_geo_cache()
    }

    pub async fn resolve_many(&self, raw_ips: &[String]) -> Vec<IpGeoInfo> {
        let mut results = Vec::new();
        let mut missing: Vec<(String, String)> = Vec::new();
        let mut seen = HashSet::new();

        for raw in raw_ips {
            let raw = raw.trim();
            if raw.is_empty() || !seen.insert(raw.to_string()) {
                continue;
            }
            if raw.eq_ignore_ascii_case("unknown") {
                results.push(special_info(raw, "未知地址"));
                continue;
            }
            let normalized = normalize_ip(raw);
            let Ok(parsed) = IpAddr::from_str(&normalized) else {
                continue;
            };
            if let Some(label) = special_ip_label(parsed) {
                results.push(special_info(raw, label));
                continue;
            }
            let key = parsed.to_string();
            if let Some(mut info) = self
                .db
                .get_ip_geo(&key, now_ms() - GEO_CACHE_TTL_MS)
            {
                info.ip = raw.to_string();
                results.push(info);
                continue;
            }
            if let Ok(guard) = self.failed.lock() {
                if let Some(at) = guard.get(&key).copied() {
                    if at.elapsed() < GEO_FAILURE_TTL {
                        continue;
                    }
                }
            }
            missing.push((raw.to_string(), key));
        }

        for chunk in missing.chunks(GEO_MAX_CONCURRENCY_CHUNK) {
            let mut handles = Vec::new();
            for (original, key) in chunk {
                let resolver = self.clone();
                let original = original.clone();
                let key = key.clone();
                handles.push(tokio::spawn(async move {
                    resolver.resolve_public_one(original, key).await
                }));
            }
            for handle in handles {
                if let Ok(Some(info)) = handle.await {
                    results.push(info);
                }
            }
        }
        results
    }

    async fn resolve_public_one(&self, original: String, key: String) -> Option<IpGeoInfo> {
        match self.lookup_public(&key).await {
            Some(mut geo) => {
                if self.db.save_ip_geo(&key, &geo, now_ms()).is_err() {
                    // Cache write failure must not hide a successful lookup.
                }
                geo.ip = original;
                Some(geo)
            }
            None => {
                if let Ok(mut guard) = self.failed.lock() {
                    guard.insert(key, Instant::now());
                }
                None
            }
        }
    }

    async fn lookup_public(&self, key: &str) -> Option<IpGeoInfo> {
        let providers = [
            (
                format!("https://ipwho.is/{key}?lang=zh-CN"),
                GeoProvider::IpWhoIs,
            ),
            (
                format!("https://api.ip2location.io/?ip={key}"),
                GeoProvider::Ip2Location,
            ),
            (format!("https://ipinfo.io/{key}/json"), GeoProvider::IpInfo),
            (
                format!("https://api.ip.sb/geoip/{key}"),
                GeoProvider::IpSb,
            ),
            (
                format!("https://get.geojs.io/v1/ip/geo/{key}.json"),
                GeoProvider::GeoJs,
            ),
        ];
        for (url, provider) in providers {
            let Ok(res) = self
                .client
                .get(&url)
                .timeout(GEO_REQUEST_TIMEOUT)
                .send()
                .await
            else {
                continue;
            };
            if !res.status().is_success() {
                continue;
            }
            let Ok(value) = res.json::<Value>().await else {
                continue;
            };
            if let Some(info) = parse_geo_payload(key, &value, provider) {
                return Some(info);
            }
        }
        None
    }
}

fn special_info(ip: &str, label: &str) -> IpGeoInfo {
    IpGeoInfo {
        ip: ip.to_string(),
        special: Some(label.to_string()),
        source: Some("local".to_string()),
        ..Default::default()
    }
}

pub fn special_ip_label(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => special_ipv4_label(v4),
        IpAddr::V6(v6) => special_ipv6_label(v6),
    }
}

fn special_ipv4_label(ip: Ipv4Addr) -> Option<&'static str> {
    if ip.is_loopback() {
        return Some("本机回环");
    }
    if ip.is_private() {
        return Some("局域网");
    }
    if ip.is_link_local() {
        return Some("链路本地");
    }
    if ip.is_multicast() {
        return Some("组播地址");
    }
    if ip.is_unspecified() {
        return Some("未指定地址");
    }
    if ip.is_broadcast() || ip.is_documentation() {
        return Some("保留地址");
    }
    let octets = ip.octets();
    if octets[0] == 100 && (octets[1] & 0xc0) == 64 {
        return Some("运营商共享地址");
    }
    if octets[0] == 0 {
        return Some("保留地址");
    }
    None
}

fn special_ipv6_label(ip: Ipv6Addr) -> Option<&'static str> {
    if ip.is_loopback() {
        return Some("本机回环");
    }
    if ip.is_unspecified() {
        return Some("未指定地址");
    }
    let first = ip.segments()[0];
    if (first & 0xfe00) == 0xfc00 {
        return Some("局域网");
    }
    if (first & 0xffc0) == 0xfe80 {
        return Some("链路本地");
    }
    if ip.is_multicast() {
        return Some("组播地址");
    }
    if (first & 0xff00) == 0xff00 {
        return Some("保留地址");
    }
    None
}

fn text_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn number_field(value: &Value, key: &str) -> Option<u32> {
    match value.get(key)? {
        Value::Number(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()),
        Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

fn split_asn_org(raw: &str) -> (Option<u32>, Option<String>) {
    if let Some(rest) = raw.strip_prefix("AS").or_else(|| raw.strip_prefix("as")) {
        let mut parts = rest.splitn(2, ' ');
        let asn = parts.next().and_then(|s| s.trim().parse::<u32>().ok());
        let org = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return (asn, org);
    }
    let trimmed = raw.trim();
    (None, (!trimmed.is_empty()).then(|| trimmed.to_string()))
}

fn build_geo(
    ip: &str,
    source: &str,
    country: Option<String>,
    country_code: Option<String>,
    region: Option<String>,
    city: Option<String>,
    isp: Option<String>,
    organization: Option<String>,
    asn: Option<u32>,
    timezone: Option<String>,
    postal_code: Option<String>,
) -> Option<IpGeoInfo> {
    if country.is_none()
        && region.is_none()
        && city.is_none()
        && isp.is_none()
        && organization.is_none()
    {
        return None;
    }
    Some(IpGeoInfo {
        ip: ip.to_string(),
        country,
        country_code,
        region,
        city,
        isp,
        organization,
        asn,
        timezone,
        postal_code,
        special: None,
        source: Some(source.to_string()),
    })
}

pub fn parse_geo_payload(ip: &str, value: &Value, provider: GeoProvider) -> Option<IpGeoInfo> {
    match provider {
        GeoProvider::IpWhoIs => {
            if value.get("success").and_then(Value::as_bool) == Some(false) {
                return None;
            }
            let conn = value.get("connection");
            let asn = conn.and_then(|c| number_field(c, "asn"));
            let org = conn.and_then(|c| text_field(c, "org"));
            let isp = conn
                .and_then(|c| text_field(c, "isp"))
                .or_else(|| org.clone());
            let timezone = value
                .get("timezone")
                .and_then(|tz| text_field(tz, "id"));
            build_geo(
                ip,
                "ipwhois",
                text_field(value, "country"),
                text_field(value, "country_code"),
                text_field(value, "region"),
                text_field(value, "city"),
                isp,
                org,
                asn,
                timezone,
                text_field(value, "postal"),
            )
        }
        GeoProvider::Ip2Location => {
            let org = text_field(value, "as");
            build_geo(
                ip,
                "ip2location",
                text_field(value, "country_name"),
                text_field(value, "country_code"),
                text_field(value, "region_name"),
                text_field(value, "city_name"),
                org.clone(),
                org,
                number_field(value, "asn"),
                text_field(value, "time_zone"),
                text_field(value, "zip_code"),
            )
        }
        GeoProvider::IpInfo => {
            let (asn, org) = value
                .get("org")
                .and_then(Value::as_str)
                .map(split_asn_org)
                .unwrap_or((None, None));
            let code = text_field(value, "country");
            build_geo(
                ip,
                "ipinfo",
                None,
                code,
                text_field(value, "region"),
                text_field(value, "city"),
                org.clone(),
                org,
                asn,
                text_field(value, "timezone"),
                text_field(value, "postal"),
            )
        }
        GeoProvider::IpSb => {
            let org = text_field(value, "organization")
                .or_else(|| text_field(value, "asn_organization"));
            let isp = text_field(value, "isp").or_else(|| org.clone());
            build_geo(
                ip,
                "ip.sb",
                text_field(value, "country"),
                text_field(value, "country_code"),
                text_field(value, "region"),
                text_field(value, "city"),
                isp,
                org,
                number_field(value, "asn"),
                text_field(value, "timezone"),
                text_field(value, "postal_code"),
            )
        }
        GeoProvider::GeoJs => {
            let org = text_field(value, "organization_name")
                .or_else(|| text_field(value, "organization"));
            build_geo(
                ip,
                "geojs",
                text_field(value, "country"),
                text_field(value, "country_code"),
                text_field(value, "region"),
                text_field(value, "city"),
                org.clone(),
                org,
                number_field(value, "asn"),
                text_field(value, "timezone"),
                text_field(value, "postal_code"),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_special_ipv4_and_ipv6() {
        let cases = [
            ("127.0.0.1", Some("本机回环")),
            ("::1", Some("本机回环")),
            ("192.168.1.20", Some("局域网")),
            ("172.20.0.3", Some("局域网")),
            ("10.0.0.1", Some("局域网")),
            ("fc00::1", Some("局域网")),
            ("fd12:3456::1", Some("局域网")),
            ("169.254.1.1", Some("链路本地")),
            ("fe80::1", Some("链路本地")),
            ("224.0.0.1", Some("组播地址")),
            ("ff02::1", Some("组播地址")),
            ("100.64.0.1", Some("运营商共享地址")),
            ("8.8.8.8", None),
            ("2001:4860:4860::8888", None),
        ];
        for (ip, expected) in cases {
            let parsed = IpAddr::from_str(ip).unwrap();
            assert_eq!(special_ip_label(parsed), expected, "ip={ip}");
        }
    }

    #[test]
    fn parses_ipv4_and_ipv6_geo_payloads() {
        let ipwho = json!({
            "success": true,
            "country": "中国",
            "country_code": "CN",
            "region": "浙江省",
            "city": "杭州",
            "postal": "310000",
            "connection": {"asn": 45102, "org": "Aliyun Computing Co., LTD", "isp": "Alibaba"},
            "timezone": {"id": "Asia/Shanghai"}
        });
        let info = parse_geo_payload("223.5.5.5", &ipwho, GeoProvider::IpWhoIs).unwrap();
        assert_eq!(info.country.as_deref(), Some("中国"));
        assert_eq!(info.city.as_deref(), Some("杭州"));
        assert_eq!(info.isp.as_deref(), Some("Alibaba"));
        assert_eq!(info.asn, Some(45102));
        assert_eq!(info.source.as_deref(), Some("ipwhois"));

        let ip2loc = json!({
            "country_code": "US",
            "country_name": "United States of America",
            "region_name": "California",
            "city_name": "Mountain View",
            "zip_code": "94040",
            "asn": "15169",
            "as": "Google LLC"
        });
        let info = parse_geo_payload("2001:4860:4860::8888", &ip2loc, GeoProvider::Ip2Location).unwrap();
        assert_eq!(info.country_code.as_deref(), Some("US"));
        assert_eq!(info.city.as_deref(), Some("Mountain View"));
        assert_eq!(info.asn, Some(15169));
        assert_eq!(info.organization.as_deref(), Some("Google LLC"));

        let ipinfo = json!({
            "country": "CN",
            "region": "Zhejiang",
            "city": "Hangzhou",
            "org": "AS45102 Alibaba (US) Technology Co., Ltd.",
            "timezone": "Asia/Shanghai",
            "postal": "310000"
        });
        let info = parse_geo_payload("223.5.5.5", &ipinfo, GeoProvider::IpInfo).unwrap();
        assert_eq!(info.asn, Some(45102));
        assert_eq!(info.organization.as_deref(), Some("Alibaba (US) Technology Co., Ltd."));
        assert_eq!(info.country_code.as_deref(), Some("CN"));
    }
}
