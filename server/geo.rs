use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use tokio::task::JoinSet;

use crate::db::{GuardDatabase, now_ms};
use crate::ip::normalize_ip;
use crate::models::IpGeoInfo;

const GEO_CACHE_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const GEO_FAILURE_TTL: Duration = Duration::from_secs(300);
const GEO_REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const GEO_MAX_CONCURRENCY_CHUNK: usize = 3;
const GEO_CLUSTER_RADIUS_KM: f64 = 150.0;
const GEO_FAR_RADIUS_KM: f64 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GeoProvider {
    IpWhoIs,
    Ip2Location,
    IpInfo,
    IpSb,
    GeoJs,
}

impl GeoProvider {
    const ALL: [Self; 5] = [
        Self::IpInfo,
        Self::Ip2Location,
        Self::IpWhoIs,
        Self::IpSb,
        Self::GeoJs,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::IpWhoIs => "ipwhois",
            Self::Ip2Location => "ip2location",
            Self::IpInfo => "ipinfo",
            Self::IpSb => "ip.sb",
            Self::GeoJs => "geojs",
        }
    }

    /// Relative confidence weight used by the consensus scorer.
    fn weight(self) -> f64 {
        match self {
            Self::IpInfo | Self::Ip2Location => 4.0,
            Self::IpWhoIs => 3.0,
            Self::IpSb | Self::GeoJs => 2.0,
        }
    }

    /// Deterministic tie-breaker when weighted scores are equal (lower wins).
    fn priority(self) -> u8 {
        match self {
            Self::IpInfo => 1,
            Self::Ip2Location => 2,
            Self::IpWhoIs => 3,
            Self::IpSb => 4,
            Self::GeoJs => 5,
        }
    }

    fn endpoint(self, key: &str) -> String {
        match self {
            Self::IpWhoIs => format!("https://ipwho.is/{key}?lang=zh-CN"),
            Self::Ip2Location => format!("https://api.ip2location.io/?ip={key}"),
            Self::IpInfo => format!("https://ipinfo.io/{key}/json"),
            Self::IpSb => format!("https://api.ip.sb/geoip/{key}"),
            Self::GeoJs => format!("https://get.geojs.io/v1/ip/geo/{key}.json"),
        }
    }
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
    client: crate::net_proxy::DynamicClient,
    db: Arc<GuardDatabase>,
    failed: Arc<Mutex<HashMap<String, Instant>>>,
    local: Arc<Mutex<Option<LocalGeoDb>>>,
}

impl IpGeoResolver {
    pub fn new(
        db: Arc<GuardDatabase>,
        client: impl Into<crate::net_proxy::DynamicClient>,
    ) -> Self {
        Self {
            client: client.into(),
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
        if let Ok(mut guard) = self.failed.lock()
            && guard.len() > 1024
        {
            guard.retain(|_, at| at.elapsed() < GEO_FAILURE_TTL);
        }
        let mode = match geo_mode.trim().to_ascii_lowercase().as_str() {
            "local" => "local",
            "auto" => "auto",
            "off" => "off",
            _ => "online",
        };
        let local_path = local_db_path.trim().to_owned();
        let mut results = Vec::new();
        let mut missing: Vec<(String, String)> = Vec::new();
        let mut legacy_fallback: HashMap<String, (String, IpGeoInfo)> = HashMap::new();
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
                // Legacy single-provider online cache entries are refreshed once with
                // the consensus scorer; the old value remains a fallback if all
                // providers fail. Local MMDB and offline modes keep cached data.
                if mode == "off" || !is_legacy_online_source(info.source.as_deref()) {
                    info.ip = raw.to_string();
                    results.push(info);
                    continue;
                }
                legacy_fallback.insert(key.clone(), (raw.to_string(), info));
            }
            if mode == "off" {
                continue;
            }
            if let Ok(guard) = self.failed.lock()
                && let Some(at) = guard.get(&key).copied()
                && at.elapsed() < GEO_FAILURE_TTL
            {
                if let Some((raw_ip, mut info)) = legacy_fallback.remove(&key) {
                    info.ip = raw_ip;
                    results.push(info);
                }
                continue;
            }
            missing.push((raw.to_string(), key));
        }

