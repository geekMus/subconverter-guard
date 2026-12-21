use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::process::Child;
use tokio::sync::Mutex as AsyncMutex;

use crate::app::AppState;
use crate::db::now_ms;
use crate::models::{BackendCapabilities, BackendRecord};
use crate::upstream::{Backend, decrypt_token, encrypt_token};

static RELEASE_COUNTER: AtomicU64 = AtomicU64::new(1);
static DIRECT_HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

/// HTTP client that never uses system/env proxies. Used for Docker API, container/process
/// health checks and adapter calls on private container networks.
pub(crate) fn direct_http() -> reqwest::Client {
    DIRECT_HTTP
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .pool_max_idle_per_host(16)
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone()
}

const CONVERTER_SETTINGS_KEY: &str = "converterSettings";
const HEALTH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BINARY_BYTES: usize = 256 * 1024 * 1024;
const DEFAULT_UPDATE_INTERVAL_SEC: u64 = 3600;

#[derive(Debug, Clone)]
pub struct ConverterRecord {
    pub id: i64,
    pub name: String,
    pub engine: String,
    pub driver: String,
    pub status: String,
    pub container_id: String,
    pub container_name: String,
    pub image: String,
    pub image_id: String,
    pub current_digest: String,
    pub previous_image: String,
    pub previous_digest: String,
    pub previous_image_id: String,
    pub port: u16,
    pub command: String,
    pub args_json: String,
    pub env_json: String,
    pub docker_config_json: String,
    pub binary_url: String,
    pub binary_sha256: String,
    pub binary_path: String,
    pub previous_command: String,
    pub previous_binary_path: String,
    pub health_url: String,
    pub backend_id: Option<i64>,
    pub auto_update: bool,
    pub update_interval_sec: u64,
    pub last_checked_at: Option<i64>,
    pub last_update_at: Option<i64>,
    pub last_error: String,
    pub message: String,
    pub capabilities_json: String,
    pub token: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ConverterRecord {
    fn new(name: &str, engine: &str, driver: &str) -> Self {
        Self {
            id: 0,
            name: name.into(),
            engine: engine.into(),
            driver: driver.into(),
            status: "stopped".into(),
            container_id: String::new(),
            container_name: String::new(),
            image: String::new(),
            image_id: String::new(),
            current_digest: String::new(),
            previous_image: String::new(),
            previous_digest: String::new(),
            previous_image_id: String::new(),
            port: 0,
            command: String::new(),
            args_json: "[]".into(),
            env_json: "{}".into(),
            docker_config_json: "{}".into(),
            binary_url: String::new(),
            binary_sha256: String::new(),
            binary_path: String::new(),
            previous_command: String::new(),
            previous_binary_path: String::new(),
            health_url: String::new(),
            backend_id: None,
            auto_update: false,
            update_interval_sec: DEFAULT_UPDATE_INTERVAL_SEC,
            last_checked_at: None,
            last_update_at: None,
            last_error: String::new(),
            message: String::new(),
            capabilities_json: "{}".into(),
            token: String::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn capabilities(&self) -> BackendCapabilities {
        serde_json::from_str::<BackendCapabilities>(&self.capabilities_json)
            .unwrap_or_default()
            .normalized()
    }

    fn set_capabilities(&mut self, caps: BackendCapabilities) {
        self.capabilities_json =
            serde_json::to_string(&caps.normalized()).unwrap_or_else(|_| "{}".into());
    }

    fn args(&self) -> Vec<String> {
        serde_json::from_str(&self.args_json).unwrap_or_default()
    }

    fn env(&self) -> HashMap<String, String> {
        serde_json::from_str(&self.env_json).unwrap_or_default()
    }

    fn docker_config(&self) -> DockerConfig {
        serde_json::from_str::<DockerConfig>(&self.docker_config_json)
            .unwrap_or_default()
            .normalized()
    }

    fn set_docker_config(&mut self, cfg: &DockerConfig) {
        self.docker_config_json =
            serde_json::to_string(&cfg.normalized()).unwrap_or_else(|_| "{}".into());
    }
}

#[derive(Clone, Default)]
pub struct ConverterService {
    pub ops: Arc<AsyncMutex<()>>,
    pub children: Arc<AsyncMutex<HashMap<i64, Child>>>,
}

impl ConverterService {
    pub fn new() -> Self {
        Self::default()
    }
}

pub const DEFAULT_RESTART_POLICY: &str = "unless-stopped";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DockerMount {
    pub source: String,
    pub target: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DockerPortMapping {
    pub host_ip: String,
    pub host_port: Option<u16>,
    pub container_port: u16,
    pub protocol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DockerExtraHost {
    pub host: String,
    pub ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DockerConfig {
    pub network: String,
    pub mounts: Vec<DockerMount>,
    pub ports: Vec<DockerPortMapping>,
    pub dns: Vec<String>,
    pub extra_hosts: Vec<DockerExtraHost>,
    pub restart_policy: String,
}

impl Default for DockerConfig {
    fn default() -> Self {
        Self {
            network: String::new(),
            mounts: Vec::new(),
            ports: Vec::new(),
            dns: Vec::new(),
            extra_hosts: Vec::new(),
            restart_policy: DEFAULT_RESTART_POLICY.into(),
        }
    }
}

impl DockerConfig {
    pub fn normalized(&self) -> Self {
        let mut cfg = self.clone();
        cfg.network = cfg.network.trim().to_string();
        cfg.restart_policy = cfg.restart_policy.trim().to_ascii_lowercase();
        if cfg.restart_policy.is_empty() {
            cfg.restart_policy = DEFAULT_RESTART_POLICY.into();
        }
        cfg
    }
}

fn normalize_docker_config(raw: DockerConfig) -> Result<DockerConfig, String> {
    let mut cfg = raw.normalized();
    if cfg.network.len() > 80
        || !cfg
            .network
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err("Docker 网络名称格式无效".into());
    }
    if matches!(cfg.network.as_str(), "host" | "none") {
        return Err("Docker 网络不支持 host 或 none 模式，请选择可分配容器 IP 的网络".into());
    }
    if cfg.mounts.len() > 16 {
        return Err("挂载目录数量不能超过 16 个".into());
    }
    let mut mount_targets = std::collections::HashSet::new();
    for (index, mount) in cfg.mounts.iter_mut().enumerate() {
        mount.source = mount.source.trim().to_string();
        mount.target = mount.target.trim().to_string();
        let label = format!("挂载 #{}", index + 1);
        if mount.source.is_empty()
            || mount.source.len() > 512
            || mount.source.chars().any(|ch| ch.is_control() || ch == ':')
        {
            return Err(format!("{label} 的宿主机路径或卷名无效"));
        }
        if mount.target.is_empty()
            || mount.target.len() > 512
            || mount.target == "/"
            || !mount.target.starts_with('/')
            || mount.target.chars().any(|ch| ch.is_control() || ch == ':')
        {
            return Err(format!("{label} 的容器内路径需为以 / 开头的绝对路径"));
        }
        if !mount_targets.insert(mount.target.clone()) {
            return Err(format!("{label} 的容器内路径重复：{}", mount.target));
        }
    }
    if cfg.ports.len() > 32 {
        return Err("端口映射数量不能超过 32 个".into());
    }
    for (index, port) in cfg.ports.iter_mut().enumerate() {
        port.host_ip = port.host_ip.trim().to_string();
        if !port.host_ip.is_empty() && port.host_ip.parse::<std::net::IpAddr>().is_err() {
            return Err(format!("端口映射 #{} 的宿主机 IP 无效", index + 1));
        }
        port.protocol = if port.protocol.trim().is_empty() {
            "tcp".into()
        } else {
            port.protocol.trim().to_ascii_lowercase()
        };
        if !matches!(port.protocol.as_str(), "tcp" | "udp") {
            return Err(format!("端口映射 #{} 的协议仅支持 tcp 或 udp", index + 1));
        }
        if port.container_port == 0 {
            return Err(format!("端口映射 #{} 的容器端口无效", index + 1));
        }
        if port.host_port == Some(0) {
            port.host_port = None;
        }
    }
    let mut dns = Vec::new();
    for item in cfg.dns {
        let value = item.trim();
        if value.is_empty() {
            continue;
        }
        if value.parse::<std::net::IpAddr>().is_err() {
            return Err(format!("DNS 地址无效：{value}"));
        }
        if !dns.iter().any(|existing| existing == value) {
            dns.push(value.to_string());
        }
    }
    if dns.len() > 8 {
        return Err("DNS 地址数量不能超过 8 个".into());
    }
    cfg.dns = dns;
    if cfg.extra_hosts.len() > 16 {
        return Err("额外 Hosts 数量不能超过 16 个".into());
    }
    for (index, host) in cfg.extra_hosts.iter_mut().enumerate() {
        host.host = host.host.trim().to_string();
        host.ip = host.ip.trim().to_string();
        let host_valid = !host.host.is_empty()
            && host.host.len() <= 253
            && host
                .host
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'));
        if !host_valid {
            return Err(format!("额外 Hosts #{} 的主机名无效", index + 1));
        }
        let ip_valid = host.ip.eq_ignore_ascii_case("host-gateway")
            || host.ip.parse::<std::net::IpAddr>().is_ok();
        if !ip_valid {
            return Err(format!("额外 Hosts #{} 的 IP 无效（可使用 IP 或 host-gateway）", index + 1));
        }
    }
    cfg.restart_policy = match cfg.restart_policy.as_str() {
        "" => DEFAULT_RESTART_POLICY.into(),
        "no" | "always" | "unless-stopped" | "on-failure" => cfg.restart_policy.clone(),
        _ => return Err("重启策略仅支持 no、on-failure、always、unless-stopped".into()),
    };
    Ok(cfg)
}

fn has_fixed_host_ports(cfg: &DockerConfig) -> bool {
    cfg.ports
        .iter()
        .any(|port| port.host_port.is_some_and(|value| value > 0))
}

fn docker_mount_spec(mount: &DockerMount) -> String {
    format!(
        "{}:{}:{}",
        mount.source.trim(),
        mount.target.trim(),
        if mount.read_only { "ro" } else { "rw" }
    )
}

fn build_container_create_body(
    inst: &ConverterRecord,
    image_id: &str,
    container_name: &str,
    network: &str,
    plain_token: &str,
) -> Value {
    let cfg = inst.docker_config();
    let mut env_pairs = inst.env();
    if inst.engine == "adapter" && !plain_token.is_empty() {
        env_pairs.insert("SUBGATE_ADAPTER_TOKEN".into(), plain_token.to_string());
    }
    env_pairs.insert("SUBGATE_MANAGED_INSTANCE".into(), inst.name.clone());
    let mut env_vec: Vec<String> = env_pairs
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    env_vec.sort();
    let mut exposed = serde_json::Map::new();
    exposed.insert(format!("{}/tcp", inst.port), json!({}));
    let mut port_bindings: serde_json::Map<String, Value> = serde_json::Map::new();
    for mapping in &cfg.ports {
        let protocol = if mapping.protocol.is_empty() {
            "tcp"
        } else {
            mapping.protocol.as_str()
        };
        let key = format!("{}/{}", mapping.container_port, protocol);
        exposed.insert(key.clone(), json!({}));
        let binding = json!({
            "HostIp": mapping.host_ip,
            "HostPort": mapping.host_port.map(|port| port.to_string()).unwrap_or_default(),
        });
        if let Some(items) = port_bindings
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
        {
            items.push(binding);
        }
    }
    let mut host_config = json!({
        "NetworkMode": network,
        "RestartPolicy": { "Name": cfg.restart_policy },
    });
    if let Some(obj) = host_config.as_object_mut() {
        if !cfg.mounts.is_empty() {
            obj.insert(
                "Binds".into(),
                json!(cfg.mounts.iter().map(docker_mount_spec).collect::<Vec<_>>()),
            );
        }
        if !port_bindings.is_empty() {
            obj.insert("PortBindings".into(), Value::Object(port_bindings));
        }
        if !cfg.dns.is_empty() {
            obj.insert("DNS".into(), json!(cfg.dns));
        }
        if !cfg.extra_hosts.is_empty() {
            obj.insert(
                "ExtraHosts".into(),
                json!(
                    cfg.extra_hosts
                        .iter()
                        .map(|host| format!("{}:{}", host.host, host.ip))
                        .collect::<Vec<_>>()
                ),
            );
        }
    }
    json!({
        "Image": image_id,
        "Env": env_vec,
        "Labels": {
            "subgate.managed": "true",
            "subgate.instance": inst.id.to_string(),
            "subgate.engine": inst.engine,
            "subgate.port": inst.port.to_string(),
        },
        "ExposedPorts": Value::Object(exposed),
        "HostConfig": host_config,
        "NetworkingConfig": {
            "EndpointsConfig": { network: { "Aliases": [container_name] } }
        }
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConverterSettings {
    pub docker_api_url: String,
    pub docker_network: String,
}

impl Default for ConverterSettings {
    fn default() -> Self {
        Self {
            docker_api_url: String::new(),
            docker_network: String::new(),
        }
    }
}

impl ConverterSettings {
    fn normalized(self) -> Self {
        Self {
            docker_api_url: self.docker_api_url.trim().trim_end_matches('/').to_string(),
            docker_network: self.docker_network.trim().to_string(),
        }
    }
}

fn effective_settings(state: &AppState) -> ConverterSettings {
    match state
        .db
        .get_app_setting(CONVERTER_SETTINGS_KEY)
        .and_then(|raw| serde_json::from_str::<ConverterSettings>(&raw).ok())
    {
        Some(settings) => settings.normalized(),
        None => ConverterSettings {
            docker_api_url: state.config.docker_api_url.clone(),
            docker_network: state.config.docker_network.clone(),
        }
        .normalized(),
    }
}

pub fn catalog() -> Vec<Value> {
    let sub_caps = crate::routing::default_capabilities_for_engine("subconverter")
        .unwrap_or_default()
        .normalized();
    vec![
        json!({
            "id": "subconverter",
            "name": "subconverter 官方镜像",
            "description": "官方镜像，支持 Clash / Surge / V2Ray / Sing-box 等格式转换。",
            "driver": "docker",
            "engine": "subconverter",
            "protocol": "subconverter",
            "image": "tindy2013/subconverter:latest",
            "defaultPort": 25500,
            "containerPort": 25500,
            "healthPath": "/version",
            "targets": sub_caps.targets,
            "features": sub_caps.features,
            "multiInstance": true,
            "editableCapabilities": true,
            "requiresImage": false,
            "docsUrl": "https://github.com/tindy2013/subconverter",
            "tags": ["docker", "内置推荐", "subconverter"],
        }),
        json!({
            "id": "adapter",
            "name": "通用转换器适配器（自定义镜像）",
            "description": "实现 Adapter 协议的任意镜像，可接入非 subconverter 引擎。",
            "driver": "docker",
            "engine": "adapter",
            "protocol": "adapter",
            "image": "",
            "defaultPort": 8080,
            "containerPort": 8080,
            "healthPath": "/version",
            "targets": [],
            "features": [],
            "multiInstance": true,
            "editableCapabilities": false,
            "requiresImage": true,
            "docsUrl": "https://github.com/geekMus/subgate",
            "tags": ["docker", "adapter", "自定义镜像"],
        }),
    ]
}

fn catalog_entry(engine: &str) -> Option<Value> {
    catalog().into_iter().find(|item| item["id"] == engine)
}

fn default_port_for_engine(engine: &str) -> u16 {
    if engine == "adapter" { 8080 } else { 25500 }
}

fn api_error(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

fn sanitize_converter_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if !(2..=40).contains(&name.chars().count()) {
        return Err("实例名称长度需为 2-40 个字符".into());
    }
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        || !name.chars().next().is_some_and(|ch| ch.is_ascii_alphanumeric())
    {
        return Err("实例名称仅允许字母、数字、连字符和下划线，且需以字母或数字开头".into());
    }
    Ok(name.to_string())
}

fn sanitize_image(raw: &str) -> Result<String, String> {
    let image = raw.trim();
    if image.is_empty() {
        return Err("镜像地址不能为空".into());
    }
    if image.len() > 255
        || !image.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '/' | ':' | '@')
        })
        || image.contains("..")
    {
        return Err("镜像地址格式无效".into());
    }
    Ok(image.to_string())
}

fn validate_http_url(raw: &str, field: &str) -> Result<String, String> {
    let value = raw.trim().trim_end_matches('/').to_string();
    if value.is_empty() {
        return Ok(value);
    }
    let parsed = url::Url::parse(&value).map_err(|_| format!("{field} 不是有效的 URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("{field} 仅支持 http:// 或 https:// 地址"));
    }
    Ok(value)
}

fn validate_env_map(env_map: &HashMap<String, String>) -> Result<(), String> {
    if env_map.len() > 32 {
        return Err("环境变量数量不能超过 32 个".into());
    }
    for (key, value) in env_map {
        let mut chars = key.chars();
        let valid_key = chars
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
            && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !valid_key || key.len() > 64 || value.len() > 1024 {
            return Err("环境变量名称或值无效".into());
        }
    }
    Ok(())
}

pub(crate) fn sha256_hex_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn container_url(ip: &str, port: u16) -> String {
    if ip.contains(':') && !ip.starts_with('[') {
        format!("http://[{ip}]:{port}")
    } else {
        format!("http://{ip}:{port}")
    }
}

fn managed_backend_name(instance_name: &str) -> String {
    format!("转换器:{instance_name}")
}

fn unique_suffix() -> String {
    let n = RELEASE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}{}", now_ms(), n % 1000)
}

fn strip_docker_log_headers(raw: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut framed = false;
    while i + 8 <= raw.len() {
        let stream = raw[i];
        if stream <= 2 && raw[i + 1] == 0 && raw[i + 2] == 0 && raw[i + 3] == 0 {
            let len = u32::from_be_bytes([raw[i + 4], raw[i + 5], raw[i + 6], raw[i + 7]]) as usize;
            if i + 8 + len > raw.len() {
                break;
            }
            out.extend_from_slice(&raw[i + 8..i + 8 + len]);
            i += 8 + len;
            framed = true;
        } else {
            break;
        }
    }
    if framed && i >= raw.len() {
        String::from_utf8_lossy(&out).into_owned()
    } else {
        String::from_utf8_lossy(raw).into_owned()
    }
}

fn tail_text(text: &str, tail: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(tail.max(1));
    lines[start..].join("\n")
}

fn parse_image_ref(image: &str) -> (String, String, String) {
    let cleaned = image.trim();
    let (registry, rest) = match cleaned.split_once('/') {
        Some((first, tail))
            if first.contains('.') || first.contains(':') || first == "localhost" =>
        {
            (first.to_string(), tail.to_string())
        }
        _ => ("docker.io".to_string(), cleaned.to_string()),
    };
    let (repo_part, tag) = match rest.rsplit_once(':') {
        Some((repo, tag)) if !tag.contains('/') => (repo.to_string(), tag.to_string()),
        _ => (rest.to_string(), "latest".to_string()),
    };
    let repo = if registry == "docker.io" && !repo_part.contains('/') {
        format!("library/{repo_part}")
    } else {
        repo_part
    };
    (registry, repo, tag)
}

fn parse_bearer_challenge(header: &str) -> Option<(String, Option<String>, Option<String>)> {
    let trimmed = header.trim();
    let rest = trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))?;
    let mut realm = None;
    let mut service = None;
    let mut scope = None;
    for part in rest.split(',') {
        let Some((key, value)) = part.trim().split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        match key.trim() {
            "realm" => realm = Some(value),
            "service" => service = Some(value),
            "scope" => scope = Some(value),
            _ => {}
        }
    }
    realm.map(|realm| (realm, service, scope))
}

fn qs(pairs: &[(&str, &str)]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        ser.append_pair(key, value);
    }
    ser.finish()
}

async fn resolve_registry_digest(http: &reqwest::Client, image: &str) -> Result<String, String> {
    let (registry, repo, tag) = parse_image_ref(image);
    let host = if registry == "docker.io" {
        "registry-1.docker.io".to_string()
    } else {
        registry.clone()
    };
    let manifest_url = format!("https://{host}/v2/{repo}/manifests/{tag}");
    let accept = "application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json";
    let mut token: Option<String> = None;
    if registry == "docker.io" {
        let token_url = format!(
            "https://auth.docker.io/token?{}",
            qs(&[
                ("service", "registry.docker.io"),
                ("scope", &format!("repository:{repo}:pull")),
            ])
        );
        let response = http
            .get(&token_url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|err| format!("获取镜像仓库令牌失败：{}", err.without_url()))?;
        if response.status().is_success() {
            let payload: Value = response.json().await.unwrap_or(Value::Null);
            token = payload
                .get("token")
                .or_else(|| payload.get("access_token"))
                .and_then(Value::as_str)
                .map(str::to_string);
        }
    }
    let mut response = {
        let mut builder = http
            .get(&manifest_url)
            .timeout(Duration::from_secs(12))
            .header("Accept", accept);
        if let Some(token) = &token {
            builder = builder.header("Authorization", format!("Bearer {token}"));
        }
        builder
            .send()
            .await
            .map_err(|err| format!("查询镜像仓库失败：{}", err.without_url()))?
    };
    if response.status() == 401 && token.is_none() {
        if let Some(challenge) = response
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .and_then(parse_bearer_challenge)
        {
            let (realm, service, scope) = challenge;
            let service = service.unwrap_or_default();
            let scope = scope.unwrap_or_else(|| format!("repository:{repo}:pull"));
            let pairs = [("service", service.as_str()), ("scope", scope.as_str())];
            let token_url = format!("{realm}?{}", qs(&pairs));
            if let Ok(token_res) = http
                .get(&token_url)
                .timeout(Duration::from_secs(10))
                .send()
                .await
                && token_res.status().is_success()
            {
                let payload: Value = token_res.json().await.unwrap_or(Value::Null);
                token = payload
                    .get("token")
                    .or_else(|| payload.get("access_token"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let mut builder = http
                    .get(&manifest_url)
                    .timeout(Duration::from_secs(12))
                    .header("Accept", accept);
                if let Some(token) = &token {
                    builder = builder.header("Authorization", format!("Bearer {token}"));
                }
                response = builder
                    .send()
                    .await
                    .map_err(|err| format!("查询镜像仓库失败：{}", err.without_url()))?;
            }
        }
    }
    if !response.status().is_success() {
        return Err(format!(
            "查询镜像仓库标签失败：HTTP {}（私有仓库请直接执行更新）",
            response.status().as_u16()
        ));
    }
    let header_digest = response
        .headers()
        .get("docker-content-digest")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let body = response.bytes().await.unwrap_or_default();
    Ok(header_digest.unwrap_or_else(|| format!("sha256:{}", sha256_hex_bytes(&body))))
}

struct DockerClient {
    base: String,
    prefix: String,
    http: reqwest::Client,
}

impl DockerClient {
    async fn connect(raw: &str, http: &reqwest::Client) -> Result<Self, String> {
        let mut base = raw.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err("未配置 Docker API 地址，请先在“转换器 → Docker 设置”中配置（推荐通过 docker-socket-proxy 暴露 HTTP 端点）".into());
        }
        if base.starts_with("unix://") {
            return Err("不支持直接连接 unix:// Docker socket，请通过受限制的 docker-socket-proxy 暴露 http:// 端点".into());
        }
        if base.starts_with("tcp://") {
            base = format!("http://{}", &base["tcp://".len()..]);
        } else if !base.starts_with("http://") && !base.starts_with("https://") {
            base = format!("http://{base}");
        }
        let parsed = url::Url::parse(&base).map_err(|_| "Docker API 地址格式无效".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Docker API 地址仅支持 http:// 或 https://".into());
        }
        let version: Value = http
            .get(format!("{base}/version"))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|err| format!("无法连接 Docker API（{base}）：{}", err.without_url()))?
            .json()
            .await
            .map_err(|err| format!("Docker API /version 响应无效：{err}"))?;
        let api_version = version
            .get("ApiVersion")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("1.41")
            .to_string();
        Ok(Self {
            base,
            prefix: format!("/v{api_version}"),
            http: http.clone(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}{}", self.base, self.prefix, path)
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        let response = self
            .http
            .get(self.url(path))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "Docker API 返回 HTTP {}：{}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        serde_json::from_str(&text).map_err(|err| format!("Docker API 响应 JSON 无效：{err}"))
    }

    async fn post_json(&self, path: &str, body: &Value, timeout_sec: u64) -> Result<Value, String> {
        let response = self
            .http
            .post(self.url(path))
            .timeout(Duration::from_secs(timeout_sec))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "Docker API 返回 HTTP {}：{}",
                status.as_u16(),
                text.chars().take(240).collect::<String>()
            ));
        }
        if text.trim().is_empty() {
            Ok(Value::Null)
        } else {
            Ok(serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text)))
        }
    }

    async fn post_empty(&self, path: &str, timeout_sec: u64) -> Result<(), String> {
        let response = self
            .http
            .post(self.url(path))
            .timeout(Duration::from_secs(timeout_sec))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        if status.as_u16() == 304 {
            return Ok(());
        }
        Err(format!(
            "Docker API 返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(200).collect::<String>()
        ))
    }

    async fn delete(&self, path: &str) -> Result<(), String> {
        let response = self
            .http
            .delete(self.url(path))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 404 {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        Err(format!(
            "Docker API 返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(200).collect::<String>()
        ))
    }

    async fn pull_image(&self, image: &str) -> Result<(), String> {
        let (_, repo, tag) = parse_image_ref(image);
        let full_repo = {
            let (registry, _, _) = parse_image_ref(image);
            if registry == "docker.io" {
                repo.strip_prefix("library/").unwrap_or(&repo).to_string()
            } else {
                format!("{registry}/{repo}")
            }
        };
        let url = self.url(&format!(
            "/images/create?{}",
            qs(&[("fromImage", &full_repo), ("tag", &tag)])
        ));
        let response = self
            .http
            .post(url)
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|err| format!("拉取镜像失败：{}", err.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "拉取镜像失败：HTTP {} {}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        for line in text.lines() {
            if let Ok(value) = serde_json::from_str::<Value>(line)
                && let Some(error) = value.get("error").and_then(Value::as_str)
            {
                return Err(format!("拉取镜像失败：{error}"));
            }
        }
        Ok(())
    }

    async fn inspect_image(&self, image: &str) -> Result<Value, String> {
        self.get_json(&format!("/images/{image}/json")).await
    }

    async fn ensure_image_id(&self, image: &str) -> Result<(String, bool), String> {
        if let Ok(info) = self.inspect_image(image).await {
            if let Some(id) = info.get("Id").and_then(Value::as_str).filter(|v| !v.is_empty()) {
                return Ok((id.to_string(), false));
            }
        }
        self.pull_image(image).await?;
        let info = self.inspect_image(image).await?;
        let id = info
            .get("Id")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "镜像拉取成功但无法获取镜像 ID".to_string())?;
        Ok((id.to_string(), true))
    }

    async fn distribution_digest(&self, image: &str) -> Result<Option<String>, String> {
        let info = self
            .get_json(&format!("/distribution/{image}/json"))
            .await?;
        let digest = info
            .pointer("/Descriptor/digest")
            .or_else(|| info.pointer("/Descriptor/Digest"))
            .or_else(|| info.get("Digest"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        Ok(digest)
    }

    async fn inspect_container(&self, id_or_name: &str) -> Result<Value, String> {
        self.get_json(&format!("/containers/{id_or_name}/json")).await
    }

    async fn start_container(&self, id: &str) -> Result<(), String> {
        self.post_empty(&format!("/containers/{id}/start"), 30).await
    }

    async fn stop_container(&self, id: &str) -> Result<(), String> {
        self.post_empty(&format!("/containers/{id}/stop"), 30).await
    }

    async fn remove_container(&self, id: &str) -> Result<(), String> {
        self.delete(&format!("/containers/{id}?force=true")).await
    }

    async fn container_logs(&self, id: &str, tail: u32) -> Result<String, String> {
        let url = self.url(&format!(
            "/containers/{id}/logs?{}",
            qs(&[
                ("stdout", "1"),
                ("stderr", "1"),
                ("timestamps", "1"),
                ("tail", &tail.to_string()),
            ])
        ));
        let response = self
            .http
            .get(url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| format!("获取容器日志失败：{}", err.without_url()))?;
        let status = response.status();
        let bytes = response.bytes().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("获取容器日志失败：HTTP {}", status.as_u16()));
        }
        Ok(strip_docker_log_headers(&bytes))
    }

    async fn list_networks(&self) -> Result<Vec<String>, String> {
        let value = self.get_json("/networks").await?;
        let names = value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("Name").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(names)
    }
}

