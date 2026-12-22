use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use reqwest::Client;
use serde::Deserialize;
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

struct LocalGeoDb {
    path: String,
    modified: Option<SystemTime>,
    reader: maxminddb::Reader<maxminddb::Mmap>,
}

#[derive(Debug, Deserialize, Default)]
struct MmdbNames {
    #[serde(rename = "zh-CN")]
    zh_cn: Option<String>,
    #[serde(rename = "zh-TW")]
    zh_tw: Option<String>,
    en: Option<String>,
}

impl MmdbNames {
    fn pick(&self) -> Option<String> {
        self.zh_cn
            .clone()
            .or_else(|| self.zh_tw.clone())
            .or_else(|| self.en.clone())
    }
}

#[derive(Debug, Deserialize, Default)]
struct MmdbPlace {
    names: Option<MmdbNames>,
}

#[derive(Debug, Deserialize, Default)]
struct MmdbCountry {
    iso_code: Option<String>,
    names: Option<MmdbNames>,
}

#[derive(Debug, Deserialize, Default)]
struct MmdbLocation {
    time_zone: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct MmdbPostal {
    code: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct MmdbTraits {
    autonomous_system_number: Option<u32>,
    autonomous_system_organization: Option<String>,
    isp: Option<String>,
    organization: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct MmdbCityRecord {
    city: Option<MmdbPlace>,
    country: Option<MmdbCountry>,
    registered_country: Option<MmdbCountry>,
    location: Option<MmdbLocation>,
    postal: Option<MmdbPostal>,
    traits: Option<MmdbTraits>,
    subdivisions: Option<Vec<MmdbPlace>>,
}

pub fn validate_local_db_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("本地 IP 数据库路径不能为空".into());
    }
    if trimmed.chars().count() > 1024 {
        return Err("本地 IP 数据库路径过长（最多 1024 个字符）".into());
    }
    let meta = fs::metadata(trimmed).map_err(|_| "本地 IP 数据库文件不存在或无法读取".to_string())?;
    if !meta.is_file() {
        return Err("本地 IP 数据库路径必须指向文件".into());
    }
    // SAFETY: the configured database is a local admin-managed file; it should be
    // replaced atomically (rename) rather than modified in place while the service runs.
    unsafe { maxminddb::Reader::open_mmap(trimmed) }
        .map_err(|e| format!("无法读取本地 IP 数据库：{e}"))?;
    Ok(())
}

pub fn normalize_geo_settings(mode: &str, path: &str) -> Result<(String, String), String> {
    let mode = mode.trim().to_ascii_lowercase();
    if !matches!(mode.as_str(), "online" | "local" | "auto" | "off") {
        return Err("归属地查询模式无效（支持 online / local / auto / off）".into());
    }
    let path = path.trim().to_string();
    if path.chars().count() > 1024 {
        return Err("本地 IP 数据库路径过长（最多 1024 个字符）".into());
    }
    match mode.as_str() {
        "local" => {
            if path.is_empty() {
                return Err("本地查询模式需要填写本地 MMDB 数据库路径".into());
            }
            validate_local_db_path(&path)?;
        }
        "auto" if !path.is_empty() => validate_local_db_path(&path)?,
        _ => {}
    }
    Ok((mode, path))
}

#[derive(Clone)]
pub struct IpGeoResolver {
    client: Client,
    db: Arc<GuardDatabase>,
    failed: Arc<Mutex<HashMap<String, Instant>>>,
    local: Arc<Mutex<Option<LocalGeoDb>>>,
}

impl IpGeoResolver {
    pub fn new(db: Arc<GuardDatabase>, client: Client) -> Self {
        Self {
            client,
            db,
            failed: Arc::new(Mutex::new(HashMap::new())),
            local: Arc::new(Mutex::new(None)),
        }
    }

    fn lookup_local(&self, original: &str, ip: IpAddr, path: &str) -> Option<IpGeoInfo> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let modified = fs::metadata(trimmed).and_then(|meta| meta.modified()).ok();
        let mut guard = self.local.lock().ok()?;
        let reload = match guard.as_ref() {
            Some(db) => db.path != trimmed || db.modified != modified,
            None => true,
        };
        if reload {
            // SAFETY: see validate_local_db_path; readers are reloaded when metadata changes.
            let reader = unsafe { maxminddb::Reader::open_mmap(trimmed) }.ok()?;
            *guard = Some(LocalGeoDb {
                path: trimmed.to_string(),
                modified,
                reader,
            });
        }
        let db = guard.as_ref()?;
        let lookup = db.reader.lookup(ip).ok()?;
        let record = lookup.decode::<MmdbCityRecord>().ok().flatten()?;
        let country = record.country.as_ref();
        let registered = record.registered_country.as_ref();
        let country_name = country
            .and_then(|c| c.names.as_ref())
            .and_then(MmdbNames::pick)
            .or_else(|| {
                registered
                    .and_then(|c| c.names.as_ref())
                    .and_then(MmdbNames::pick)
            });
        let country_code = country
            .and_then(|c| c.iso_code.clone())
            .or_else(|| registered.and_then(|c| c.iso_code.clone()));
        let region = record
            .subdivisions
            .as_ref()
            .and_then(|list| list.first())
            .and_then(|place| place.names.as_ref())
            .and_then(MmdbNames::pick);
        let city = record
            .city
            .as_ref()
            .and_then(|place| place.names.as_ref())
            .and_then(MmdbNames::pick);
        let timezone = record
            .location
            .as_ref()
            .and_then(|location| location.time_zone.clone());
        let postal_code = record
            .postal
            .as_ref()
            .and_then(|postal| postal.code.clone());
        let traits = record.traits.as_ref();
        let isp = traits.and_then(|t| t.isp.clone());
        let organization = traits.and_then(|t| {
            t.organization
                .clone()
                .or_else(|| t.autonomous_system_organization.clone())
        });
        let asn = traits.and_then(|t| t.autonomous_system_number);
        build_geo(
            original,
            "local:mmdb",
            country_name,
            country_code,
            region,
            city,
            isp,
            organization,
            asn,
            timezone,
            postal_code,
        )
    }