        for chunk in missing.chunks(GEO_MAX_CONCURRENCY_CHUNK) {
            let mut handles = Vec::new();
            let mut chunk_keys = Vec::new();
            for (original, key) in chunk {
                let resolver = self.clone();
                let original = original.clone();
                let key = key.clone();
                chunk_keys.push(key.clone());
                let mode = mode.to_owned();
                let local_path = local_path.clone();
                handles.push(tokio::spawn(async move {
                    let info = resolver
                        .resolve_public_one(original, key.clone(), &mode, &local_path)
                        .await;
                    (key, info)
                }));
            }
            let mut resolved_keys = HashSet::new();
            for handle in handles {
                if let Ok((key, Some(info))) = handle.await {
                    resolved_keys.insert(key);
                    results.push(info);
                }
            }
            for key in chunk_keys {
                if !resolved_keys.contains(&key)
                    && let Some((raw_ip, mut info)) = legacy_fallback.remove(&key)
                {
                    info.ip = raw_ip;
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

    /// Query all enabled public providers concurrently and merge their answers
    /// through the weighted consensus scorer instead of trusting the first reply.
    async fn lookup_public(&self, key: &str) -> Option<IpGeoInfo> {
        let mut tasks = JoinSet::new();
        let http = self.client.current();
        for provider in GeoProvider::ALL {
            let client = http.clone();
            let key = key.to_owned();
            tasks.spawn(async move { fetch_geo_provider(&client, &key, provider).await });
        }
        let mut candidates = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            if let Ok(Some(candidate)) = joined {
                candidates.push(candidate);
            }
        }
        merge_geo_candidates(key, candidates)
    }
}

#[derive(Clone, Copy, Debug)]
struct GeoCoord {
    lat: f64,
    lon: f64,
}

struct GeoCandidate {
    provider: GeoProvider,
    info: IpGeoInfo,
    coord: Option<GeoCoord>,
}

async fn fetch_geo_provider(
    client: &Client,
    key: &str,
    provider: GeoProvider,
) -> Option<GeoCandidate> {
    let url = provider.endpoint(key);
    let response = client
        .get(url)
        .timeout(GEO_REQUEST_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let value = response.json::<Value>().await.ok()?;
    let info = parse_geo_payload(key, &value, provider)?;
    Some(GeoCandidate {
        provider,
        info,
        coord: parse_geo_coordinate(&value, provider),
    })
}

fn parse_f64_field(value: &Value, key: &str) -> Option<f64> {
    let raw = value.get(key)?;
    let parsed = match raw {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }?;
    parsed.is_finite().then_some(parsed)
}

fn parse_geo_coordinate(value: &Value, provider: GeoProvider) -> Option<GeoCoord> {
    let (lat, lon) = if provider == GeoProvider::IpInfo {
        let raw = value.get("loc").and_then(Value::as_str)?;
        let (lat, lon) = raw.trim().split_once(',')?;
        let lat = lat.trim().parse::<f64>().ok()?;
        let lon = lon.trim().parse::<f64>().ok()?;
        (lat, lon)
    } else {
        (
            parse_f64_field(value, "latitude")?,
            parse_f64_field(value, "longitude")?,
        )
    };
    if !lat.is_finite() || !lon.is_finite() {
        return None;
    }
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    if lat == 0.0 && lon == 0.0 {
        return None;
    }
    Some(GeoCoord { lat, lon })
}

fn haversine_km(a: GeoCoord, b: GeoCoord) -> f64 {
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let dlat = lat2 - lat1;
    let dlon = (b.lon - a.lon).to_radians();
    let h = ((dlat / 2.0).sin().powi(2)
        + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2))
    .clamp(0.0, 1.0);
    2.0 * 6371.0 * h.sqrt().asin()
}

fn geo_proximity_factor(coord: Option<GeoCoord>, center: Option<GeoCoord>) -> f64 {
    let (Some(coord), Some(center)) = (coord, center) else {
        return 1.0;
    };
    let distance = haversine_km(coord, center);
    if distance <= GEO_CLUSTER_RADIUS_KM {
        1.0
    } else if distance <= GEO_FAR_RADIUS_KM {
        0.4
    } else {
        0.1
    }
}

fn consensus_geo_center(candidates: &[GeoCandidate], weights: &[f64]) -> Option<GeoCoord> {
    let mut best: Option<(f64, u8, GeoCoord)> = None;
    for (idx, candidate) in candidates.iter().enumerate() {
        if weights[idx] <= 0.0 {
            continue;
        }
        let Some(coord) = candidate.coord else {
            continue;
        };
        let support = candidates
            .iter()
            .enumerate()
            .filter_map(|(other_idx, other)| {
                if weights[other_idx] <= 0.0 {
                    return None;
                }
                let other_coord = other.coord?;
                (haversine_km(coord, other_coord) <= GEO_CLUSTER_RADIUS_KM)
                    .then_some(weights[other_idx])
            })
            .sum::<f64>();
        let replace = match best {
            None => true,
            Some((best_support, best_priority, _)) => {
                support > best_support + 1e-9
                    || ((support - best_support).abs() <= 1e-9
                        && candidate.provider.priority() < best_priority)
            }
        };
        if replace {
            best = Some((support, candidate.provider.priority(), coord));
        }
    }
    let (_, _, seed) = best?;
    let mut sum_lat = 0.0;
    let mut sum_lon = 0.0;
    let mut sum_weight = 0.0;
    for (idx, candidate) in candidates.iter().enumerate() {
        let Some(coord) = candidate.coord else {
            continue;
        };
        if weights[idx] > 0.0 && haversine_km(seed, coord) <= GEO_CLUSTER_RADIUS_KM {
            sum_lat += coord.lat * weights[idx];
            sum_lon += coord.lon * weights[idx];
            sum_weight += weights[idx];
        }
    }
    if sum_weight > 0.0 {
        Some(GeoCoord {
            lat: sum_lat / sum_weight,
            lon: sum_lon / sum_weight,
        })
    } else {
        Some(seed)
    }
}

fn has_cjk(value: &str) -> bool {
    value
        .chars()
        .any(|ch| matches!(ch as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff))
}

fn normalize_place_key(raw: &str) -> String {
    let mut value = raw
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    value = value
        .trim_matches(|ch: char| {
            ch.is_whitespace() || matches!(ch, ',' | '，' | '·' | '-' | '_')
        })
        .to_string();
    if value.is_empty() {
        return value;
    }
    const SUFFIXES: [&str; 7] = ["特别行政区", "自治区", "自治州", "地区", "省", "市", "县"];
    let trimmed = SUFFIXES
        .iter()
        .find_map(|suffix| {
            value
                .strip_suffix(suffix)
                .filter(|stripped| stripped.chars().count() >= 2)
        })
        .map(str::to_string);
    if let Some(trimmed) = trimmed {
        value = trimmed;
    }
    value.trim().to_string()
}

fn normalize_timezone_key(raw: &str) -> String {
    raw.trim().to_lowercase()
}

fn is_timezone_offset(raw: &str) -> bool {
    let trimmed = raw.trim();
    (trimmed.starts_with('+') || trimmed.starts_with('-'))
        && trimmed[1..].chars().any(|ch| ch.is_ascii_digit())
        && trimmed[1..].chars().all(|ch| ch.is_ascii_digit() || ch == ':')
}

fn normalize_postal_key(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>()
        .to_uppercase()
}

fn normalize_country_key(info: &IpGeoInfo) -> Option<String> {
    if let Some(code) = info.country_code.as_deref() {
        let code = code.trim().to_ascii_uppercase();
        if !code.is_empty() {
            let code = match code.as_str() {
                "UK" => "GB",
                _ => code.as_str(),
            };
            return Some(format!("code:{code}"));
        }
    }
    let name = normalize_place_key(info.country.as_deref()?);
    (!name.is_empty()).then(|| format!("name:{name}"))
}

struct VoteItem {
    key: String,
    label: String,
    weight: f64,
    priority: u8,
}

struct VoteOutcome {
    key: String,
    label: String,
}

struct VoteBucket {
    score: f64,
    best_priority: u8,
    label: String,
    label_weight: f64,
    label_priority: u8,
}

fn weighted_vote(items: Vec<VoteItem>) -> Option<VoteOutcome> {
    let mut buckets: HashMap<String, VoteBucket> = HashMap::new();
    for item in items {
        let key = item.key;
        let weight = item.weight;
        let priority = item.priority;
        let label = item.label.trim().to_string();
        if key.is_empty() || weight <= 0.0 {
            continue;
        }
        let entry = buckets.entry(key).or_insert_with(|| VoteBucket {
            score: 0.0,
            best_priority: priority,
            label: String::new(),
            label_weight: 0.0,
            label_priority: u8::MAX,
        });
        entry.score += weight;
        entry.best_priority = entry.best_priority.min(priority);
        if label.is_empty() {
            continue;
        }
        let current_is_cjk = has_cjk(&entry.label);
        let new_is_cjk = has_cjk(&label);
        let label_better = if entry.label.is_empty() {
            true
        } else if new_is_cjk != current_is_cjk {
            new_is_cjk
        } else {
            weight > entry.label_weight + 1e-9
                || ((weight - entry.label_weight).abs() <= 1e-9
                    && priority < entry.label_priority)
        };
        if label_better {
            entry.label = label;
            entry.label_weight = weight;
            entry.label_priority = priority;
        }
    }
    let (key, bucket) = buckets.into_iter().max_by(|(key_a, a), (key_b, b)| {
        a.score
            .total_cmp(&b.score)
            .then_with(|| b.best_priority.cmp(&a.best_priority))
            .then_with(|| key_b.cmp(key_a))
    })?;
    let label = if bucket.label.is_empty() {
        key.clone()
    } else {
        bucket.label
    };
    Some(VoteOutcome { key, label })
}

fn place_vote_items(
    candidates: &[GeoCandidate],
    weights: &[f64],
    extract: fn(&IpGeoInfo) -> Option<&str>,
    normalize: fn(&str) -> String,
) -> Vec<VoteItem> {
    let mut items = Vec::new();
    for (idx, candidate) in candidates.iter().enumerate() {
        let weight = weights[idx];
        if weight <= 0.0 {
            continue;
        }
        let Some(raw) = extract(&candidate.info) else {
            continue;
        };
        let key = normalize(raw);
        if key.is_empty() {
            continue;
        }
        items.push(VoteItem {
            key,
            label: raw.trim().to_string(),
            weight,
            priority: candidate.provider.priority(),
        });
    }
    items
}

fn is_legacy_online_source(source: Option<&str>) -> bool {
    let Some(source) = source.map(str::trim).filter(|value| !value.is_empty()) else {
        return true;
    };
    if source.starts_with("consensus:") || source.starts_with("local:") || source == "local" {
        return false;
    }
    matches!(
        source.to_ascii_lowercase().as_str(),
        "ipwhois" | "ip2location" | "ipinfo" | "ip.sb" | "geojs"
    )
}

fn merge_geo_candidates(key: &str, mut candidates: Vec<GeoCandidate>) -> Option<IpGeoInfo> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|candidate| candidate.provider.priority());