async fn resolve_network(docker: &DockerClient, configured: &str) -> String {
    if !configured.trim().is_empty() {
        return configured.trim().to_string();
    }
    let hostname = std::env::var("HOSTNAME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        });
    if let Some(hostname) = hostname
        && let Ok(info) = docker.inspect_container(&hostname).await
        && let Some(networks) = info
            .pointer("/NetworkSettings/Networks")
            .and_then(Value::as_object)
        {
            if let Some(name) = networks
                .keys()
                .find(|name| name.as_str() != "host" && name.as_str() != "none")
            {
                return name.clone();
            }
        }
    "bridge".to_string()
}

fn instance_network_setting(inst: &ConverterRecord, settings: &ConverterSettings) -> String {
    let configured = inst.docker_config().network;
    if configured.is_empty() {
        settings.docker_network.clone()
    } else {
        configured
    }
}

async fn resolve_instance_network(
    docker: &DockerClient,
    inst: &ConverterRecord,
    settings: &ConverterSettings,
) -> String {
    resolve_network(docker, &instance_network_setting(inst, settings)).await
}

fn container_ip(info: &Value, network: &str) -> String {
    if let Some(ip) = info
        .pointer(&format!("/NetworkSettings/Networks/{network}/IPAddress"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        return ip.to_string();
    }
    if let Some(networks) = info
        .pointer("/NetworkSettings/Networks")
        .and_then(Value::as_object)
    {
        for network in networks.values() {
            if let Some(ip) = network
                .get("IPAddress")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                return ip.to_string();
            }
        }
    }
    info.pointer("/NetworkSettings/IPAddress")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

async fn docker_deps(state: &AppState) -> Result<(DockerClient, ConverterSettings), String> {
    let settings = effective_settings(state);
    let docker = DockerClient::connect(&settings.docker_api_url, &direct_http()).await?;
    Ok((docker, settings))
}

async fn resolve_remote_digest(
    docker: &DockerClient,
    http: &reqwest::Client,
    image: &str,
) -> Result<String, String> {
    if let Ok(Some(digest)) = docker.distribution_digest(image).await {
        return Ok(digest);
    }
    resolve_registry_digest(http, image).await
}

async fn wait_instance_healthy(
    http: &reqwest::Client,
    base_url: &str,
    engine: &str,
    token: &str,
    timeout: Duration,
) -> Result<String, String> {
    if base_url.trim().is_empty() {
        return Err("无法确定实例健康检查地址".into());
    }
    let started = Instant::now();
    let mut last_error = String::new();
    while started.elapsed() < timeout {
        let version_url = format!("{}/version", base_url.trim_end_matches('/'));
        match http
            .get(&version_url)
            .timeout(Duration::from_secs(3))
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => {
                let text = response.text().await.unwrap_or_default();
                let trimmed = text.trim();
                return Ok(if trimmed.is_empty() {
                    "unknown".into()
                } else {
                    trimmed.chars().take(120).collect()
                });
            }
            Ok(response) => {
                if engine == "adapter" && response.status().as_u16() == 404 {
                    // Some adapters may only expose /capabilities; probe that as a fallback.
                    let caps_url = format!("{}/capabilities", base_url.trim_end_matches('/'));
                    let mut builder = http
                        .get(&caps_url)
                        .timeout(Duration::from_secs(3))
                        .header("x-subgate-adapter", "1");
                    if !token.is_empty() {
                        builder = builder.header("x-subgate-token", token);
                    }
                    if let Ok(caps_res) = builder.send().await
                        && caps_res.status().is_success()
                    {
                        return Ok("adapter".into());
                    }
                }
                last_error = format!("HTTP {}", response.status().as_u16());
            }
            Err(err) => {
                last_error = err.without_url().to_string();
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    Err(format!(
        "健康检查超时（{}ms）：{}",
        timeout.as_millis(),
        last_error
    ))
}

async fn probe_instance_capabilities(
    state: &AppState,
    inst: &ConverterRecord,
    base_url: &str,
) -> Result<BackendCapabilities, String> {
    if inst.engine == "adapter" {
        let record = BackendRecord {
            id: 0,
            name: managed_backend_name(&inst.name),
            url: base_url.to_string(),
            token: inst.token.clone(),
            weight: 100,
            enabled: true,
            drain: false,
            timeout_ms: None,
            tags: String::new(),
            engine: inst.engine.clone(),
            capabilities: BackendCapabilities::default(),
            source: "managed".into(),
            created_at: 0,
            updated_at: 0,
        };
        let backend = Backend::from_record(record, state.config.secret_key.as_deref());
        let (_, capabilities) = crate::adapter::fetch_adapter_capabilities(&direct_http(), &backend)
            .await
            .map_err(|err| format!("适配器能力探测失败：{err}"))?;
        return Ok(capabilities.normalized());
    }
    let existing = inst.capabilities();
    if !existing.is_unconfigured() && existing.source != "adapter" {
        return Ok(existing);
    }
    let defaults = crate::routing::default_capabilities_for_engine(&inst.engine)
        .unwrap_or_else(|| {
            crate::routing::default_capabilities_for_engine("subconverter").unwrap_or_default()
        })
        .normalized();
    Ok(defaults)
}

async fn create_container(
    state: &AppState,
    docker: &DockerClient,
    inst: &ConverterRecord,
    image_id: &str,
    network: &str,
) -> Result<(String, String, String), String> {
    let plain_token = decrypt_token(&inst.token, state.config.secret_key.as_deref());
    let container_name = format!(
        "subgate-{}-{}-{}",
        inst.name.chars().take(20).collect::<String>(),
        inst.id,
        unique_suffix()
    );
    let body = build_container_create_body(inst, image_id, &container_name, network, &plain_token);
    let created = docker
        .post_json(
            &format!("/containers/create?{}", qs(&[("name", &container_name)])),
            &body,
            30,
        )
        .await?;
    let container_id = created
        .get("Id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Docker 创建容器未返回容器 ID".to_string())?
        .to_string();
    if let Err(err) = docker.start_container(&container_id).await {
        let _ = docker.remove_container(&container_id).await;
        return Err(err);
    }
    let info = docker.inspect_container(&container_id).await?;
    let ip = container_ip(&info, network);
    if ip.is_empty() {
        let _ = docker.stop_container(&container_id).await;
        let _ = docker.remove_container(&container_id).await;
        return Err("无法从容器网络信息中获取实例 IP 地址".into());
    }
    Ok((container_id, container_name, ip))
}

async fn find_backend_by_url(state: &AppState, url: &str) -> Option<BackendRecord> {
    state
        .db
        .list_backends()
        .ok()?
        .into_iter()
        .find(|record| record.url == url)
}

fn managed_backend_tags(existing: &str, engine: &str) -> String {
    let engine_lower = engine.to_ascii_lowercase();
    let mut parts = vec!["managed".to_string(), engine.to_string()];
    for raw in existing
        .split([',', '，'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let lower = raw.to_ascii_lowercase();
        if lower == "managed"
            || lower == "subconverter"
            || lower == "adapter"
            || lower == engine_lower
        {
            continue;
        }
        if !parts.iter().any(|item| item.eq_ignore_ascii_case(raw)) {
            parts.push(raw.to_string());
        }
    }
    parts.join(",")
}

async fn sync_managed_backend(
    state: &AppState,
    inst: &mut ConverterRecord,
    url: &str,
    enabled: bool,
) -> Result<i64, String> {
    let caps = inst.capabilities().normalized();
    let name = managed_backend_name(&inst.name);
    let tags = format!("managed,{}", inst.engine);
    if let Some(backend_id) = inst.backend_id {
        if let Some(mut record) = state.db.get_backend(backend_id).map_err(|e| e.to_string())?
            && record.source == "managed"
        {
            record.name = name;
            record.url = url.to_string();
            record.token = inst.token.clone();
            record.engine = inst.engine.clone();
            record.capabilities = caps;
            record.tags = managed_backend_tags(&record.tags, &inst.engine);
            record.enabled = enabled;
            record.drain = false;
            record.updated_at = now_ms();
            state.db.update_backend(&record).map_err(|e| e.to_string())?;
            crate::admin::reload_pool_from_db(state)?;
            return Ok(backend_id);
        }
    }
    let existing = find_backend_by_url(state, url).await;
    if let Some(record) = existing
        && record.source == "managed"
        && !state
            .db
            .list_converters()
            .unwrap_or_default()
            .iter()
            .any(|other| other.backend_id == Some(record.id) && other.id != inst.id)
    {
        let mut record = record;
        record.name = name;
        record.token = inst.token.clone();
        record.engine = inst.engine.clone();
        record.capabilities = caps;
        record.tags = managed_backend_tags(&record.tags, &inst.engine);
        record.enabled = enabled;
        record.source = "managed".into();
        record.updated_at = now_ms();
        state.db.update_backend(&record).map_err(|e| e.to_string())?;
        let id = record.id;
        inst.backend_id = Some(id);
        crate::admin::reload_pool_from_db(state)?;
        return Ok(id);
    }
    let record = state
        .db
        .insert_backend_with_caps(
            &name,
            url,
            &inst.token,
            100,
            enabled,
            false,
            None,
            &tags,
            &inst.engine,
            caps,
            "managed",
        )
        .map_err(|e| format!("创建托管后端失败：{e}"))?;
    inst.backend_id = Some(record.id);
    crate::admin::reload_pool_from_db(state)?;
    Ok(record.id)
}

fn remove_managed_backend(state: &AppState, backend_id: Option<i64>) {
    if let Some(backend_id) = backend_id {
        let _ = state.db.delete_backend(backend_id);
        let _ = crate::admin::reload_pool_from_db(state);
    }
}

async fn save_instance(state: &AppState, inst: &mut ConverterRecord) -> Result<(), String> {
    inst.updated_at = now_ms();
    state
        .db
        .update_converter(inst)
        .map_err(|err| format!("保存转换器实例失败：{err}"))
}

async fn cleanup_container(docker: &DockerClient, container_id: &str) {
    let _ = docker.stop_container(container_id).await;
    let _ = docker.remove_container(container_id).await;
}

fn process_program(inst: &ConverterRecord) -> String {
    if !inst.command.trim().is_empty() {
        inst.command.trim().to_string()
    } else {
        inst.binary_path.trim().to_string()
    }
}

fn process_args(inst: &ConverterRecord) -> Vec<String> {
    let binary = inst.binary_path.clone();
    inst.args()
        .into_iter()
        .map(|arg| arg.replace("{binary}", &binary))
        .collect()
}

fn releases_dir(state: &AppState, inst: &ConverterRecord) -> PathBuf {
    PathBuf::from(&state.config.converters_dir)
        .join(&inst.name)
        .join("releases")
}

fn process_log_path(state: &AppState, inst: &ConverterRecord) -> PathBuf {
    PathBuf::from(&state.config.converters_dir)
        .join(&inst.name)
        .join("process.log")
}

async fn download_binary(state: &AppState, url: &str) -> Result<Vec<u8>, String> {
    let parsed = url::Url::parse(url).map_err(|_| "二进制下载地址无效".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("二进制下载地址仅支持 http:// 或 https://".into());
    }
    let response = state
        .http
        .get(url)
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .map_err(|err| format!("下载二进制失败：{}", err.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("下载二进制失败：HTTP {}", response.status().as_u16()));
    }
    if let Some(length) = response.content_length()
        && length as usize > MAX_BINARY_BYTES
    {
        return Err(format!("二进制文件过大（{} 字节）", length));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|err| format!("读取二进制失败：{}", err.without_url()))?;
    if bytes.len() > MAX_BINARY_BYTES {
        return Err(format!("二进制文件过大（{} 字节）", bytes.len()));
    }
    Ok(bytes.to_vec())
}

fn write_release_file(
    state: &AppState,
    inst: &ConverterRecord,
    bytes: &[u8],
    digest: &str,
) -> Result<String, String> {
    let dir = releases_dir(state, inst).join(digest.trim_start_matches("sha256:"));
    std::fs::create_dir_all(&dir).map_err(|err| format!("创建版本目录失败：{err}"))?;
    let filename = url::Url::parse(&inst.binary_url)
        .ok()
        .and_then(|url| {
            url.path_segments()
                .and_then(|mut segments| segments.next_back())
                .map(str::to_string)
        })
        .filter(|name| {
            !name.is_empty()
                && name.len() <= 80
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        })
        .unwrap_or_else(|| "converter.bin".to_string());
    let path = dir.join(filename);
    std::fs::write(&path, bytes).map_err(|err| format!("写入二进制失败：{err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(path.to_string_lossy().to_string())
}

async fn spawn_process(state: &AppState, inst: &ConverterRecord) -> Result<Child, String> {
    let program = process_program(inst);
    if program.is_empty() {
        return Err("实例未配置可执行命令或二进制文件".into());
    }
    let args = process_args(inst);
    let log_path = process_log_path(state, inst);
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("创建运行目录失败：{err}"))?;
    }
    if let Ok(meta) = std::fs::metadata(&log_path)
        && meta.len() > 2 * 1024 * 1024
    {
        let _ = std::fs::write(&log_path, b"");
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|err| format!("打开进程日志失败：{err}"))?;
    let log_err = log
        .try_clone()
        .map_err(|err| format!("打开进程日志失败：{err}"))?;
    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    for (key, value) in inst.env() {
        cmd.env(key, value);
    }
    let child = cmd
        .spawn()
        .map_err(|err| format!("启动进程失败（{program}）：{err}"))?;
    if let Some(pid) = child.id() {
        let pid_path = PathBuf::from(&state.config.converters_dir)
            .join(&inst.name)
            .join("process.pid");
        let _ = std::fs::write(pid_path, pid.to_string());
    }
    Ok(child)
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

async fn stop_process(state: &AppState, inst: &ConverterRecord) -> Result<(), String> {
    let mut children = state.converters.children.lock().await;
    if let Some(mut child) = children.remove(&inst.id) {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    }
    drop(children);
    let pid_path = PathBuf::from(&state.config.converters_dir)
        .join(&inst.name)
        .join("process.pid");
    if let Ok(raw) = std::fs::read_to_string(&pid_path) {
        if let Ok(pid) = raw.trim().parse::<u32>() {
            kill_pid(pid);
        }
        let _ = std::fs::remove_file(&pid_path);
    }
    Ok(())
}

async fn spawn_process_and_wait(
    state: &AppState,
    inst: &mut ConverterRecord,
    timeout: Duration,
) -> Result<(), String> {
    let base_url = if !inst.health_url.trim().is_empty() {
        inst.health_url.trim().trim_end_matches('/').to_string()
    } else {
        format!("http://127.0.0.1:{}", inst.port)
    };
    let child = spawn_process(state, inst).await?;
    let pid = child.id();
    state.converters.children.lock().await.insert(inst.id, child);
    let plain_token = decrypt_token(&inst.token, state.config.secret_key.as_deref());
    match wait_instance_healthy(&direct_http(), &base_url, &inst.engine, &plain_token, timeout).await {
        Ok(_) => Ok(()),
        Err(err) => {
            let _ = stop_process(state, inst).await;
            if let Some(pid) = pid {
                let pid_path = PathBuf::from(&state.config.converters_dir)
                    .join(&inst.name)
                    .join("process.pid");
                let _ = pid;
                let _ = pid_path;
            }
            Err(format!("进程启动后健康检查失败：{err}"))
        }
    }
}

fn build_view(state: &AppState, inst: &ConverterRecord) -> Value {
    let backend_url = inst
        .backend_id
        .and_then(|id| state.pool.snapshot().items.into_iter().find(|item| item.id == id))
        .map(|item| item.url)
        .unwrap_or_default();
    let args = inst.args();
    let env_keys: Vec<String> = {
        let mut keys: Vec<String> = inst.env().into_keys().collect();
        keys.sort();
        keys
    };
    let capabilities = inst.capabilities();
    json!({
        "id": inst.id,
        "name": inst.name,
        "engine": inst.engine,
        "driver": inst.driver,
        "status": inst.status,
        "containerId": inst.container_id,
        "containerName": inst.container_name,
        "image": inst.image,
        "imageId": inst.image_id,
        "currentDigest": inst.current_digest,
        "previousImage": inst.previous_image,
        "previousDigest": inst.previous_digest,
        "port": inst.port,
        "dockerConfig": inst.docker_config(),
        "url": backend_url,
        "backendId": inst.backend_id,
        "autoUpdate": inst.auto_update,
        "updateIntervalSec": inst.update_interval_sec,
        "lastCheckedAt": inst.last_checked_at,
        "lastUpdateAt": inst.last_update_at,
        "lastError": inst.last_error,
        "message": inst.message,
        "capabilities": capabilities,
        "command": if inst.driver == "process" { inst.command.clone() } else { String::new() },
        "args": if inst.driver == "process" { args } else { Vec::new() },
        "envKeys": env_keys,
        "binaryUrl": inst.binary_url,
        "binaryPath": inst.binary_path,
        "healthUrl": inst.health_url,
        "hasPreviousVersion": if inst.driver == "docker" { !inst.previous_image_id.is_empty() } else { !inst.previous_binary_path.is_empty() },
        "createdAt": inst.created_at,
        "updatedAt": inst.updated_at,
    })
}

async fn start_container_instance(
    state: &AppState,
    inst: &mut ConverterRecord,
) -> Result<String, String> {
    let (docker, settings) = docker_deps(state).await?;
    let network = resolve_instance_network(&docker, &inst, &settings).await;
    if !inst.container_id.is_empty()
        && let Ok(info) = docker.inspect_container(&inst.container_id).await
    {
        docker.start_container(&inst.container_id).await?;
        let info2 = docker
            .inspect_container(&inst.container_id)
            .await
            .unwrap_or(info);
        let ip = container_ip(&info2, &network);
        if ip.is_empty() {
            return Err("无法获取容器 IP 地址".into());
        }
        let url = container_url(&ip, inst.port);
        let plain_token = decrypt_token(&inst.token, state.config.secret_key.as_deref());
        wait_instance_healthy(
            &direct_http(),
            &url,
            &inst.engine,
            &plain_token,
            HEALTH_TIMEOUT,
        )
        .await?;
        let caps = if inst.engine == "adapter" && inst.capabilities().is_unconfigured() {
            probe_instance_capabilities(state, inst, &url).await?
        } else {
            probe_instance_capabilities(state, inst, &url).await?
        };
        inst.set_capabilities(caps);
        sync_managed_backend(state, inst, &url, true).await?;
        inst.status = "running".into();
        inst.last_error = String::new();
        return Ok("容器实例已启动".into());
    }
    let (image_id, _) = docker.ensure_image_id(&inst.image).await?;
    let digest = resolve_remote_digest(&docker, &state.http, &inst.image)
        .await
        .unwrap_or_else(|_| image_id.clone());
    let (container_id, container_name, ip) =
        match create_container(state, &docker, inst, &image_id, &network).await {
            Ok(value) => value,
            Err(err) => return Err(err),
        };
    let url = container_url(&ip, inst.port);
    let plain_token = decrypt_token(&inst.token, state.config.secret_key.as_deref());
    if let Err(err) = wait_instance_healthy(
        &direct_http(),
        &url,
        &inst.engine,
        &plain_token,
        HEALTH_TIMEOUT,
    )
    .await
    {
        cleanup_container(&docker, &container_id).await;
        return Err(format!("容器启动后健康检查失败：{err}"));
    }
    let mut probe_inst = inst.clone();
    probe_inst.container_id = container_id.clone();
    let caps = match probe_instance_capabilities(state, &probe_inst, &url).await {
        Ok(caps) => caps,
        Err(err) => {
            cleanup_container(&docker, &container_id).await;
            return Err(err);
        }
    };
    inst.container_id = container_id;
    inst.container_name = container_name;
    inst.image_id = image_id;
    inst.current_digest = digest;
    inst.set_capabilities(caps);
    if let Err(err) = sync_managed_backend(state, inst, &url, true).await {
        cleanup_container(&docker, &inst.container_id).await;
        return Err(err);
    }
    inst.status = "running".into();
    inst.last_error = String::new();
    Ok("容器实例已创建并启动".into())
}

async fn start_process_instance(
    state: &AppState,
    inst: &mut ConverterRecord,
) -> Result<String, String> {
    spawn_process_and_wait(state, inst, HEALTH_TIMEOUT).await?;
    let base_url = if !inst.health_url.trim().is_empty() {
        inst.health_url.trim().trim_end_matches('/').to_string()
    } else {
        format!("http://127.0.0.1:{}", inst.port)
    };
    let caps = probe_instance_capabilities(state, inst, &base_url).await?;
    inst.set_capabilities(caps);
    sync_managed_backend(state, inst, &base_url, true).await?;
    inst.status = "running".into();
    inst.last_error = String::new();
    Ok("受管进程已启动".into())
}

async fn start_instance_inner(
    state: &AppState,
    inst: &mut ConverterRecord,
) -> Result<String, String> {
    let result = if inst.driver == "docker" {
        start_container_instance(state, inst).await
    } else {
        start_process_instance(state, inst).await
    };
    match &result {
        Ok(message) => inst.message = message.clone(),
        Err(err) => {
            inst.status = "error".into();
            inst.last_error = err.clone();
        }
    }
    let _ = save_instance(state, inst).await;
    result
}

async fn stop_instance_inner(
    state: &AppState,
    inst: &mut ConverterRecord,
) -> Result<String, String> {
    let result = if inst.driver == "docker" {
        let (docker, _) = docker_deps(state).await?;
        if !inst.container_id.is_empty() {
            let _ = docker.stop_container(&inst.container_id).await;
        }
        Ok("容器实例已停止".to_string())
    } else {
        stop_process(state, inst).await?;
        Ok("受管进程已停止".to_string())
    };
    inst.status = "stopped".into();
    inst.message = "实例已停止".into();
    inst.last_error = String::new();
    if let Some(backend_id) = inst.backend_id
        && let Some(mut record) = state.db.get_backend(backend_id).ok().flatten()
    {
        record.enabled = false;
        record.updated_at = now_ms();
        let _ = state.db.update_backend(&record);
        let _ = crate::admin::reload_pool_from_db(state);
    }
    let _ = save_instance(state, inst).await;
    result
}

struct UpdateOutcome {
    updated: bool,
    message: String,
    from: String,
    to: String,
}

async fn check_update_inner(
    state: &AppState,
    inst: &ConverterRecord,
) -> Result<(bool, String, String), String> {
    if inst.driver == "docker" {
        let (docker, _) = docker_deps(state).await?;
        let latest = resolve_remote_digest(&docker, &state.http, &inst.image).await?;
        let current = if !inst.current_digest.is_empty() {
            inst.current_digest.clone()
        } else {
            inst.image_id.clone()
        };
        let available = latest != current && latest != inst.image_id;
        Ok((available, current, latest))
    } else {
        if inst.binary_url.trim().is_empty() {
            return Err("该进程实例未配置二进制下载地址".into());
        }
        let bytes = download_binary(state, &inst.binary_url).await?;
        let hash = sha256_hex_bytes(&bytes);
        let current = if inst.binary_sha256.is_empty() {
            inst.binary_path.clone()
        } else {
            inst.binary_sha256.clone()
        };
        Ok((hash != inst.binary_sha256, current, hash))
    }
}

async fn update_instance_inner(
    state: &AppState,
    mut inst: ConverterRecord,
    expected_sha256: Option<String>,
) -> Result<UpdateOutcome, String> {
    inst.last_checked_at = Some(now_ms());
    if inst.driver == "docker" {
        let (docker, settings) = docker_deps(state).await?;
        let network = resolve_instance_network(&docker, &inst, &settings).await;
        let remote_digest = resolve_remote_digest(&docker, &state.http, &inst.image).await?;
        let current = if inst.current_digest.is_empty() {
            inst.image_id.clone()
        } else {
            inst.current_digest.clone()
        };
        if !inst.current_digest.is_empty() && remote_digest == current && remote_digest != inst.image_id
        {
            inst.message = "已是最新版本".into();
            inst.last_error = String::new();
            save_instance(state, &mut inst).await?;
            return Ok(UpdateOutcome {
                updated: false,
                message: "已是最新版本".into(),
                from: current.clone(),
                to: current,
            });
        }
        docker.pull_image(&inst.image).await?;
        let image_info = docker.inspect_image(&inst.image).await?;
        let new_image_id = image_info
            .get("Id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "更新镜像后无法获取镜像 ID".to_string())?
            .to_string();
        if new_image_id == inst.image_id && remote_digest == current {
            inst.message = "已是最新版本".into();
            inst.last_error = String::new();
            save_instance(state, &mut inst).await?;
            return Ok(UpdateOutcome {
                updated: false,
                message: "已是最新版本".into(),
                from: current.clone(),
                to: current,
            });
        }
        let old = inst.clone();
        let mut old_stopped = false;
        if has_fixed_host_ports(&inst.docker_config()) && !old.container_id.is_empty() {
            if let Ok(info) = docker.inspect_container(&old.container_id).await
                && info
                    .pointer("/State/Running")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            {
                if let Err(err) = docker.stop_container(&old.container_id).await {
                    return Err(format!("更新失败（停止旧容器失败）：{err}"));
                }
                old_stopped = true;
            }
        }
        let (new_container_id, new_container_name, ip) =
            match create_container(state, &docker, &inst, &new_image_id, &network).await {
                Ok(value) => value,
                Err(err) => {
                    restore_stopped_old(&docker, &old, old_stopped).await;
                    let mut failed = old.clone();
                    failed.last_error = format!("更新失败：{err}");
                    save_instance(state, &mut failed).await?;
                    return Err(format!("更新失败：{err}"));
                }
            };
        let new_url = container_url(&ip, inst.port);
        let plain_token = decrypt_token(&inst.token, state.config.secret_key.as_deref());
        if let Err(err) = wait_instance_healthy(
            &direct_http(),
            &new_url,
            &inst.engine,
            &plain_token,
            HEALTH_TIMEOUT,
        )
        .await
        {
            cleanup_container(&docker, &new_container_id).await;
            restore_stopped_old(&docker, &old, old_stopped).await;
            let mut failed = old.clone();
            failed.last_error = format!("更新失败（新容器健康检查未通过）：{err}");
            save_instance(state, &mut failed).await?;
            return Err(format!("更新失败（新容器健康检查未通过）：{err}"));
        }
        let mut probe_inst = inst.clone();
        probe_inst.image_id = new_image_id.clone();
        probe_inst.container_id = new_container_id.clone();
        let caps = match probe_instance_capabilities(state, &probe_inst, &new_url).await {
            Ok(caps) => caps,
            Err(err) => {
                cleanup_container(&docker, &new_container_id).await;
                restore_stopped_old(&docker, &old, old_stopped).await;
                let mut failed = old.clone();
                failed.last_error = format!("更新失败：{err}");
                save_instance(state, &mut failed).await?;
                return Err(format!("更新失败：{err}"));
            }
        };
        inst.previous_image = old.image.clone();
        inst.previous_digest = old.current_digest.clone();
        inst.previous_image_id = old.image_id.clone();
        inst.container_id = new_container_id;
        inst.container_name = new_container_name;
        inst.image_id = new_image_id;
        inst.current_digest = remote_digest.clone();
        inst.set_capabilities(caps);
        inst.status = "running".into();
        inst.last_update_at = Some(now_ms());
        inst.last_error = String::new();
        inst.message = format!("已更新到 {}", short_digest(&remote_digest));
        if let Err(err) = sync_managed_backend(state, &mut inst, &new_url, true).await {
            cleanup_container(&docker, &inst.container_id).await;
            restore_stopped_old(&docker, &old, old_stopped).await;
            let mut failed = old.clone();
            failed.last_error = format!("更新失败（切换后端失败）：{err}");
            save_instance(state, &mut failed).await?;
            return Err(err);
        }
        save_instance(state, &mut inst).await?;
        if !old.container_id.is_empty() {
            cleanup_container(&docker, &old.container_id).await;
        }
        Ok(UpdateOutcome {
            updated: true,
            message: inst.message.clone(),
            from: current,
            to: remote_digest,
        })
    } else {
        if inst.binary_url.trim().is_empty() {
            return Err("该进程实例未配置二进制下载地址".into());
        }
        let bytes = download_binary(state, &inst.binary_url).await?;
        let hash = sha256_hex_bytes(&bytes);
        if let Some(expected) = expected_sha256
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            && expected != hash
        {
            return Err(format!(
                "二进制 SHA256 校验失败：期望 {expected}，实际 {hash}"
            ));
        }
        if hash == inst.binary_sha256 && !inst.binary_path.is_empty() {
            inst.message = "已是最新版本".into();
            inst.last_error = String::new();
            save_instance(state, &mut inst).await?;
            return Ok(UpdateOutcome {
                updated: false,
                message: "已是最新版本".into(),
                from: hash.clone(),
                to: hash,
            });
        }
        let new_path = write_release_file(state, &inst, &bytes, &hash)?;
        let old = inst.clone();
        stop_process(state, &old).await?;
        inst.previous_command = old.command.clone();
        inst.previous_binary_path = old.binary_path.clone();
        inst.previous_digest = old.binary_sha256.clone();
        inst.binary_path = new_path;
        inst.binary_sha256 = hash.clone();
        match spawn_process_and_wait(state, &mut inst, HEALTH_TIMEOUT).await {
            Ok(()) => {
                let base_url = if !inst.health_url.trim().is_empty() {
                    inst.health_url.trim().trim_end_matches('/').to_string()
                } else {
                    format!("http://127.0.0.1:{}", inst.port)
                };
                if let Ok(caps) = probe_instance_capabilities(state, &inst, &base_url).await {
                    inst.set_capabilities(caps);
                }
                let _ = sync_managed_backend(state, &mut inst, &base_url, true).await;
                inst.status = "running".into();
                inst.last_update_at = Some(now_ms());
                inst.last_error = String::new();
                inst.message = format!("已更新到 {}", short_digest(&hash));
                save_instance(state, &mut inst).await?;
                Ok(UpdateOutcome {
                    updated: true,
                    message: inst.message.clone(),
                    from: old.binary_sha256.clone(),
                    to: hash,
                })
            }
            Err(err) => {
                let _ = stop_process(state, &inst).await;
                inst.previous_command = old.previous_command.clone();
                inst.previous_binary_path = old.previous_binary_path.clone();
                inst.previous_digest = old.previous_digest.clone();
                inst.command = old.command.clone();
                inst.binary_path = old.binary_path.clone();
                inst.binary_sha256 = old.binary_sha256.clone();
                let _ = spawn_process_and_wait(state, &mut inst, HEALTH_TIMEOUT).await;
                inst.status = "running".into();
                inst.last_error = format!("更新失败并已恢复旧版本：{err}");
                save_instance(state, &mut inst).await?;
                Err(format!("更新失败并已恢复旧版本：{err}"))
            }
        }
    }
}

fn short_digest(digest: &str) -> String {
    let cleaned = digest.trim_start_matches("sha256:");
    cleaned.chars().take(12).collect()
}

async fn rollback_instance_inner(
    state: &AppState,
    mut inst: ConverterRecord,
) -> Result<String, String> {
    if inst.driver == "docker" {
        if inst.previous_image_id.is_empty() {
            return Err("没有可回滚的历史镜像版本".into());
        }
        let (docker, settings) = docker_deps(state).await?;
        let network = resolve_instance_network(&docker, &inst, &settings).await;
        let target_image_id = inst.previous_image_id.clone();
        docker
            .inspect_image(&target_image_id)
            .await
            .map_err(|_| "历史镜像已不在本地，无法回滚，请先重新拉取对应镜像".to_string())?;
        let old = inst.clone();
        let mut old_stopped = false;
        if has_fixed_host_ports(&inst.docker_config()) && !old.container_id.is_empty() {
            if let Ok(info) = docker.inspect_container(&old.container_id).await
                && info
                    .pointer("/State/Running")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            {
                if let Err(err) = docker.stop_container(&old.container_id).await {
                    return Err(format!("回滚失败（停止旧容器失败）：{err}"));
                }
                old_stopped = true;
            }
        }
        let (new_container_id, new_container_name, ip) =
            match create_container(state, &docker, &inst, &target_image_id, &network).await {
                Ok(value) => value,
                Err(err) => {
                    restore_stopped_old(&docker, &old, old_stopped).await;
                    return Err(format!("回滚失败：{err}"));
                }
            };
        let new_url = container_url(&ip, inst.port);
        let plain_token = decrypt_token(&inst.token, state.config.secret_key.as_deref());
        if let Err(err) = wait_instance_healthy(
            &direct_http(),
            &new_url,
            &inst.engine,
            &plain_token,
            HEALTH_TIMEOUT,
        )
        .await
        {
            cleanup_container(&docker, &new_container_id).await;
            restore_stopped_old(&docker, &old, old_stopped).await;
            return Err(format!("回滚失败（旧版本健康检查未通过）：{err}"));
        }
        let mut probe_inst = inst.clone();
        probe_inst.container_id = new_container_id.clone();
        let caps = match probe_instance_capabilities(state, &probe_inst, &new_url).await {
            Ok(caps) => caps,
            Err(err) => {
                cleanup_container(&docker, &new_container_id).await;
                restore_stopped_old(&docker, &old, old_stopped).await;
                return Err(err);
            }
        };
        inst.previous_image = old.image.clone();
        inst.previous_digest = old.current_digest.clone();
        inst.previous_image_id = old.image_id.clone();
        inst.container_id = new_container_id;
        inst.container_name = new_container_name;
        inst.image_id = target_image_id;
        inst.current_digest = old.previous_digest.clone();
        inst.set_capabilities(caps);
        inst.status = "running".into();
        inst.last_error = String::new();
        inst.last_update_at = Some(now_ms());
        inst.message = format!("已回滚到 {}", short_digest(&inst.current_digest));
        if let Err(err) = sync_managed_backend(state, &mut inst, &new_url, true).await {
            cleanup_container(&docker, &inst.container_id).await;
            restore_stopped_old(&docker, &old, old_stopped).await;
            let mut failed = old.clone();
            failed.last_error = format!("回滚失败（切换后端失败）：{err}");
            save_instance(state, &mut failed).await?;
            return Err(err);
        }
        save_instance(state, &mut inst).await?;
        if !old.container_id.is_empty() {
            cleanup_container(&docker, &old.container_id).await;
        }
        Ok(inst.message.clone())
    } else {
        if inst.previous_binary_path.is_empty() && inst.previous_command.is_empty() {
            return Err("没有可回滚的历史二进制版本".into());
        }
        let old = inst.clone();
        stop_process(state, &old).await?;
        inst.command = old.previous_command.clone();
        inst.binary_path = old.previous_binary_path.clone();
        inst.binary_sha256 = old.previous_digest.clone();
        match spawn_process_and_wait(state, &mut inst, HEALTH_TIMEOUT).await {
            Ok(()) => {
                let base_url = if !inst.health_url.trim().is_empty() {
                    inst.health_url.trim().trim_end_matches('/').to_string()
                } else {
                    format!("http://127.0.0.1:{}", inst.port)
                };
                if let Ok(caps) = probe_instance_capabilities(state, &inst, &base_url).await {
                    inst.set_capabilities(caps);
                }
                let _ = sync_managed_backend(state, &mut inst, &base_url, true).await;
                inst.previous_command = old.command.clone();
                inst.previous_binary_path = old.binary_path.clone();
                inst.previous_digest = old.binary_sha256.clone();
                inst.status = "running".into();
                inst.last_error = String::new();
                inst.last_update_at = Some(now_ms());
                inst.message = "已回滚到上一个版本".into();
                save_instance(state, &mut inst).await?;
                Ok(inst.message.clone())
            }
            Err(err) => {
                let _ = stop_process(state, &inst).await;
                inst.command = old.command.clone();
                inst.binary_path = old.binary_path.clone();
                inst.binary_sha256 = old.binary_sha256.clone();
                let _ = spawn_process_and_wait(state, &mut inst, HEALTH_TIMEOUT).await;
                inst.status = "running".into();
                inst.last_error = format!("回滚失败并已恢复当前版本：{err}");
                save_instance(state, &mut inst).await?;
                Err(format!("回滚失败并已恢复当前版本：{err}"))
            }
        }
    }
}

async fn uninstall_instance_inner(state: &AppState, inst: &ConverterRecord) -> Result<(), String> {
    if inst.driver == "docker" {
        if let Ok((docker, _)) = docker_deps(state).await && !inst.container_id.is_empty() {
            cleanup_container(&docker, &inst.container_id).await;
        }
    } else {
        let _ = stop_process(state, inst).await;
    }
    remove_managed_backend(state, inst.backend_id);
    state
        .db
        .delete_converter(inst.id)
        .map_err(|err| format!("删除转换器实例失败：{err}"))?;
    Ok(())
}

/// On startup, child processes from a previous run are gone: reset running process
/// instances to stopped and disable their managed backend until started again.
/// Docker containers keep running across restarts, so they are left untouched.
pub(crate) fn reconcile_process_instances(
    config: &crate::config::ServerConfig,
    db: &crate::db::GuardDatabase,
) {
    let Ok(instances) = db.list_converters() else {
        return;
    };
    for mut inst in instances {
        if inst.driver != "process" || inst.status != "running" {
            continue;
        }
        let pid_path = PathBuf::from(&config.converters_dir)
            .join(&inst.name)
            .join("process.pid");
        if let Ok(raw) = std::fs::read_to_string(&pid_path) {
            if let Ok(pid) = raw.trim().parse::<u32>() {
                kill_pid(pid);
            }
            let _ = std::fs::remove_file(&pid_path);
        }
        inst.status = "stopped".into();
        inst.message = "服务重启后需重新启动".into();
        inst.last_error.clear();
        inst.updated_at = now_ms();
        let _ = db.update_converter(&inst);
        if let Some(backend_id) = inst.backend_id
            && let Ok(Some(mut record)) = db.get_backend(backend_id)
        {
            record.enabled = false;
            record.updated_at = now_ms();
            let _ = db.update_backend(&record);
        }
    }
}

async fn load_instance(state: &AppState, id: i64) -> Result<ConverterRecord, String> {
    state
        .db
        .get_converter(id)
        .map_err(|err| format!("读取转换器实例失败：{err}"))?
        .ok_or_else(|| "转换器实例不存在".to_string())
}

// ---------------------------------------------------------------------------
// Public lifecycle operations (serialized through ConverterService.ops)
// ---------------------------------------------------------------------------

pub async fn start_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    let mut inst = load_instance(state, id).await?;
    if inst.status == "running" {
        return Ok("实例已在运行".into());
    }
    start_instance_inner(state, &mut inst).await
}

pub async fn stop_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    let mut inst = load_instance(state, id).await?;
    if inst.status == "stopped" {
        return Ok("实例已停止".into());
    }
    stop_instance_inner(state, &mut inst).await
}

pub async fn restart_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    let mut inst = load_instance(state, id).await?;
    if inst.status == "running" {
        let _ = stop_instance_inner(state, &mut inst).await;
    }
    inst = load_instance(state, id).await?;
    start_instance_inner(state, &mut inst).await
}

pub async fn check_update_instance(state: &AppState, id: i64) -> Result<Value, String> {
    let _guard = state.converters.ops.lock().await;
    let mut inst = load_instance(state, id).await?;
    let (available, current, latest) = check_update_inner(state, &inst).await?;
    inst.last_checked_at = Some(now_ms());
    inst.last_error = String::new();
    save_instance(state, &mut inst).await?;
    Ok(json!({
        "updateAvailable": available,
        "current": current,
        "latest": latest,
        "instance": build_view(state, &inst),
    }))
}

pub async fn update_instance(
    state: &AppState,
    id: i64,
    expected_sha256: Option<String>,
) -> Result<Value, String> {
    let _guard = state.converters.ops.lock().await;
    let inst = load_instance(state, id).await?;
    let outcome = update_instance_inner(state, inst, expected_sha256).await?;
    let fresh = load_instance(state, id).await?;
    Ok(json!({
        "updated": outcome.updated,
        "message": outcome.message,
        "from": outcome.from,
        "to": outcome.to,
        "instance": build_view(state, &fresh),
    }))
}

pub async fn rollback_instance_api(state: &AppState, id: i64) -> Result<Value, String> {
    let _guard = state.converters.ops.lock().await;
    let inst = load_instance(state, id).await?;
    let message = rollback_instance_inner(state, inst).await?;
    let fresh = load_instance(state, id).await?;
    Ok(json!({ "ok": true, "message": message, "instance": build_view(state, &fresh) }))
}

pub async fn uninstall_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    let inst = load_instance(state, id).await?;
    uninstall_instance_inner(state, &inst).await?;
    Ok("实例已卸载".into())
}

pub async fn logs_instance(state: &AppState, id: i64, tail: u32) -> Result<String, String> {
    let inst = load_instance(state, id).await?;
    let tail = tail.clamp(1, 1000);
    if inst.driver == "docker" {
        let (docker, _) = docker_deps(state).await?;
        if inst.container_id.is_empty() {
            return Ok(String::new());
        }
        let text = docker.container_logs(&inst.container_id, tail).await?;
        Ok(tail_text(&text, tail as usize))
    } else {
        let path = process_log_path(state, &inst);
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(tail_text(&text, tail as usize)),
            Err(_) => Ok(String::new()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateResult {
    pub instance_id: i64,
    pub name: String,
    pub updated: bool,
    pub message: String,
}

pub async fn auto_update_sweep(state: &AppState) -> Vec<AutoUpdateResult> {
    let _guard = state.converters.ops.lock().await;
    let instances = state.db.list_converters().unwrap_or_default();
    let now = now_ms();
    let mut results = Vec::new();
    for mut inst in instances {
        if !inst.auto_update || inst.status != "running" {
            continue;
        }
        let interval_ms = inst.update_interval_sec.max(60) as i64 * 1000;
        if let Some(last) = inst.last_checked_at
            && now - last < interval_ms
        {
            continue;
        }
        inst.last_checked_at = Some(now);
        let _ = state.db.update_converter(&inst);
        match update_instance_inner(state, inst.clone(), None).await {
            Ok(outcome) => results.push(AutoUpdateResult {
                instance_id: inst.id,
                name: inst.name.clone(),
                updated: outcome.updated,
                message: outcome.message,
            }),
            Err(err) => {
                if let Ok(Some(mut fresh)) = state.db.get_converter(inst.id) {
                    fresh.last_error = format!("自动更新失败：{err}");
                    let _ = state.db.update_converter(&fresh);
                }
                results.push(AutoUpdateResult {
                    instance_id: inst.id,
                    name: inst.name.clone(),
                    updated: false,
                    message: format!("自动更新失败：{err}"),
                });
            }
        }
    }
    results
}

async fn restore_stopped_old(docker: &DockerClient, old: &ConverterRecord, was_stopped: bool) {
    if was_stopped && !old.container_id.is_empty() {
        let _ = docker.start_container(&old.container_id).await;
    }
}

async fn reconfigure_docker_instance_locked(
    state: &AppState,
    mut inst: ConverterRecord,
    new_cfg: DockerConfig,
) -> Result<String, String> {
    if inst.driver != "docker" {
        return Err("仅 Docker 驱动实例支持容器配置".into());
    }
    if inst.docker_config() == new_cfg {
        inst.message = "容器配置未变化".into();
        save_instance(state, &mut inst).await?;
        return Ok(inst.message);
    }
    let old = inst.clone();
    let (docker, settings) = docker_deps(state).await?;
    let configured_network = if new_cfg.network.is_empty() {
        settings.docker_network.as_str()
    } else {
        new_cfg.network.as_str()
    };
    let network = resolve_network(&docker, configured_network).await;
    if inst.container_id.is_empty() {
        inst.set_docker_config(&new_cfg);
        inst.message = "容器配置已保存，将在启动时生效".into();
        inst.last_error = String::new();
        save_instance(state, &mut inst).await?;
        return Ok(inst.message);
    }
    let info = match docker.inspect_container(&inst.container_id).await {
        Ok(info) => info,
        Err(_) => {
            inst.container_id.clear();
            inst.container_name.clear();
            inst.set_docker_config(&new_cfg);
            inst.status = "stopped".into();
            inst.message = "原容器不存在，配置已保存，将在启动时生效".into();
            inst.last_error = String::new();
            save_instance(state, &mut inst).await?;
            return Ok(inst.message);
        }
    };
    let was_running = info
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !was_running {
        cleanup_container(&docker, &inst.container_id).await;
        inst.container_id.clear();
        inst.container_name.clear();
        inst.set_docker_config(&new_cfg);
        if inst.status == "running" {
            inst.status = "stopped".into();
        }
        inst.message = "容器配置已保存，将在下次启动时重建生效".into();
        inst.last_error = String::new();
        save_instance(state, &mut inst).await?;
        return Ok(inst.message);
    }
    let image_id = if !inst.image_id.is_empty() {
        inst.image_id.clone()
    } else {
        let (id, _) = docker.ensure_image_id(&inst.image).await?;
        id
    };
    let mut candidate = inst.clone();
    candidate.set_docker_config(&new_cfg);
    candidate.image_id = image_id.clone();
    let mut old_stopped = false;
    if has_fixed_host_ports(&new_cfg) {
        if let Err(err) = docker.stop_container(&old.container_id).await {
            return Err(format!("停止旧容器失败，无法重建：{err}"));
        }
        old_stopped = true;
    }
    let (new_container_id, new_container_name, ip) =
        match create_container(state, &docker, &candidate, &image_id, &network).await {
            Ok(value) => value,
            Err(err) => {
                restore_stopped_old(&docker, &old, old_stopped).await;
                let mut failed = old.clone();
                failed.last_error = format!("应用容器配置失败：{err}");
                let _ = save_instance(state, &mut failed).await;
                return Err(failed.last_error);
            }
        };
    let new_url = container_url(&ip, candidate.port);
    let plain_token = decrypt_token(&candidate.token, state.config.secret_key.as_deref());
    if let Err(err) = wait_instance_healthy(
        &direct_http(),
        &new_url,
        &candidate.engine,
        &plain_token,
        HEALTH_TIMEOUT,
    )
    .await
    {
        cleanup_container(&docker, &new_container_id).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("应用容器配置失败（新容器健康检查未通过）：{err}");
        let _ = save_instance(state, &mut failed).await;
        return Err(failed.last_error);
    }
    let mut probe_inst = candidate.clone();
    probe_inst.container_id = new_container_id.clone();
    let caps = match probe_instance_capabilities(state, &probe_inst, &new_url).await {
        Ok(caps) => caps,
        Err(err) => {
            cleanup_container(&docker, &new_container_id).await;
            restore_stopped_old(&docker, &old, old_stopped).await;
            let mut failed = old.clone();
            failed.last_error = format!("应用容器配置失败：{err}");
            let _ = save_instance(state, &mut failed).await;
            return Err(failed.last_error);
        }
    };
    candidate.container_id = new_container_id.clone();
    candidate.container_name = new_container_name;
    candidate.image_id = image_id;
    candidate.set_capabilities(caps);
    candidate.status = "running".into();
    candidate.last_error = String::new();
    candidate.message = "容器配置已更新并重建容器".into();
    if let Err(err) = sync_managed_backend(state, &mut candidate, &new_url, true).await {
        cleanup_container(&docker, &new_container_id).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("应用容器配置失败（切换后端失败）：{err}");
        let _ = save_instance(state, &mut failed).await;
        return Err(failed.last_error);
    }
    save_instance(state, &mut candidate).await?;
    if !old.container_id.is_empty() {
        cleanup_container(&docker, &old.container_id).await;
    }
    Ok(candidate.message)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BindBackendBody {
    pub weight: Option<u32>,
    pub enabled: Option<bool>,
    pub drain: Option<bool>,
    pub timeout_ms: Option<u64>,
    pub tags: Option<String>,
}

fn backend_view_for_id(
    state: &AppState,
    id: i64,
) -> Option<crate::models::BackendView> {
    state
        .pool
        .snapshot()
        .items
        .into_iter()
        .find(|item| item.id == id)
}

async fn current_instance_url(state: &AppState, inst: &ConverterRecord) -> Result<String, String> {
    if inst.driver == "docker" {
        if inst.container_id.is_empty() {
            return Err("转换器实例尚未启动容器，请先在「转换器」页启动后再关联后端".into());
        }
        let (docker, settings) = docker_deps(state).await?;
        let info = docker
            .inspect_container(&inst.container_id)
            .await
            .map_err(|_| "转换器容器不存在，请先在「转换器」页启动或重启实例".to_string())?;
        let running = info
            .pointer("/State/Running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !running {
            return Err("转换器实例未运行，请先在「转换器」页启动后再关联后端".into());
        }
        let network = resolve_instance_network(&docker, inst, &settings).await;
        let ip = container_ip(&info, &network);
        if ip.is_empty() {
            return Err("无法获取转换器容器 IP，请检查实例网络配置".into());
        }
        Ok(container_url(&ip, inst.port))
    } else {
        if inst.status != "running" {
            return Err("转换器实例未运行，请先在「转换器」页启动后再关联后端".into());
        }
        let health = inst.health_url.trim().trim_end_matches('/');
        if health.is_empty() {
            Ok(format!("http://127.0.0.1:{}", inst.port))
        } else {
            Ok(health.to_string())
        }
    }
}

async fn apply_bind_backend_overrides(
    state: &AppState,
    inst: &ConverterRecord,
    backend_id: i64,
    body: &BindBackendBody,
) -> Result<(), String> {
    let Some(mut record) = state
        .db
        .get_backend(backend_id)
        .map_err(|err| format!("读取托管后端失败：{err}"))?
    else {
        return Err("关联的后端节点不存在".into());
    };
    let mut changed = false;
    if let Some(weight) = body.weight {
        record.weight = weight.clamp(1, 100);
        changed = true;
    }
    if let Some(enabled) = body.enabled {
        record.enabled = enabled;
        changed = true;
    }
    if let Some(drain) = body.drain {
        record.drain = drain;
        changed = true;
    }
    if body.timeout_ms.is_some() {
        record.timeout_ms = body
            .timeout_ms
            .and_then(|value| if value == 0 { None } else { Some(value.clamp(100, 120_000)) });
        changed = true;
    }
    if let Some(tags) = &body.tags {
        let cleaned: String = tags.trim().chars().take(200).collect();
        record.tags = managed_backend_tags(&cleaned, &inst.engine);
        changed = true;
    }
    if changed {
        record.updated_at = now_ms();
        state
            .db
            .update_backend(&record)
            .map_err(|err| format!("更新托管后端失败：{err}"))?;
        crate::admin::reload_pool_from_db(state)?;
    }
    Ok(())
}

pub async fn bind_backend_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<BindBackendBody>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let _guard = state.converters.ops.lock().await;
    let mut inst = match load_instance(&state, id).await {
        Ok(inst) => inst,
        Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
    };
    if let Some(backend_id) = inst.backend_id {
        if let Ok(Some(record)) = state.db.get_backend(backend_id)
            && record.source == "managed"
        {
            if let Err(err) = apply_bind_backend_overrides(&state, &inst, backend_id, &body).await {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err);
            }
            let backend = backend_view_for_id(&state, backend_id);
            return Json(json!({
                "ok": true,
                "alreadyLinked": true,
                "message": format!("转换器「{}」已关联为托管后端，无需重复添加", inst.name),
                "backendId": backend_id,
                "backend": backend,
                "instance": build_view(&state, &inst),
            }))
            .into_response();
        }
        inst.backend_id = None;
    }
    let url = match current_instance_url(&state, &inst).await {
        Ok(url) => url,
        Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
    };
    if let Some(existing) = find_backend_by_url(&state, &url).await
        && existing.source != "managed"
    {
        return api_error(
            StatusCode::CONFLICT,
            "该转换器当前地址已存在手动添加的后端节点，请先移除或调整该节点",
        );
    }
    let enabled = body.enabled.unwrap_or(true);
    let backend_id = match sync_managed_backend(&state, &mut inst, &url, enabled).await {
        Ok(id) => id,
        Err(err) => return api_error(StatusCode::BAD_GATEWAY, &err),
    };
    if let Err(err) = apply_bind_backend_overrides(&state, &inst, backend_id, &body).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err);
    }
    if let Err(err) = save_instance(&state, &mut inst).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "converters.bind_backend",
        &format!("#{id} {}", inst.name),
        &format!("backendId={backend_id}"),
    );
    let backend = backend_view_for_id(&state, backend_id);
    Json(json!({
        "ok": true,
        "alreadyLinked": false,
        "message": format!("已将转换器「{}」关联为托管后端", inst.name),
        "backendId": backend_id,
        "backend": backend,
        "instance": build_view(&state, &inst),
    }))
    .into_response()
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

pub async fn catalog_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let settings = effective_settings(&state);
    Json(json!({
        "engines": catalog(),
        "drivers": ["docker", "process"],
        "defaults": {
            "dockerApiUrl": settings.docker_api_url,
            "dockerNetwork": settings.docker_network,
            "convertersDir": state.config.converters_dir,
        },
        "adapterProtocol": {
            "version": crate::adapter::ADAPTER_PROTOCOL_VERSION,
            "convertEndpoint": "POST /convert",
            "capabilitiesEndpoint": "GET /capabilities",
            "healthEndpoint": "GET /version",
            "actionEndpoint": "POST /action",
        },
        "warnings": [
            "Docker API 暴露了宿主机的容器管理权限：请只通过受限 docker-socket-proxy 在内网提供，切勿直接暴露公网。",
            "自动更新会替换运行中的转换器容器；如上游镜像出现不兼容变更，可使用回滚功能恢复上一版本。"
        ],
    }))
    .into_response()
}

pub async fn get_settings_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let settings = effective_settings(&state);
    let docker_configured = !settings.docker_api_url.is_empty();
    Json(json!({
        "dockerApiUrl": settings.docker_api_url,
        "dockerNetwork": settings.docker_network,
        "dockerConfigured": docker_configured,
        "convertersDir": state.config.converters_dir,
        "autoUpdateCheckIntervalSec": state.config.converter_auto_update_check_sec,
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConverterSettingsBody {
    pub docker_api_url: Option<String>,
    pub docker_network: Option<String>,
}

pub async fn save_settings_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ConverterSettingsBody>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let current = effective_settings(&state);
    let docker_api_url = match body.docker_api_url {
        Some(raw) => {
            let trimmed = raw.trim().to_string();
            if trimmed.starts_with("unix://") {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "不支持直接连接 unix:// Docker socket，请使用受限 docker-socket-proxy 暴露 http:// 地址",
                );
            }
            let value = if trimmed.is_empty() {
                String::new()
            } else {
                match validate_http_url(&trimmed, "Docker API 地址") {
                    Ok(value) => value,
                    Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
                }
            };
            // Do a live connectivity check? Saving is allowed without connectivity, but we validate format only.
            value
        }
        None => current.docker_api_url.clone(),
    };
    let docker_network = body
        .docker_network
        .map(|value| value.trim().to_string())
        .unwrap_or(current.docker_network.clone());
    if docker_network.len() > 80
        || !docker_network
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return api_error(StatusCode::BAD_REQUEST, "Docker 网络名称格式无效");
    }
    let next = ConverterSettings {
        docker_api_url,
        docker_network,
    }
    .normalized();
    let raw = serde_json::to_string(&next).unwrap_or_else(|_| "{}".into());
    if let Err(err) = state.db.set_app_setting(CONVERTER_SETTINGS_KEY, &raw) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("保存转换器设置失败：{err}"),
        );
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "converters.settings.save",
        "converterSettings",
        &format!(
            "dockerApiUrl={} dockerNetwork={}",
            if next.docker_api_url.is_empty() {
                "(empty)"
            } else {
                &next.docker_api_url
            },
            if next.docker_network.is_empty() {
                "(auto)"
            } else {
                &next.docker_network
            }
        ),
    );
    Json(json!({
        "ok": true,
        "dockerApiUrl": next.docker_api_url,
        "dockerNetwork": next.docker_network,
        "dockerConfigured": !next.docker_api_url.is_empty(),
    }))
    .into_response()
}