    pub async fn resolve_many(
        &self,
        raw_ips: &[String],
        geo_mode: &str,
        local_db_path: &str,
    ) -> Vec<IpGeoInfo> {
        let mode = match geo_mode.trim().to_ascii_lowercase().as_str() {
            "local" => "local",
            "auto" => "auto",
            "off" => "off",
            _ => "online",
        };
        let local_path = local_db_path.trim().to_owned();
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
            if mode == "off" {
                continue;
            }
            if let Ok(guard) = self.failed.lock()
                && let Some(at) = guard.get(&key).copied()
                && at.elapsed() < GEO_FAILURE_TTL
            {
                continue;
            }
            missing.push((raw.to_string(), key));
        }

        for chunk in missing.chunks(GEO_MAX_CONCURRENCY_CHUNK) {
            let mut handles = Vec::new();
            for (original, key) in chunk {
                let resolver = self.clone();
                let original = original.clone();
                let key = key.clone();
                let mode = mode.to_owned();
                let local_path = local_path.clone();
                handles.push(tokio::spawn(async move {
                    resolver
                        .resolve_public_one(original, key, &mode, &local_path)
                        .await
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

    async fn resolve_public_one(
        &self,
        original: String,
        key: String,
        mode: &str,
        local_path: &str,
    ) -> Option<IpGeoInfo> {
        if mode == "local" || mode == "auto" {
            if let Ok(ip) = key.parse::<IpAddr>()
                && let Some(geo) = self.lookup_local(&original, ip, local_path)
            {
                let _ = self.db.save_ip_geo(&key, &geo, now_ms());
                return Some(geo);
            }
            if mode == "local" {
                return None;
            }
        }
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

    /// Drop both the in-memory failure cache and the persisted IP geo cache.
    pub fn clear_cache(&self) -> rusqlite::Result<usize> {
        if let Ok(mut failed) = self.failed.lock() {
            failed.clear();
        }
        self.db.clear_ip_geo_cache()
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

#[allow(clippy::too_many_arguments)]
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

fn parse_geo_payload(ip: &str, value: &Value, provider: GeoProvider) -> Option<IpGeoInfo> {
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

    #[tokio::test]
    async fn local_mmdb_lookup_and_geo_mode_validation() {
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("server/tests/fixtures/GeoIP2-City-Test.mmdb");
        let path = fixture.to_string_lossy().into_owned();
        assert!(validate_local_db_path(&path).is_ok());
        assert!(validate_local_db_path("/nonexistent/subgate.mmdb").is_err());
        assert!(normalize_geo_settings("local", "").is_err());
        assert!(normalize_geo_settings("invalid", "").is_err());
        assert!(normalize_geo_settings("auto", "/nonexistent/subgate.mmdb").is_err());
        let (mode, normalized) =
            normalize_geo_settings(" LOCAL ", format!("  {path}  ").as_str()).unwrap();
        assert_eq!(mode, "local");
        assert_eq!(normalized, path);

        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        let resolver = IpGeoResolver::new(db.clone(), Client::new());
        assert!(
            resolver
                .resolve_many(&["81.2.69.142".into()], "off", &path)
                .await
                .is_empty()
        );
        let results = resolver
            .resolve_many(&["81.2.69.142".into(), "2001:218::".into()], "local", &path)
            .await;
        let ipv4 = results
            .iter()
            .find(|item| item.ip == "81.2.69.142")
            .expect("ipv4 result");
        assert_eq!(ipv4.country_code.as_deref(), Some("GB"));
        assert_eq!(ipv4.source.as_deref(), Some("local:mmdb"));
        assert!(ipv4.city.is_some());
        assert_eq!(
            db.get_ip_geo("81.2.69.142", 0)
                .unwrap()
                .country_code
                .as_deref(),
            Some("GB")
        );
        let ipv6 = results.iter().find(|item| item.ip == "2001:218::");
        assert!(
            ipv6.is_some(),
            "expected IPv6 local lookup, got: {:?}",
            results.iter().map(|item| item.ip.clone()).collect::<Vec<_>>()
        );
    }
}