    let country_items = candidates
        .iter()
        .filter_map(|candidate| {
            let key = normalize_country_key(&candidate.info)?;
            let mut weight = candidate.provider.weight();
            if key.starts_with("name:") {
                weight *= 0.75;
            }
            Some(VoteItem {
                key,
                label: candidate.info.country.clone().unwrap_or_default(),
                weight,
                priority: candidate.provider.priority(),
            })
        })
        .collect();
    let country_outcome = weighted_vote(country_items);
    let country_key = country_outcome.as_ref().map(|outcome| outcome.key.as_str());
    let (country_code, country) = match country_outcome.as_ref() {
        Some(outcome) => {
            let code = outcome.key.strip_prefix("code:").map(str::to_string);
            let name = if outcome.label == outcome.key {
                None
            } else {
                Some(outcome.label.clone())
            };
            (code, name)
        }
        None => (None, None),
    };

    let asn_items = candidates
        .iter()
        .filter_map(|candidate| {
            let asn = candidate.info.asn?;
            let country_factor = match country_key {
                Some(winner) => match normalize_country_key(&candidate.info) {
                    Some(key) if key == winner => 1.0,
                    Some(_) => 0.35,
                    None => 0.8,
                },
                None => 1.0,
            };
            Some(VoteItem {
                key: asn.to_string(),
                label: String::new(),
                weight: candidate.provider.weight() * country_factor,
                priority: candidate.provider.priority(),
            })
        })
        .collect();
    let winning_asn = weighted_vote(asn_items)
        .and_then(|outcome| outcome.key.parse::<u32>().ok());