pub async fn test_settings_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ConverterSettingsBody>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let current = effective_settings(&state);
    let url = body
        .docker_api_url
        .unwrap_or(current.docker_api_url)
        .trim()
        .to_string();
    let network_override = body.docker_network.unwrap_or(current.docker_network);
    let docker = match DockerClient::connect(&url, &direct_http()).await {
        Ok(docker) => docker,
        Err(err) => {
            return Json(json!({ "ok": false, "error": err })).into_response();
        }
    };
    let networks = docker.list_networks().await.unwrap_or_default();
    let detected = resolve_network(&docker, &network_override).await;
    Json(json!({
        "ok": true,
        "apiVersion": docker.prefix.trim_start_matches("/v"),
        "networks": networks,
        "resolvedNetwork": detected,
    }))
    .into_response()
}

pub async fn docker_networks_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let settings = effective_settings(&state);
    let docker = match DockerClient::connect(&settings.docker_api_url, &direct_http()).await {
        Ok(docker) => docker,
        Err(err) => {
            return Json(json!({ "ok": false, "error": err, "networks": [] })).into_response();
        }
    };
    match docker.list_networks().await {
        Ok(networks) => {
            let resolved = resolve_network(&docker, &settings.docker_network).await;
            Json(json!({
                "ok": true,
                "networks": networks,
                "resolvedNetwork": resolved,
            }))
            .into_response()
        }
        Err(err) => Json(json!({ "ok": false, "error": err, "networks": [] })).into_response(),
    }
}