    let base_weights: Vec<f64> = candidates
        .iter()
        .map(|candidate| {
            let country_factor = match country_key {
                Some(winner) => match normalize_country_key(&candidate.info) {
                    Some(key) if key == winner => 1.0,
                    Some(_) => 0.0,
                    None => 0.5,
                },
                None => 1.0,
            };
            let asn_factor = match (winning_asn, candidate.info.asn) {
                (Some(win), Some(asn)) if asn == win => 1.0,
                (Some(_), Some(_)) => 0.35,
                (Some(_), None) => 0.8,
                (None, _) => 1.0,
            };
            candidate.provider.weight() * country_factor * asn_factor
        })
        .collect();

    let center = consensus_geo_center(&candidates, &base_weights);
    let effective_weights: Vec<f64> = candidates
        .iter()
        .enumerate()
        .map(|(idx, candidate)| {
            let base = base_weights[idx];
            if base <= 0.0 {
                return 0.0;
            }
            base * geo_proximity_factor(candidate.coord, center)
        })
        .collect();

    let region_vote = weighted_vote(place_vote_items(
        &candidates,
        &effective_weights,
        |info| info.region.as_deref(),
        normalize_place_key,
    ));
    let city_vote = weighted_vote(place_vote_items(
        &candidates,
        &effective_weights,
        |info| info.city.as_deref(),
        normalize_place_key,
    ));

    let localized = candidates
        .iter()
        .enumerate()
        .filter(|(idx, candidate)| {
            let has_localized_name = candidate.info.region.as_deref().is_some_and(has_cjk)
                || candidate.info.city.as_deref().is_some_and(has_cjk);
            let asn_ok = winning_asn.is_none_or(|win| {
                candidate.info.asn.is_none() || candidate.info.asn == Some(win)
            });
            effective_weights[*idx] > 0.0
                && geo_proximity_factor(candidate.coord, center) >= 0.999
                && asn_ok
                && has_localized_name
        })
        .max_by(|(idx_a, a), (idx_b, b)| {
            effective_weights[*idx_a]
                .total_cmp(&effective_weights[*idx_b])
                .then_with(|| b.provider.priority().cmp(&a.provider.priority()))
        })
        .map(|(_, candidate)| candidate);

    let region = localized
        .and_then(|candidate| {
            candidate
                .info
                .region
                .clone()
                .filter(|value| has_cjk(value))
        })
        .or_else(|| region_vote.map(|outcome| outcome.label));
    let city = localized
        .and_then(|candidate| {
            candidate
                .info
                .city
                .clone()
                .filter(|value| has_cjk(value))
        })
        .or_else(|| city_vote.map(|outcome| outcome.label));

    let mut timezone_items = place_vote_items(
        &candidates,
        &effective_weights,
        |info| info.timezone.as_deref(),
        normalize_timezone_key,
    );
    for item in &mut timezone_items {
        if is_timezone_offset(&item.label) {
            item.weight *= 0.25;
        }
    }
    let timezone = weighted_vote(timezone_items).map(|outcome| outcome.label);

    let postal_code = weighted_vote(place_vote_items(
        &candidates,
        &effective_weights,
        |info| info.postal_code.as_deref(),
        normalize_postal_key,
    ))
    .map(|outcome| outcome.label);

    let mut best_contact: Option<(f64, u8, Option<String>, Option<String>)> = None;
    for (idx, candidate) in candidates.iter().enumerate() {
        let weight = effective_weights[idx];
        if weight <= 0.0 || (candidate.info.organization.is_none() && candidate.info.isp.is_none()) {
            continue;
        }
        let mut score = weight;
        if winning_asn.is_some() && candidate.info.asn == winning_asn {
            score += 1.5;
        }
        let better = match &best_contact {
            Some((best_score, best_priority, _, _)) => {
                score > best_score + 1e-9
                    || ((score - best_score).abs() <= 1e-9
                        && candidate.provider.priority() < *best_priority)
            }
            None => true,
        };
        if better {
            let organization = candidate
                .info
                .organization
                .clone()
                .or_else(|| candidate.info.isp.clone());
            let isp = candidate
                .info
                .isp
                .clone()
                .or_else(|| candidate.info.organization.clone());
            best_contact = Some((score, candidate.provider.priority(), isp, organization));
        }
    }
    let (isp, organization) = match best_contact {
        Some((_, _, isp, organization)) => (isp, organization),
        None => (None, None),
    };