pub async fn list_instances_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let instances = state.db.list_converters().unwrap_or_default();
    let items: Vec<Value> = instances.iter().map(|inst| build_view(&state, inst)).collect();
    let settings = effective_settings(&state);
    Json(json!({
        "items": items,
        "settings": {
            "dockerApiUrl": settings.docker_api_url,
            "dockerNetwork": settings.docker_network,
            "dockerConfigured": !settings.docker_api_url.is_empty(),
        },
        "catalog": catalog(),
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallConverterBody {
    pub name: String,
    pub engine: String,
    pub driver: Option<String>,
    pub image: Option<String>,
    pub port: Option<u16>,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    pub env: Option<HashMap<String, String>>,
    pub binary_url: Option<String>,
    pub binary_sha256: Option<String>,
    pub health_url: Option<String>,
    pub auto_update: Option<bool>,
    pub update_interval_sec: Option<u64>,
    pub capabilities: Option<BackendCapabilities>,
    pub docker_config: Option<DockerConfig>,
}

pub async fn install_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InstallConverterBody>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let name = match sanitize_converter_name(&body.name) {
        Ok(name) => name,
        Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
    };
    if state.db.get_converter_by_name(&name).ok().flatten().is_some() {
        return api_error(StatusCode::CONFLICT, "同名转换器实例已存在");
    }
    let engine = body.engine.trim().to_ascii_lowercase();
    if !matches!(engine.as_str(), "subconverter" | "adapter") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "不支持的转换器引擎：请使用目录中的 subconverter 或 adapter（自定义适配器镜像）",
        );
    }
    let catalog_item = catalog_entry(&engine).unwrap_or(Value::Null);
    let driver = body
        .driver
        .unwrap_or_else(|| "docker".into())
        .trim()
        .to_ascii_lowercase();
    if !matches!(driver.as_str(), "docker" | "process") {
        return api_error(StatusCode::BAD_REQUEST, "驱动仅支持 docker 或 process");
    }
    let port = body
        .port
        .unwrap_or_else(|| default_port_for_engine(&engine))
        .max(1);
    if port == 0 {
        return api_error(StatusCode::BAD_REQUEST, "端口无效");
    }
    let auto_update = body.auto_update.unwrap_or(false);
    let update_interval_sec = body
        .update_interval_sec
        .unwrap_or(DEFAULT_UPDATE_INTERVAL_SEC)
        .clamp(60, 86_400);
    let env_map = body.env.clone().unwrap_or_default();
    if let Err(err) = validate_env_map(&env_map) {
        return api_error(StatusCode::BAD_REQUEST, &err);
    }
    let mut record = ConverterRecord::new(&name, &engine, &driver);
    record.port = port;
    record.auto_update = auto_update;
    record.update_interval_sec = update_interval_sec;
    record.env_json = serde_json::to_string(&env_map).unwrap_or_else(|_| "{}".into());
    record.token = encrypt_token(
        &format!("adapter-{}", hex::encode(rand::random::<[u8; 16]>())),
        state.config.secret_key.as_deref(),
    );
    if let Some(capabilities) = body.capabilities {
        let normalized = capabilities.normalized();
        if !normalized.is_unconfigured() {
            record.set_capabilities(normalized);
        }
    }
    match driver.as_str() {
        "docker" => {
            let default_image = catalog_item
                .get("image")
                .and_then(Value::as_str)
                .unwrap_or("");
            let raw_image = body
                .image
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(default_image);
            let image = match sanitize_image(raw_image) {
                Ok(image) => image,
                Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
            };
            record.image = image;
            let docker_config = match normalize_docker_config(body.docker_config.unwrap_or_default()) {
                Ok(cfg) => cfg,
                Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
            };
            record.set_docker_config(&docker_config);
            if record.capabilities().is_unconfigured()
                && engine == "subconverter"
            {
                let defaults = crate::routing::default_capabilities_for_engine("subconverter")
                    .unwrap_or_default();
                record.set_capabilities(defaults);
            }
        }
        _ => {
            if engine == "adapter" {
                // Process-based adapters are allowed: binary is exposed on the configured port.
            }
            let command = body.command.unwrap_or_default().trim().to_string();
            let binary_url = match body.binary_url.unwrap_or_default().trim().to_string() {
                value if value.is_empty() => String::new(),
                value => match validate_http_url(&value, "二进制下载地址") {
                    Ok(value) => value,
                    Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
                },
            };
            let binary_sha256 = body
                .binary_sha256
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if !binary_sha256.is_empty()
                && (binary_sha256.len() != 64
                    || !binary_sha256.chars().all(|ch| ch.is_ascii_hexdigit()))
            {
                return api_error(StatusCode::BAD_REQUEST, "SHA256 需为 64 位十六进制字符串");
            }
            if command.is_empty() && binary_url.is_empty() {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "进程模式需要填写启动命令或二进制下载地址",
                );
            }
            if !binary_sha256.is_empty() && binary_url.is_empty() {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "仅在配置二进制下载地址时可提供 SHA256",
                );
            }
            let args: Vec<String> = body
                .args
                .unwrap_or_default()
                .into_iter()
                .map(|arg| arg.chars().take(512).collect::<String>())
                .take(32)
                .collect();
            record.command = command;
            record.args_json = serde_json::to_string(&args).unwrap_or_else(|_| "[]".into());
            record.binary_url = binary_url;
            record.health_url = match validate_http_url(
                &body.health_url.unwrap_or_default(),
                "健康检查地址",
            ) {
                Ok(value) => value,
                Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
            };
            if !record.binary_url.is_empty() {
                let bytes = match download_binary(&state, &record.binary_url).await {
                    Ok(bytes) => bytes,
                    Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
                };
                let digest = sha256_hex_bytes(&bytes);
                if !binary_sha256.is_empty() && binary_sha256 != digest {
                    return api_error(
                        StatusCode::BAD_REQUEST,
                        &format!("二进制 SHA256 校验失败：期望 {binary_sha256}，实际 {digest}"),
                    );
                }
                match write_release_file(&state, &record, &bytes, &digest) {
                    Ok(path) => {
                        record.binary_path = path;
                        record.binary_sha256 = digest;
                    }
                    Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
                }
            }
            if engine == "subconverter" && record.capabilities().is_unconfigured() {
                let defaults = crate::routing::default_capabilities_for_engine("subconverter")
                    .unwrap_or_default();
                record.set_capabilities(defaults);
            }
        }
    }
    let mut record = match state.db.insert_converter(&record) {
        Ok(record) => record,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("创建转换器实例失败：{err}"),
            );
        }
    };
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "converters.install",
        &format!("#{} {}", record.id, record.name),
        &format!("engine={} driver={} image={}", record.engine, record.driver, record.image),
    );
    match start_instance_inner(&state, &mut record).await {
        Ok(_) => {
            let fresh = load_instance(&state, record.id).await.unwrap_or(record);
            Json(json!({
                "ok": true,
                "instance": build_view(&state, &fresh),
            }))
            .into_response()
        }
        Err(err) => {
            let fresh = state.db.get_converter(record.id).ok().flatten().unwrap_or(record);
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "error": err,
                    "instance": build_view(&state, &fresh),
                })),
            )
                .into_response()
        }
    }
}