    let mut consensus_providers: Vec<&'static str> = candidates
        .iter()
        .enumerate()
        .filter(|(idx, candidate)| {
            let asn_ok = winning_asn.is_none_or(|win| {
                candidate.info.asn.is_none() || candidate.info.asn == Some(win)
            });
            base_weights[*idx] > 0.0
                && geo_proximity_factor(candidate.coord, center) >= 0.999
                && asn_ok
        })
        .map(|(_, candidate)| candidate.provider.name())
        .collect();
    consensus_providers.sort_by_key(|name| {
        GeoProvider::ALL
            .iter()
            .find(|provider| provider.name() == *name)
            .map_or(u8::MAX, |provider| provider.priority())
    });
    consensus_providers.dedup();
    let source = format!("consensus:{}", consensus_providers.join("+"));

    build_geo(
        key,
        &source,
        country,
        country_code,
        region,
        city,
        isp,
        organization,
        winning_asn,
        timezone,
        postal_code,
    )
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

    fn test_candidate(
        provider: GeoProvider,
        country: Option<&str>,
        country_code: &str,
        region: &str,
        city: &str,
        asn: u32,
        coord: Option<(f64, f64)>,
    ) -> GeoCandidate {
        GeoCandidate {
            provider,
            info: IpGeoInfo {
                ip: "223.5.5.5".into(),
                country: country.map(str::to_string),
                country_code: Some(country_code.to_string()),
                region: Some(region.to_string()),
                city: Some(city.to_string()),
                asn: Some(asn),
                source: Some(provider.name().to_string()),
                ..Default::default()
            },
            coord: coord.map(|(lat, lon)| GeoCoord { lat, lon }),
        }
    }

    #[test]
    fn consensus_prefers_weighted_majority_and_keeps_chinese_place_names() {
        let candidates = vec![
            test_candidate(
                GeoProvider::IpWhoIs,
                Some("中国"),
                "CN",
                "浙江省",
                "杭州",
                45102,
                Some((30.2936, 120.1614)),
            ),
            test_candidate(
                GeoProvider::Ip2Location,
                Some("China"),
                "CN",
                "Zhejiang",
                "Hangzhou",
                45102,
                Some((30.29365, 120.16158)),
            ),
            test_candidate(
                GeoProvider::IpInfo,
                None,
                "CN",
                "Zhejiang",
                "Hangzhou",
                45102,
                Some((30.2936, 120.1614)),
            ),
            test_candidate(
                GeoProvider::IpSb,
                Some("Australia"),
                "AU",
                "New South Wales",
                "Sydney",
                13335,
                Some((-33.8688, 151.209)),
            ),
        ];
        let info = merge_geo_candidates("223.5.5.5", candidates).unwrap();
        assert_eq!(info.country_code.as_deref(), Some("CN"));
        assert_eq!(info.country.as_deref(), Some("中国"));
        assert_eq!(info.region.as_deref(), Some("浙江省"));
        assert_eq!(info.city.as_deref(), Some("杭州"));
        assert_eq!(info.asn, Some(45102));
        assert_eq!(
            info.source.as_deref(),
            Some("consensus:ipinfo+ip2location+ipwhois")
        );
    }

    #[test]
    fn consensus_rejects_geographic_outlier_even_when_localized() {
        let candidates = vec![
            test_candidate(
                GeoProvider::IpWhoIs,
                Some("中国"),
                "CN",
                "北京市",
                "北京",
                45102,
                Some((39.9042, 116.4074)),
            ),
            test_candidate(
                GeoProvider::Ip2Location,
                Some("China"),
                "CN",
                "Zhejiang",
                "Hangzhou",
                45102,
                Some((30.29365, 120.16158)),
            ),
            test_candidate(
                GeoProvider::IpInfo,
                None,
                "CN",
                "Zhejiang",
                "Hangzhou",
                45102,
                Some((30.2936, 120.1614)),
            ),
            test_candidate(
                GeoProvider::GeoJs,
                Some("China"),
                "CN",
                "Zhejiang",
                "Hangzhou",
                45102,
                None,
            ),
        ];
        let info = merge_geo_candidates("223.5.5.5", candidates).unwrap();
        assert_eq!(info.country.as_deref(), Some("中国"));
        assert_eq!(info.region.as_deref(), Some("Zhejiang"));
        assert_eq!(info.city.as_deref(), Some("Hangzhou"));
        assert_eq!(
            info.source.as_deref(),
            Some("consensus:ipinfo+ip2location+geojs")
        );
    }