pub async fn get_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match load_instance(&state, id).await {
        Ok(inst) => Json(json!({ "instance": build_view(&state, &inst) })).into_response(),
        Err(err) => api_error(StatusCode::NOT_FOUND, &err),
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PatchConverterBody {
    pub auto_update: Option<bool>,
    pub update_interval_sec: Option<u64>,
    pub docker_config: Option<DockerConfig>,
}

pub async fn patch_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<PatchConverterBody>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let docker_config = match body.docker_config.clone() {
        Some(raw) => match normalize_docker_config(raw) {
            Ok(cfg) => Some(cfg),
            Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
        },
        None => None,
    };
    let _guard = state.converters.ops.lock().await;
    let mut inst = match load_instance(&state, id).await {
        Ok(inst) => inst,
        Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
    };
    if let Some(auto_update) = body.auto_update {
        inst.auto_update = auto_update;
    }
    if let Some(interval) = body.update_interval_sec {
        inst.update_interval_sec = interval.clamp(60, 86_400);
    }
    if let Some(cfg) = docker_config {
        let message = match reconfigure_docker_instance_locked(&state, inst, cfg).await {
            Ok(message) => message,
            Err(err) => {
                let fresh = state.db.get_converter(id).ok().flatten();
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({
                        "error": err,
                        "instance": fresh.as_ref().map(|inst| build_view(&state, inst)),
                    })),
                )
                    .into_response();
            }
        };
        match load_instance(&state, id).await {
            Ok(fresh) => Json(json!({
                "ok": true,
                "message": message,
                "instance": build_view(&state, &fresh),
            }))
            .into_response(),
            Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
        }
    } else {
        match save_instance(&state, &mut inst).await {
            Ok(()) => Json(json!({ "ok": true, "instance": build_view(&state, &inst) })).into_response(),
            Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
        }
    }
}

pub async fn delete_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match uninstall_instance(&state, id).await {
        Ok(message) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "converters.uninstall",
                &format!("#{id}"),
                &message,
            );
            Json(json!({ "ok": true, "message": message })).into_response()
        }
        Err(err) => api_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub async fn start_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match start_instance(&state, id).await {
        Ok(message) => {
            let inst = load_instance(&state, id).await;
            crate::admin::audit(&state, Some(&headers), "", "converters.start", &format!("#{id}"), &message);
            Json(json!({
                "ok": true,
                "message": message,
                "instance": inst.as_ref().ok().map(|inst| build_view(&state, inst)),
            }))
            .into_response()
        }
        Err(err) => instance_action_error(&state, id, err),
    }
}

fn instance_action_error(state: &AppState, id: i64, err: String) -> Response {
    let inst = state.db.get_converter(id).ok().flatten();
    (
        StatusCode::BAD_GATEWAY,
        Json(json!({
            "error": err,
            "instance": inst.as_ref().map(|inst| build_view(state, inst)),
        })),
    )
        .into_response()
}

pub async fn stop_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match stop_instance(&state, id).await {
        Ok(message) => {
            let inst = load_instance(&state, id).await.ok();
            crate::admin::audit(&state, Some(&headers), "", "converters.stop", &format!("#{id}"), &message);
            Json(json!({ "ok": true, "message": message, "instance": inst.as_ref().map(|inst| build_view(&state, inst)) })).into_response()
        }
        Err(err) => instance_action_error(&state, id, err),
    }
}