    #[test]
    fn consensus_discounts_country_and_asn_mismatches() {
        let candidates = vec![
            test_candidate(
                GeoProvider::IpInfo,
                Some("United States"),
                "US",
                "California",
                "Mountain View",
                15169,
                Some((37.386, -122.0838)),
            ),
            test_candidate(
                GeoProvider::Ip2Location,
                Some("United States"),
                "US",
                "California",
                "Mountain View",
                15169,
                Some((37.3861, -122.0839)),
            ),
            test_candidate(
                GeoProvider::GeoJs,
                Some("Canada"),
                "CA",
                "Ontario",
                "Toronto",
                99999,
                Some((43.6532, -79.3832)),
            ),
        ];
        let info = merge_geo_candidates("8.8.8.8", candidates).unwrap();
        assert_eq!(info.country_code.as_deref(), Some("US"));
        assert_eq!(info.asn, Some(15169));
        assert_eq!(info.region.as_deref(), Some("California"));
        assert_eq!(info.city.as_deref(), Some("Mountain View"));
        assert_eq!(
            info.source.as_deref(),
            Some("consensus:ipinfo+ip2location")
        );
    }

    #[test]
    fn consensus_breaks_equal_weight_ties_deterministically() {
        let candidates = vec![
            test_candidate(
                GeoProvider::Ip2Location,
                Some("China"),
                "CN",
                "Guangdong",
                "Shenzhen",
                45102,
                None,
            ),
            test_candidate(
                GeoProvider::IpInfo,
                None,
                "CN",
                "Zhejiang",
                "Hangzhou",
                45102,
                None,
            ),
        ];
        let info = merge_geo_candidates("223.5.5.5", candidates).unwrap();
        assert_eq!(info.region.as_deref(), Some("Zhejiang"));
        assert_eq!(info.city.as_deref(), Some("Hangzhou"));
        assert_eq!(info.source.as_deref(), Some("consensus:ipinfo+ip2location"));
    }

    #[test]
    fn place_and_country_keys_normalize_suffixes_and_aliases() {
        assert_eq!(normalize_place_key(" 浙江省 "), "浙江");
        assert_eq!(normalize_place_key("杭州市"), "杭州");
        assert_eq!(normalize_place_key("  New   York  "), "new york");
        assert_eq!(normalize_place_key("沙市"), "沙市");
        let code_info = IpGeoInfo {
            country_code: Some("uk".into()),
            ..Default::default()
        };
        assert_eq!(
            normalize_country_key(&code_info).as_deref(),
            Some("code:GB")
        );
        let name_info = IpGeoInfo {
            country: Some("中国".into()),
            ..Default::default()
        };
        assert_eq!(
            normalize_country_key(&name_info).as_deref(),
            Some("name:中国")
        );
    }

    #[test]
    fn detects_legacy_online_geo_sources() {
        for source in [
            None,
            Some(""),
            Some("ipwhois"),
            Some("ipinfo"),
            Some("ip2location"),
            Some("ip.sb"),
            Some("geojs"),
            Some("IPINFO"),
        ] {
            assert!(is_legacy_online_source(source), "source={source:?}");
        }
        for source in [
            Some("consensus:ipinfo+ip2location"),
            Some("local:mmdb"),
            Some("local"),
            Some("custom"),
        ] {
            assert!(!is_legacy_online_source(source), "source={source:?}");
        }
    }