pub async fn restart_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match restart_instance(&state, id).await {
        Ok(message) => {
            let inst = load_instance(&state, id).await.ok();
            crate::admin::audit(&state, Some(&headers), "", "converters.restart", &format!("#{id}"), &message);
            Json(json!({ "ok": true, "message": message, "instance": inst.as_ref().map(|inst| build_view(&state, inst)) })).into_response()
        }
        Err(err) => instance_action_error(&state, id, err),
    }
}

pub async fn check_update_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match check_update_instance(&state, id).await {
        Ok(value) => Json(value).into_response(),
        Err(err) => instance_action_error(&state, id, err),
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstanceBody {
    pub sha256: Option<String>,
}

pub async fn update_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Option<Json<UpdateInstanceBody>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let body = body.map(|Json(body)| body).unwrap_or_default();
    match update_instance(&state, id, body.sha256).await {
        Ok(value) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "converters.update",
                &format!("#{id}"),
                &value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("updated")
                    .to_string(),
            );
            Json(value).into_response()
        }
        Err(err) => instance_action_error(&state, id, err),
    }
}

pub async fn rollback_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match rollback_instance_api(&state, id).await {
        Ok(value) => {
            crate::admin::audit(&state, Some(&headers), "", "converters.rollback", &format!("#{id}"), "ok");
            Json(value).into_response()
        }
        Err(err) => instance_action_error(&state, id, err),
    }
}

pub async fn logs_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let tail = query
        .get("tail")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(200);
    match logs_instance(&state, id, tail).await {
        Ok(logs) => Json(json!({ "logs": logs })).into_response(),
        Err(err) => instance_action_error(&state, id, err),
    }
}

pub async fn auto_update_sweep_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let results = auto_update_sweep(&state).await;
    Json(json!({ "ok": true, "results": results })).into_response()
}

// ---------------------------------------------------------------------------
// Metrics-driven weight suggestions (advisory only; never auto-applied)
// ---------------------------------------------------------------------------

pub fn weight_suggestions(state: &AppState) -> Value {
    let snapshot = state.pool.snapshot();
    let items = snapshot.items;
    let mut scored: Vec<(i64, f64, f64, u64, u64, u64, Option<u64>)> = Vec::new();
    let mut total_weight: u32 = 0;
    for item in &items {
        if !item.enabled || item.drain {
            continue;
        }
        total_weight += item.weight.max(1);
        let requests = item.requests.max(1) as f64;
        let success_rate = (item.successes as f64 / requests).clamp(0.0, 1.0);
        let latency = item
            .ewma_latency_ms
            .or(item.probe_latency_ms)
            .unwrap_or(500) as f64;
        let mut score = (0.05 + success_rate) / (1.0 + latency / 400.0);
        if item.circuit == "open" || !item.online {
            score *= 0.2;
        }
        scored.push((
            item.id,
            score,
            success_rate,
            item.requests,
            item.successes,
            item.failures,
            item.ewma_latency_ms.or(item.probe_latency_ms),
        ));
    }
    let score_sum: f64 = scored.iter().map(|item| item.1).sum::<f64>().max(0.0001);
    let target_total = total_weight.max(1);
    let mut suggestions = Vec::new();
    for item in &items {
        let Some(entry) = scored.iter().find(|entry| entry.0 == item.id) else {
            suggestions.push(json!({
                "backendId": item.id,
                "name": item.name,
                "currentWeight": item.weight,
                "suggestedWeight": item.weight,
                "requests": item.requests,
                "successes": item.successes,
                "failures": item.failures,
                "successRate": if item.requests > 0 { item.successes as f64 / item.requests as f64 } else { 0.0 },
                "ewmaLatencyMs": item.ewma_latency_ms,
                "circuit": item.circuit,
                "online": item.online,
                "enabled": item.enabled,
                "drain": item.drain,
                "rationale": if !item.enabled { "后端已禁用，不参与权重建议" } else { "后端处于排空状态，不参与权重建议" },
            }));
            continue;
        };
        let (_, score, success_rate, requests, successes, failures, latency) = *entry;
        if item.requests < 5 {
            suggestions.push(json!({
                "backendId": item.id,
                "name": item.name,
                "currentWeight": item.weight,
                "suggestedWeight": item.weight,
                "requests": requests,
                "successes": successes,
                "failures": failures,
                "successRate": success_rate,
                "ewmaLatencyMs": latency,
                "circuit": item.circuit,
                "online": item.online,
                "enabled": item.enabled,
                "drain": item.drain,
                "lowSample": true,
                "rationale": "请求样本不足（< 5），保持当前权重",
            }));
            continue;
        }
        let share = score / score_sum;
        let suggested = ((share * target_total as f64).round() as i64).clamp(1, 100) as u32;
        let rationale = format!(
            "成功率 {:.0}%，平均延迟 {}ms，建议权重 {}（当前 {}）",
            success_rate * 100.0,
            latency.unwrap_or(0),
            suggested,
            item.weight
        );
        suggestions.push(json!({
            "backendId": item.id,
            "name": item.name,
            "currentWeight": item.weight,
            "suggestedWeight": suggested,
            "requests": requests,
            "successes": successes,
            "failures": failures,
            "successRate": success_rate,
            "ewmaLatencyMs": latency,
            "circuit": item.circuit,
            "online": item.online,
            "enabled": item.enabled,
            "drain": item.drain,
            "rationale": rationale,
        }));
    }
    json!({
        "generatedAt": now_ms(),
        "items": suggestions,
        "notes": [
            "基于成功率、EWMA 延迟与熔断状态计算，仅供参考，不会自动修改后端权重。",
            "请求少于 5 次的后端保持当前权重；应用后可在后端页继续微调。"
        ],
    })
}

pub async fn weight_suggestions_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    Json(weight_suggestions(&state)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> DockerConfig {
        DockerConfig {
            network: " app-net ".into(),
            mounts: vec![
                DockerMount {
                    source: " /srv/conf ".into(),
                    target: " /etc/subconverter ".into(),
                    read_only: true,
                },
                DockerMount {
                    source: "cache-volume".into(),
                    target: "/var/cache".into(),
                    read_only: false,
                },
            ],
            ports: vec![DockerPortMapping {
                host_ip: "127.0.0.1".into(),
                host_port: Some(18080),
                container_port: 8080,
                protocol: "TCP".into(),
            }],
            dns: vec!["1.1.1.1".into(), "2606:4700:4700::1111".into()],
            extra_hosts: vec![DockerExtraHost {
                host: "host.docker.internal".into(),
                ip: "host-gateway".into(),
            }],
            restart_policy: "ON-FAILURE".into(),
        }
    }

    #[test]
    fn docker_config_deserializes_defaults_and_normalizes() {
        let empty: DockerConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.restart_policy, DEFAULT_RESTART_POLICY);
        assert!(empty.network.is_empty());
        let cfg = normalize_docker_config(sample_config()).unwrap();
        assert_eq!(cfg.network, "app-net");
        assert_eq!(cfg.restart_policy, "on-failure");
        assert_eq!(cfg.ports[0].protocol, "tcp");
        assert_eq!(cfg.mounts[0].source, "/srv/conf");
        assert_eq!(cfg.mounts[0].target, "/etc/subconverter");
    }

    #[test]
    fn docker_config_rejects_invalid_values() {
        let mut cfg = sample_config();
        cfg.network = "host".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("host"));

        let mut cfg = sample_config();
        cfg.mounts[0].target = "relative".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("绝对路径"));

        let mut cfg = sample_config();
        cfg.mounts[1].target = "/etc/subconverter".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("重复"));

        let mut cfg = sample_config();
        cfg.dns = vec!["not-an-ip".into()];
        assert!(normalize_docker_config(cfg).unwrap_err().contains("DNS"));

        let mut cfg = sample_config();
        cfg.ports[0].protocol = "icmp".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("协议"));

        let mut cfg = sample_config();
        cfg.ports[0].host_ip = "999.1.1.1".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("宿主机 IP"));

        let mut cfg = sample_config();
        cfg.extra_hosts[0].ip = "invalid-ip".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("IP"));

        let mut cfg = sample_config();
        cfg.restart_policy = "sometimes".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("重启策略"));
    }

    #[test]
    fn container_body_maps_advanced_docker_options() {
        let mut inst = ConverterRecord::new("conv1", "adapter", "docker");
        inst.id = 7;
        inst.port = 8080;
        inst.env_json = r#"{"B":"2","A":"1"}"#.into();
        let mut cfg = sample_config();
        cfg.ports.push(DockerPortMapping {
            host_ip: String::new(),
            host_port: Some(0),
            container_port: 5353,
            protocol: "".into(),
        });
        cfg.ports.push(DockerPortMapping {
            host_ip: "::1".into(),
            host_port: None,
            container_port: 5353,
            protocol: "udp".into(),
        });
        let cfg = normalize_docker_config(cfg).unwrap();
        inst.set_docker_config(&cfg);
        let body = build_container_create_body(
            &inst,
            "sha256:image",
            "subgate-conv1-7-1",
            "app-net",
            "secret-token",
        );
        assert_eq!(body["HostConfig"]["NetworkMode"], "app-net");
        assert_eq!(body["HostConfig"]["RestartPolicy"]["Name"], "on-failure");
        assert_eq!(
            body["HostConfig"]["Binds"],
            json!(["/srv/conf:/etc/subconverter:ro", "cache-volume:/var/cache:rw"])
        );
        assert_eq!(
            body["HostConfig"]["PortBindings"]["8080/tcp"][0],
            json!({ "HostIp": "127.0.0.1", "HostPort": "18080" })
        );
        assert_eq!(
            body["HostConfig"]["PortBindings"]["5353/tcp"][0],
            json!({ "HostIp": "", "HostPort": "" })
        );
        assert_eq!(
            body["HostConfig"]["PortBindings"]["5353/udp"][0],
            json!({ "HostIp": "::1", "HostPort": "" })
        );
        assert!(body["ExposedPorts"].get("8080/tcp").is_some());
        assert!(body["ExposedPorts"].get("5353/tcp").is_some());
        assert!(body["ExposedPorts"].get("5353/udp").is_some());
        assert_eq!(body["HostConfig"]["DNS"], json!(["1.1.1.1", "2606:4700:4700::1111"]));
        assert_eq!(
            body["HostConfig"]["ExtraHosts"],
            json!(["host.docker.internal:host-gateway"])
        );
        assert_eq!(
            body["Env"],
            json!([
                "A=1",
                "B=2",
                "SUBGATE_ADAPTER_TOKEN=secret-token",
                "SUBGATE_MANAGED_INSTANCE=conv1"
            ])
        );
        assert_eq!(
            body["NetworkingConfig"]["EndpointsConfig"]["app-net"]["Aliases"],
            json!(["subgate-conv1-7-1"])
        );
    }

    #[test]
    fn managed_backend_tags_preserve_custom_labels() {
        assert_eq!(
            managed_backend_tags("managed,subconverter,东京", "subconverter"),
            "managed,subconverter,东京"
        );
        assert_eq!(
            managed_backend_tags("东京，主力", "adapter"),
            "managed,adapter,东京,主力"
        );
        assert_eq!(managed_backend_tags("managed,adapter", "subconverter"), "managed,subconverter");
    }

    use crate::config::ServerConfig;
    use crate::db::GuardDatabase;

    #[test]
    fn reconcile_resets_stale_process_instances_but_keeps_docker() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let mut cfg = ServerConfig::from_env();
        cfg.converters_dir = std::env::temp_dir()
            .join(format!("subgate-reconcile-{}", now_ms()))
            .to_string_lossy()
            .to_string();
        let p_backend = db
            .insert_backend_with_caps(
                "转换器:p1",
                "http://127.0.0.1:9",
                "",
                1,
                true,
                false,
                None,
                "managed",
                "subconverter",
                BackendCapabilities::default(),
                "managed",
            )
            .unwrap();
        let mut proc_rec = ConverterRecord::new("p1", "subconverter", "process");
        proc_rec.status = "running".into();
        proc_rec.backend_id = Some(p_backend.id);
        proc_rec.port = 9;
        let proc_rec = db.insert_converter(&proc_rec).unwrap();

        let d_backend = db
            .insert_backend_with_caps(
                "转换器:d1",
                "http://127.0.0.1:8",
                "",
                1,
                true,
                false,
                None,
                "managed",
                "subconverter",
                BackendCapabilities::default(),
                "managed",
            )
            .unwrap();
        let mut docker_rec = ConverterRecord::new("d1", "subconverter", "docker");
        docker_rec.status = "running".into();
        docker_rec.backend_id = Some(d_backend.id);
        docker_rec.port = 8;
        let docker_rec = db.insert_converter(&docker_rec).unwrap();

        reconcile_process_instances(&cfg, &db);

        let after_proc = db.get_converter(proc_rec.id).unwrap().unwrap();
        assert_eq!(after_proc.status, "stopped");
        assert_eq!(after_proc.message, "服务重启后需重新启动");
        assert!(!db.get_backend(p_backend.id).unwrap().unwrap().enabled);
        let after_docker = db.get_converter(docker_rec.id).unwrap().unwrap();
        assert_eq!(after_docker.status, "running");
        assert!(db.get_backend(d_backend.id).unwrap().unwrap().enabled);
    }
}