    #[test]
    fn parses_provider_coordinates() {
        let ipinfo = json!({"loc": "30.2936,120.1614"});
        let coord = parse_geo_coordinate(&ipinfo, GeoProvider::IpInfo).unwrap();
        assert!((coord.lat - 30.2936).abs() < 1e-6);
        assert!((coord.lon - 120.1614).abs() < 1e-6);

        let geojs = json!({"latitude": "30.2943", "longitude": "120.1663"});
        assert!(parse_geo_coordinate(&geojs, GeoProvider::GeoJs).is_some());

        let missing = json!({"latitude": "nil", "longitude": "nil"});
        assert!(parse_geo_coordinate(&missing, GeoProvider::GeoJs).is_none());

        let zero = json!({"latitude": 0, "longitude": 0});
        assert!(parse_geo_coordinate(&zero, GeoProvider::IpWhoIs).is_none());
    }

    #[test]
    fn consensus_handles_anycast_city_outlier_and_timezone_offsets() {
        let mut candidates = vec![
            test_candidate(
                GeoProvider::IpWhoIs,
                Some("澳大利亚"),
                "AU",
                "昆士蘭州",
                "布里斯班",
                13335,
                Some((-27.4679, 153.0281)),
            ),
            test_candidate(
                GeoProvider::Ip2Location,
                Some("Australia"),
                "AU",
                "Queensland",
                "South Brisbane",
                13335,
                Some((-27.4833, 153.0167)),
            ),
            test_candidate(
                GeoProvider::IpInfo,
                None,
                "AU",
                "Queensland",
                "Brisbane",
                13335,
                Some((-27.4679, 153.0281)),
            ),
            test_candidate(
                GeoProvider::IpSb,
                Some("Australia"),
                "AU",
                "New South Wales",
                "Sydney",
                13335,
                Some((-33.8688, 151.209)),
            ),
        ];
        candidates[0].info.timezone = Some("Australia/Brisbane".into());
        candidates[0].info.organization = Some("Apnic Research And Development".into());
        candidates[0].info.isp = Some("Cloudflare, Inc.".into());
        candidates[1].info.timezone = Some("+10:00".into());
        candidates[1].info.organization = Some("CloudFlare Inc".into());
        candidates[2].info.timezone = Some("Australia/Brisbane".into());
        candidates[2].info.organization = Some("Cloudflare, Inc.".into());
        candidates[3].info.organization = Some("Cloudflare".into());
        candidates[3].info.isp = Some("Cloudflare".into());

        let info = merge_geo_candidates("1.1.1.1", candidates).unwrap();
        assert_eq!(info.country_code.as_deref(), Some("AU"));
        assert_eq!(info.country.as_deref(), Some("澳大利亚"));
        assert_eq!(info.region.as_deref(), Some("昆士蘭州"));
        assert_eq!(info.city.as_deref(), Some("布里斯班"));
        assert_eq!(info.asn, Some(13335));
        assert_eq!(info.timezone.as_deref(), Some("Australia/Brisbane"));
        assert_eq!(info.organization.as_deref(), Some("Cloudflare, Inc."));
        assert_eq!(info.source.as_deref(), Some("consensus:ipinfo+ip2location+ipwhois"));
    }

    #[tokio::test]
    async fn legacy_online_cache_falls_back_when_refresh_cannot_resolve() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        let legacy = IpGeoInfo {
            ip: "81.2.69.142".into(),
            country: Some("United Kingdom".into()),
            country_code: Some("GB".into()),
            region: Some("England".into()),
            city: Some("London".into()),
            asn: Some(20712),
            source: Some("ipinfo".into()),
            ..Default::default()
        };
        db.save_ip_geo("81.2.69.142", &legacy, now_ms()).unwrap();
        let resolver = IpGeoResolver::new(db.clone(), Client::new());
        let results = resolver
            .resolve_many(&["81.2.69.142".into()], "local", "")
            .await;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].source.as_deref(), Some("ipinfo"));
        assert_eq!(results[0].city.as_deref(), Some("London"));

        let consensus = IpGeoInfo {
            ip: "81.2.69.142".into(),
            country_code: Some("GB".into()),
            source: Some("consensus:ipinfo+ip2location".into()),
            ..legacy
        };
        db.save_ip_geo("81.2.69.142", &consensus, now_ms()).unwrap();
        let results = resolver
            .resolve_many(&["81.2.69.142".into()], "local", "")
            .await;
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].source.as_deref(),
            Some("consensus:ipinfo+ip2location")
        );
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
