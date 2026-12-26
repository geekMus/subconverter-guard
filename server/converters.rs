use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex as AsyncMutex;

use crate::app::AppState;
use crate::db::now_ms;
use crate::upstream::encrypt_token;

static RELEASE_COUNTER: AtomicU64 = AtomicU64::new(1);
static DIRECT_HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

const DOCKER_ONLY_ERROR: &str = "仅支持 Docker 驱动的转换器；受管进程模式已移除，请卸载该实例并改用 Docker 重新安装";

/// HTTP client that never uses system/env proxies. Used for Docker API and container
/// health checks on private container networks.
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
    pub token: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ConverterRecord {
    pub(crate) fn new(name: &str, engine: &str, driver: &str) -> Self {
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
            token: String::new(),
            created_at: 0,
            updated_at: 0,
        }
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

const MAX_CONVERTER_TASKS: usize = 40;
const MAX_TASK_LOG_LINES: usize = 500;

#[derive(Debug, Clone)]
struct ConverterTaskLog {
    at: i64,
    level: String,
    text: String,
}

#[derive(Debug, Clone)]
struct ConverterTask {
    id: u64,
    action: String,
    instance_id: Option<i64>,
    instance_name: String,
    status: String,
    stage: String,
    stage_label: String,
    message: String,
    error: String,
    created_at: i64,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    logs: Vec<ConverterTaskLog>,
}

impl ConverterTask {
    fn is_active(&self) -> bool {
        self.status == "queued" || self.status == "running"
    }

    fn summary_json(&self) -> Value {
        json!({
            "id": self.id,
            "action": self.action,
            "instanceId": self.instance_id,
            "instanceName": self.instance_name,
            "status": self.status,
            "stage": self.stage,
            "stageLabel": self.stage_label,
            "message": self.message,
            "error": if self.error.is_empty() { Value::Null } else { json!(self.error) },
            "createdAt": self.created_at,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "logCount": self.logs.len(),
        })
    }

    fn detail_json(&self) -> Value {
        let mut value = self.summary_json();
        let logs: Vec<Value> = self
            .logs
            .iter()
            .map(|line| json!({ "at": line.at, "level": line.level, "text": line.text }))
            .collect();
        value["logs"] = json!(logs);
        value
    }
}

#[derive(Default)]
struct ConverterTaskStore {
    next_id: u64,
    tasks: VecDeque<ConverterTask>,
}

impl ConverterTaskStore {
    fn create(&mut self, action: &str, instance_id: Option<i64>, instance_name: &str) -> u64 {
        let now = now_ms();
        let floor = now as u64 * 1000;
        if self.next_id < floor {
            self.next_id = floor;
        }
        self.next_id += 1;
        let id = self.next_id;
        while self.tasks.len() >= MAX_CONVERTER_TASKS {
            if let Some(pos) = self.tasks.iter().position(|task| !task.is_active()) {
                self.tasks.remove(pos);
            } else {
                self.tasks.pop_front();
            }
        }
        self.tasks.push_back(ConverterTask {
            id,
            action: action.to_string(),
            instance_id,
            instance_name: instance_name.to_string(),
            status: "queued".into(),
            stage: "queued".into(),
            stage_label: "排队等待".into(),
            message: "等待执行".into(),
            error: String::new(),
            created_at: now,
            started_at: None,
            finished_at: None,
            logs: vec![ConverterTaskLog {
                at: now,
                level: "info".into(),
                text: "任务已创建，等待执行".into(),
            }],
        });
        id
    }

    fn task(&self, id: u64) -> Option<&ConverterTask> {
        self.tasks.iter().find(|task| task.id == id)
    }

    fn task_mut(&mut self, id: u64) -> Option<&mut ConverterTask> {
        self.tasks.iter_mut().find(|task| task.id == id)
    }

    fn list_json(&self) -> Vec<Value> {
        self.tasks.iter().rev().map(ConverterTask::summary_json).collect()
    }

    fn active_count(&self) -> usize {
        self.tasks.iter().filter(|task| task.is_active()).count()
    }
}

#[derive(Clone, Default)]
pub struct ConverterService {
    pub ops: Arc<AsyncMutex<()>>,
    tasks: Arc<StdMutex<ConverterTaskStore>>,
}

impl ConverterService {
    pub fn new() -> Self {
        Self::default()
    }

    fn tasks(&self) -> std::sync::MutexGuard<'_, ConverterTaskStore> {
        self.tasks.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn create_task(&self, action: &str, instance_id: Option<i64>, instance_name: &str) -> u64 {
        self.tasks().create(action, instance_id, instance_name)
    }

    fn update_task(&self, id: u64, apply: impl FnOnce(&mut ConverterTask)) {
        if let Some(task) = self.tasks().task_mut(id) {
            apply(task);
        }
    }

    fn task_summary(&self, id: u64) -> Option<Value> {
        self.tasks().task(id).map(ConverterTask::summary_json)
    }

    fn task_detail(&self, id: u64) -> Option<Value> {
        self.tasks().task(id).map(ConverterTask::detail_json)
    }

    fn tasks_snapshot(&self) -> (Vec<Value>, usize) {
        let store = self.tasks();
        (store.list_json(), store.active_count())
    }
}

#[derive(Clone, Default)]
struct TaskReporter {
    service: Option<Arc<ConverterService>>,
    task_id: Option<u64>,
}

impl TaskReporter {
    fn new(service: Arc<ConverterService>, task_id: u64) -> Self {
        Self {
            service: Some(service),
            task_id: Some(task_id),
        }
    }

    fn noop() -> Self {
        Self::default()
    }

    fn log(&self, level: &str, text: impl Into<String>) {
        let raw = text.into();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let clipped: String = trimmed.chars().take(600).collect();
        let at = now_ms();
        let (Some(service), Some(task_id)) = (&self.service, self.task_id) else {
            return;
        };
        service.update_task(task_id, |task| {
            task.logs.push(ConverterTaskLog {
                at,
                level: level.to_string(),
                text: clipped,
            });
            if task.logs.len() > MAX_TASK_LOG_LINES {
                let overflow = task.logs.len() - MAX_TASK_LOG_LINES;
                task.logs.drain(0..overflow);
            }
        });
    }

    fn info(&self, text: impl Into<String>) {
        self.log("info", text);
    }

    fn success(&self, text: impl Into<String>) {
        self.log("success", text);
    }

    fn warn(&self, text: impl Into<String>) {
        self.log("warn", text);
    }

    fn error(&self, text: impl Into<String>) {
        self.log("error", text);
    }

    fn stage(&self, stage: &str, label: &str, message: impl Into<String>) {
        let message = message.into();
        let (Some(service), Some(task_id)) = (&self.service, self.task_id) else {
            return;
        };
        service.update_task(task_id, |task| {
            task.stage = stage.to_string();
            task.stage_label = label.to_string();
            task.message = message;
        });
    }

    fn set_instance_id(&self, instance_id: i64) {
        let (Some(service), Some(task_id)) = (&self.service, self.task_id) else {
            return;
        };
        service.update_task(task_id, |task| {
            task.instance_id = Some(instance_id);
        });
    }

    fn mark_running(&self, stage: &str, label: &str, message: &str) {
        let now = now_ms();
        let (Some(service), Some(task_id)) = (&self.service, self.task_id) else {
            return;
        };
        service.update_task(task_id, |task| {
            task.status = "running".into();
            task.started_at = Some(now);
            task.stage = stage.to_string();
            task.stage_label = label.to_string();
            task.message = message.to_string();
        });
    }

    fn finish_ok(&self, message: &str) {
        let now = now_ms();
        let text = if message.trim().is_empty() { "操作已完成" } else { message.trim() };
        let (Some(service), Some(task_id)) = (&self.service, self.task_id) else {
            return;
        };
        service.update_task(task_id, |task| {
            task.status = "success".into();
            task.finished_at = Some(now);
            task.stage = "done".into();
            task.stage_label = "已完成".into();
            task.message = text.to_string();
            task.error.clear();
            let repeated = task.logs.last().is_some_and(|line| line.text == text);
            if !repeated {
                task.logs.push(ConverterTaskLog {
                    at: now,
                    level: "success".into(),
                    text: text.to_string(),
                });
            }
        });
    }

    fn finish_err(&self, error: &str) {
        let now = now_ms();
        let text = if error.trim().is_empty() { "操作失败" } else { error.trim() };
        let (Some(service), Some(task_id)) = (&self.service, self.task_id) else {
            return;
        };
        service.update_task(task_id, |task| {
            task.status = "error".into();
            task.finished_at = Some(now);
            task.stage = "failed".into();
            task.stage_label = "执行失败".into();
            task.message = text.to_string();
            task.error = text.to_string();
            let final_text = format!("执行失败：{text}");
            let repeated = task.logs.last().is_some_and(|line| line.text == final_text);
            if !repeated {
                task.logs.push(ConverterTaskLog {
                    at: now,
                    level: "error".into(),
                    text: final_text,
                });
            }
        });
    }
}

fn query_wants_async(query: &HashMap<String, String>) -> bool {
    query
        .get("async")
        .is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

fn spawn_converter_task<F, Fut>(
    state: &AppState,
    action: &str,
    instance_id: Option<i64>,
    instance_name: &str,
    initial_stage: &str,
    initial_label: &str,
    work: F,
) -> Value
where
    F: FnOnce(AppState, TaskReporter) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<String, String>> + Send + 'static,
{
    let service = state.converters.clone();
    let task_id = service.create_task(action, instance_id, instance_name);
    let reporter = TaskReporter::new(service.clone(), task_id);
    let summary = service.task_summary(task_id).unwrap_or(Value::Null);
    let st = state.clone();
    let task_reporter = reporter.clone();
    let stage = initial_stage.to_string();
    let label = initial_label.to_string();
    tokio::spawn(async move {
        let guard = match st.converters.ops.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                task_reporter.info("等待前一个转换器操作完成...");
                st.converters.ops.lock().await
            }
        };
        task_reporter.mark_running(&stage, &label, &format!("正在{label}..."));
        task_reporter.info(format!("开始执行：{label}"));
        match work(st.clone(), task_reporter.clone()).await {
            Ok(message) => task_reporter.finish_ok(&message),
            Err(error) => task_reporter.finish_err(&error),
        }
        drop(guard);
    });
    summary
}

fn accepted_task(task: Value) -> Response {
    (
        StatusCode::ACCEPTED,
        Json(json!({ "ok": true, "async": true, "task": task })),
    )
        .into_response()
}

pub const DOCKER_DEFAULT_RESTART_POLICY: &str = "no";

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
#[derive(Default)]
pub struct DockerConfig {
    pub network: String,
    pub ip_address: String,
    pub mounts: Vec<DockerMount>,
    pub ports: Vec<DockerPortMapping>,
    pub dns: Vec<String>,
    pub extra_hosts: Vec<DockerExtraHost>,
    pub restart_policy: String,
}


impl DockerConfig {
    pub fn normalized(&self) -> Self {
        let mut cfg = self.clone();
        cfg.network = cfg.network.trim().to_string();
        cfg.ip_address = cfg.ip_address.trim().to_string();
        cfg.restart_policy = cfg.restart_policy.trim().to_ascii_lowercase();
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
    if !cfg.ip_address.is_empty() && cfg.ip_address.parse::<std::net::Ipv4Addr>().is_err() {
        return Err("容器 IP 需为有效的 IPv4 地址（例如 172.20.0.23）".into());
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
        port.protocol = port.protocol.trim().to_ascii_lowercase();
        if !port.protocol.is_empty() && !matches!(port.protocol.as_str(), "tcp" | "udp") {
            return Err(format!("端口映射 #{} 的协议仅支持 tcp 或 udp", index + 1));
        }
        if port.container_port == 0 {
            return Err(format!("端口映射 #{} 的容器端口无效", index + 1));
        }
        if port.host_port == Some(0) {
            port.host_port = None;
        }
        if !port.host_ip.is_empty() && port.host_port.is_none() {
            return Err(format!(
                "端口映射 #{} 填写宿主机 IP 时需同时填写宿主机端口",
                index + 1
            ));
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
        "" | "no" | "always" | "unless-stopped" | "on-failure" => cfg.restart_policy.clone(),
        _ => return Err("重启策略仅支持 no、on-failure、always、unless-stopped".into()),
    };
    Ok(cfg)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerNetworkDetail {
    pub name: String,
    pub driver: String,
    pub subnet: String,
    pub gateway: String,
    pub used_ips: Vec<String>,
    pub supports_static_ip: bool,
}

fn parse_ipv4_subnet(subnet: &str) -> Option<(std::net::Ipv4Addr, u8)> {
    let (address, prefix) = subnet.trim().split_once('/')?;
    let address = address.parse::<std::net::Ipv4Addr>().ok()?;
    let prefix = prefix.parse::<u8>().ok()?;
    if prefix > 32 {
        return None;
    }
    Some((address, prefix))
}

fn validate_static_ip(
    details: &[DockerNetworkDetail],
    network: &str,
    ip: &str,
) -> Result<(), String> {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let address = trimmed
        .parse::<std::net::Ipv4Addr>()
        .map_err(|_| "容器 IP 需为有效的 IPv4 地址（例如 172.20.0.23）".to_string())?;
    if network == "bridge" {
        return Err(
            "Docker 默认 bridge 网络不支持固定容器 IP，请选择自定义网络，或留空容器 IP 由 Docker 自动分配"
                .into(),
        );
    }
    let detail = details
        .iter()
        .find(|item| item.name == network)
        .ok_or_else(|| format!("未找到 Docker 网络：{network}"))?;
    let (base, prefix) = parse_ipv4_subnet(&detail.subnet).ok_or_else(|| {
        format!("网络 {network} 未配置可用的 IPv4 子网，无法设置固定容器 IP")
    })?;
    if prefix > 30 {
        return Err(format!("网络 {network} 的子网 {} 过小，无法分配固定容器 IP", detail.subnet));
    }
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    let base_num = u32::from(base);
    let network_num = base_num & mask;
    let broadcast = network_num | !mask;
    let ip_num = u32::from(address);
    if ip_num <= network_num || ip_num >= broadcast {
        return Err(format!(
            "IP {trimmed} 不在网络 {network} 的可用主机范围内（子网 {}）",
            detail.subnet
        ));
    }
    if detail.gateway.parse::<std::net::Ipv4Addr>().ok() == Some(address) {
        return Err(format!(
            "IP {trimmed} 是网络 {network} 的网关地址，请使用其他地址"
        ));
    }
    Ok(())
}

fn has_fixed_host_ports(cfg: &DockerConfig) -> bool {
    cfg.ports
        .iter()
        .any(|port| port.host_port.is_some_and(|value| value > 0))
}

fn needs_stop_before_recreate(cfg: &DockerConfig) -> bool {
    has_fixed_host_ports(cfg) || !cfg.ip_address.is_empty()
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
) -> Value {
    let cfg = inst.docker_config();
    let mut env_pairs = inst.env();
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
        let Some(host_port) = mapping.host_port else {
            continue;
        };
        let binding = json!({
            "HostIp": mapping.host_ip,
            "HostPort": host_port.to_string(),
        });
        if let Some(items) = port_bindings
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
        {
            items.push(binding);
        }
    }
    let restart_policy = if cfg.restart_policy.is_empty() {
        DOCKER_DEFAULT_RESTART_POLICY
    } else {
        cfg.restart_policy.as_str()
    };
    let mut host_config = json!({
        "NetworkMode": network,
        "RestartPolicy": { "Name": restart_policy },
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
    let mut endpoint = serde_json::Map::new();
    endpoint.insert("Aliases".into(), json!([container_name]));
    if !cfg.ip_address.is_empty() {
        endpoint.insert(
            "IPAMConfig".into(),
            json!({ "IPv4Address": cfg.ip_address }),
        );
    }
    let mut endpoints = serde_json::Map::new();
    endpoints.insert(network.to_string(), Value::Object(endpoint));
    let mut networking = serde_json::Map::new();
    networking.insert("EndpointsConfig".into(), Value::Object(endpoints));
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
        "NetworkingConfig": Value::Object(networking),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
pub struct ConverterSettings {
    pub docker_api_url: String,
    pub docker_network: String,
}


impl ConverterSettings {
    fn normalized(self) -> Self {
        Self {
            docker_api_url: self.docker_api_url.trim().trim_end_matches('/').to_string(),
            docker_network: self.docker_network.trim().to_string(),
        }
    }
}

fn stored_converter_settings(state: &AppState) -> Option<ConverterSettings> {
    state
        .db
        .get_app_setting(CONVERTER_SETTINGS_KEY)
        .and_then(|raw| serde_json::from_str::<ConverterSettings>(&raw).ok())
}

/// 解析 Docker 连接地址及其来源：已挂载的本机 socket 优先，其次手动保存值，最后环境变量。
fn resolve_docker_settings(
    stored_url: Option<&str>,
    env_url: &str,
    detected: Option<String>,
) -> (String, &'static str) {
    if let Some(detected) = detected
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return (detected, "detected");
    }
    if let Some(saved) = stored_url.map(str::trim).filter(|value| !value.is_empty()) {
        return (resolve_docker_endpoint(saved), "saved");
    }
    let env_value = env_url.trim();
    if !env_value.is_empty() {
        return (resolve_docker_endpoint(env_value), "env");
    }
    (String::new(), "none")
}

fn effective_settings_with_meta(state: &AppState) -> (ConverterSettings, &'static str, String) {
    let stored = stored_converter_settings(state);
    let stored_url = stored.as_ref().map(|settings| settings.docker_api_url.as_str());
    let raw_network = stored
        .as_ref()
        .map(|settings| settings.docker_network.as_str())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(state.config.docker_network.as_str());
    let detected = detected_local_docker_endpoint();
    let detected_value = detected.clone().unwrap_or_default();
    let (docker_api_url, source) =
        resolve_docker_settings(stored_url, &state.config.docker_api_url, detected);
    (
        ConverterSettings {
            docker_api_url,
            docker_network: raw_network.to_string(),
        }
        .normalized(),
        source,
        detected_value,
    )
}

fn effective_settings(state: &AppState) -> ConverterSettings {
    effective_settings_with_meta(state).0
}

fn settings_payload(
    settings: &ConverterSettings,
    source: &str,
    detected: &str,
) -> Value {
    json!({
        "dockerApiUrl": settings.docker_api_url,
        "dockerNetwork": settings.docker_network,
        "dockerConfigured": !settings.docker_api_url.is_empty(),
        "dockerApiUrlSource": source,
        "detectedDockerApiUrl": detected,
    })
}

pub fn catalog() -> Vec<Value> {
    vec![json!({
        "id": "subconverter",
        "name": "subconverter",
        "description": "订阅转换引擎，内置 asdlokj1qpi23 社区增强版镜像，支持 Clash / Sing-box / Surge / QuanX 等格式与 anytls、mieru、hysteria2、tuic 等新协议。",
        "driver": "docker",
        "engine": "subconverter",
        "protocol": "subconverter",
        "image": "asdlokj1qpi23/subconverter:latest",
        "imageRepository": "asdlokj1qpi23/subconverter",
        "imageRepositories": [
            "asdlokj1qpi23/subconverter",
        ],
        "images": [
            {
                "id": "latest",
                "label": "社区增强版",
                "tag": "latest",
                "image": "asdlokj1qpi23/subconverter:latest",
                "description": "社区增强版（v0.9.9 系列），支持 Sing-box / Clash Meta 与 anytls、mieru、hysteria2、tuic 等新协议；自定义镜像可使用 docker.1ms.run 等镜像前缀。",
            },
        ],
        "defaultPort": 25500,
        "containerPort": 25500,
        "healthPath": "/version",
        "multiInstance": true,
        "requiresImage": true,
        "docsUrl": "https://hub.docker.com/r/asdlokj1qpi23/subconverter",
        "tags": ["docker", "内置推荐", "subconverter"],
    })]
}

fn catalog_entry(engine: &str) -> Option<Value> {
    catalog().into_iter().find(|item| item["id"] == engine)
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

fn engine_image_repositories(engine: &str) -> Vec<String> {
    let mut repositories: Vec<String> = Vec::new();
    if let Some(item) = catalog_entry(engine) {
        if let Some(list) = item.get("imageRepositories").and_then(Value::as_array) {
            for value in list {
                let Some(repository) = value.as_str().map(str::trim).filter(|repo| !repo.is_empty())
                else {
                    continue;
                };
                if !repositories.iter().any(|existing| existing == repository) {
                    repositories.push(repository.to_string());
                }
            }
        }
        if let Some(primary) = item
            .get("imageRepository")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|repo| !repo.is_empty())
            && !repositories.iter().any(|existing| existing == primary)
        {
            repositories.insert(0, primary.to_string());
        }
    }
    if repositories.is_empty() {
        repositories.push("asdlokj1qpi23/subconverter".into());
    }
    repositories
}

fn image_repository_path(image: &str) -> String {
    let without_digest = image.split('@').next().unwrap_or(image);
    let last_slash = without_digest.rfind('/');
    let last_colon = without_digest.rfind(':');
    match last_colon {
        Some(index) if last_slash.is_none_or(|slash| index > slash) => without_digest[..index].to_string(),
        _ => without_digest.to_string(),
    }
}

/// 仅允许使用所选转换器受支持的镜像仓库；自定义纯标签会自动补全为默认仓库地址。
fn normalize_converter_image(engine: &str, raw: &str) -> Result<String, String> {
    let repositories = engine_image_repositories(engine);
    let primary = repositories
        .first()
        .map(String::as_str)
        .unwrap_or("asdlokj1qpi23/subconverter");
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请选择或填写镜像".into());
    }
    let candidate = if trimmed.contains('/') {
        trimmed.to_string()
    } else {
        format!("{primary}:{trimmed}")
    };
    let image = sanitize_image(&candidate)?;
    let path = image_repository_path(&image);
    let allowed = repositories.iter().any(|repository| {
        path == *repository
            || path
                .strip_suffix(repository.as_str())
                .is_some_and(|prefix| prefix.ends_with('/'))
    });
    if !allowed {
        return Err(format!(
            "所选转换器仅允许使用受支持的镜像仓库（{}），不能使用其他镜像：{image}",
            repositories.join("、")
        ));
    }
    Ok(image)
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

pub(crate) fn migrate_managed_backend_names(db: &crate::db::GuardDatabase) {
    let Ok(instances) = db.list_converters() else {
        return;
    };
    for inst in instances {
        let Some(backend_id) = inst.backend_id else {
            continue;
        };
        let Ok(Some(mut backend)) = db.get_backend(backend_id) else {
            continue;
        };
        if backend.source == "managed" && backend.name != inst.name {
            backend.name = inst.name;
            backend.updated_at = now_ms();
            let _ = db.update_backend(&backend);
        }
    }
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
    let (repo_part, tag) = if let Some((repo, digest)) = rest.split_once('@') {
        (repo.to_string(), digest.to_string())
    } else {
        match rest.rsplit_once(':') {
            Some((repo, tag)) if !tag.contains('/') => (repo.to_string(), tag.to_string()),
            _ => (rest.to_string(), "latest".to_string()),
        }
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
    crate::net_guard::parse_and_validate_url(
        &manifest_url,
        crate::net_guard::OutboundPolicy::PublicOnly,
    )
    .map_err(|err| format!("镜像仓库地址受限：{}", err.message()))?;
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
    if response.status() == 401 && token.is_none()
        && let Some(challenge) = response
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .and_then(parse_bearer_challenge)
        {
            let (realm, service, scope) = challenge;
            let service = service.unwrap_or_default();
            let scope = scope.unwrap_or_else(|| format!("repository:{repo}:pull"));
            let pairs = [("service", service.as_str()), ("scope", scope.as_str())];
            let realm_valid = crate::net_guard::parse_and_validate_url(
                &realm,
                crate::net_guard::OutboundPolicy::PublicOnly,
            )
            .is_ok_and(|u| u.scheme() == "https");
            let token_url = format!("{realm}?{}", qs(&pairs));
            if realm_valid
                && let Ok(token_res) = http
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

const DEFAULT_DOCKER_SOCKET: &str = "/var/run/docker.sock";

fn normalize_docker_endpoint(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 512
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("Docker 连接地址格式无效".into());
    }
    if value.starts_with("unix:") {
        let Some(path) = value.strip_prefix("unix://") else {
            return Err("unix socket 地址格式应为 unix:///var/run/docker.sock".into());
        };
        let path = path.trim_end_matches('/');
        if path.is_empty() || !path.starts_with('/') {
            return Err("unix:// 地址必须使用绝对路径，例如 unix:///var/run/docker.sock".into());
        }
        return Ok(format!("unix://{path}"));
    }
    if value.starts_with("npipe:") {
        parse_npipe_path(value)?;
        return Ok(value.to_string());
    }
    let check_not_metadata = |parsed: &url::Url| -> Result<(), String> {
        if let Err(crate::net_guard::OutboundError::BlockedMetadata) =
            crate::net_guard::validate_url_syntax(
                parsed,
                crate::net_guard::OutboundPolicy::AllowPrivate,
            )
        {
            return Err("Docker 连接地址不能指向云元数据服务".into());
        }
        Ok(())
    };
    if let Some(rest) = value.strip_prefix("tcp://") {
        if rest.is_empty() {
            return Err("tcp:// 地址缺少主机端口，例如 tcp://127.0.0.1:2375".into());
        }
        let candidate = format!("http://{rest}");
        let parsed = url::Url::parse(&candidate)
            .map_err(|_| "Docker 连接地址不是有效的 URL".to_string())?;
        if parsed.host_str().is_none() {
            return Err("Docker 连接地址缺少主机名".into());
        }
        check_not_metadata(&parsed)?;
        return Ok(candidate.trim_end_matches('/').to_string());
    }
    if !value.contains("://") {
        let candidate = format!("http://{value}");
        let parsed = url::Url::parse(&candidate)
            .map_err(|_| "Docker 连接地址不是有效的 URL".to_string())?;
        if parsed.host_str().is_none() {
            return Err("Docker 连接地址缺少主机名".into());
        }
        check_not_metadata(&parsed)?;
        return Ok(candidate.trim_end_matches('/').to_string());
    }
    let parsed = url::Url::parse(value)
        .map_err(|_| "Docker 连接地址不是有效的 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Docker 连接地址仅支持 unix://、npipe://、tcp://、http:// 或 https://".into());
    }
    check_not_metadata(&parsed)?;
    Ok(value.trim_end_matches('/').to_string())
}

fn parse_npipe_path(value: &str) -> Result<Option<String>, String> {
    if !value.starts_with("npipe:") {
        return Ok(None);
    }
    let Some(rest) = value.strip_prefix("npipe://") else {
        return Err("npipe 地址格式应为 npipe:////./pipe/docker_engine".into());
    };
    let trimmed = rest.trim_start_matches('/');
    let cleaned = trimmed
        .strip_prefix("./")
        .unwrap_or(trimmed)
        .trim_start_matches('/');
    if cleaned.is_empty()
        || !cleaned.chars().any(|ch| ch.is_ascii_alphanumeric())
        || !cleaned
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/'))
    {
        return Err("npipe 地址格式无效，应类似 npipe:////./pipe/docker_engine".into());
    }
    Ok(Some(format!(r"\\.\{}", cleaned.replace('/', r"\"))))
}

fn detected_local_docker_endpoint() -> Option<String> {
    #[cfg(all(unix, not(test)))]
    {
        use std::os::unix::fs::FileTypeExt;
        for path in [DEFAULT_DOCKER_SOCKET, "/run/docker.sock"] {
            if std::fs::metadata(path)
                .map(|meta| meta.file_type().is_socket())
                .unwrap_or(false)
            {
                return Some(format!("unix://{path}"));
            }
        }
    }
    None
}

fn resolve_docker_endpoint(configured: &str) -> String {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        detected_local_docker_endpoint().unwrap_or_default()
    } else {
        trimmed.to_string()
    }
}

#[cfg(unix)]
fn docker_socket_transport(endpoint: &str) -> Result<(String, reqwest::Client), String> {
    use std::os::unix::fs::FileTypeExt;
    let path = endpoint.strip_prefix("unix://").unwrap_or(endpoint);
    let meta = std::fs::metadata(path).map_err(|err| {
        format!(
            "无法访问 Docker socket（{path}）：{err}。请在创建 Subgate 容器时，把宿主机文件 {DEFAULT_DOCKER_SOCKET} 挂载到容器内同一路径 {DEFAULT_DOCKER_SOCKET}（DPanel 在「挂载目录」中分别填写宿主机路径与容器内路径），不要留空或使用匿名卷"
        )
    })?;
    if !meta.file_type().is_socket() {
        return Err(format!(
            "Docker socket 路径不是宿主机的 Unix socket 文件：{path}。请删除该路径上的匿名卷或目录，并把宿主机文件 {DEFAULT_DOCKER_SOCKET} 重新挂载到容器内同一路径"
        ));
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(16)
        .unix_socket(path)
        .build()
        .map_err(|err| format!("初始化 Docker socket 连接失败：{err}"))?;
    Ok(("http://localhost".to_string(), client))
}

#[cfg(not(unix))]
fn docker_socket_transport(_endpoint: &str) -> Result<(String, reqwest::Client), String> {
    Err("当前系统不支持 unix:// Docker socket，请改用 tcp:// 或 http:// Docker API 地址".into())
}

#[cfg(windows)]
fn docker_npipe_transport(pipe: &str) -> Result<(String, reqwest::Client), String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(16)
        .windows_named_pipe(pipe.to_string())
        .build()
        .map_err(|err| format!("初始化 Docker named pipe 连接失败：{err}"))?;
    Ok(("http://localhost".to_string(), client))
}

#[cfg(not(windows))]
fn docker_npipe_transport(_pipe: &str) -> Result<(String, reqwest::Client), String> {
    Err("当前系统不支持 npipe://（仅 Windows 可用），请使用 unix:// 或 http:// Docker API 地址".into())
}

struct DockerClient {
    base: String,
    prefix: String,
    http: reqwest::Client,
}

impl DockerClient {
    async fn connect(raw: &str, http: &reqwest::Client) -> Result<Self, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(format!(
                "未检测到可用的 Docker 连接：请把宿主机 Docker socket {DEFAULT_DOCKER_SOCKET} 挂载到容器内同一路径，或在「转换器 → Docker 设置」或环境变量 DOCKER_API_URL、DOCKER_HOST 中配置连接地址"
            ));
        }
        let endpoint = normalize_docker_endpoint(raw)?;
        let (base, client) = if endpoint.starts_with("unix://") {
            docker_socket_transport(&endpoint)?
        } else if endpoint.starts_with("npipe:") {
            let pipe = parse_npipe_path(&endpoint)?
                .ok_or_else(|| "npipe 地址格式无效".to_string())?;
            docker_npipe_transport(&pipe)?
        } else {
            (endpoint.clone(), http.clone())
        };
        let version: Value = client
            .get(format!("{base}/version"))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|err| {
                if endpoint.starts_with("unix://") {
                    format!(
                        "无法连接 Docker socket（{endpoint}）：{}。请确认 Subgate 容器已把宿主机文件 {DEFAULT_DOCKER_SOCKET} 挂载到容器内同一路径，且当前进程有读取权限",
                        err.without_url()
                    )
                } else if endpoint.starts_with("npipe:") {
                    format!(
                        "无法连接 Docker named pipe（{endpoint}）：{}",
                        err.without_url()
                    )
                } else {
                    let safe_base = crate::net_proxy::redact_proxy_credentials(&base);
                    format!(
                        "无法连接 Docker API（{safe_base}）：{}",
                        err.without_url()
                    )
                }
            })?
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
            http: client,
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
            Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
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

    async fn pull_image(&self, image: &str, reporter: &TaskReporter) -> Result<(), String> {
        let (_, repo, tag) = parse_image_ref(image);
        let full_repo = {
            let (registry, _, _) = parse_image_ref(image);
            if registry == "docker.io" {
                repo.strip_prefix("library/").unwrap_or(&repo).to_string()
            } else {
                format!("{registry}/{repo}")
            }
        };
        let (from_image, tag_param) = if tag.starts_with("sha256:") {
            (format!("{full_repo}@{tag}"), "")
        } else {
            (full_repo, tag.as_str())
        };
        let mut params = vec![("fromImage", from_image.as_str())];
        if !tag_param.is_empty() {
            params.push(("tag", tag_param));
        }
        let url = self.url(&format!("/images/create?{}", qs(&params)));
        reporter.info(format!("开始拉取镜像：{image}"));
        let mut response = self
            .http
            .post(url)
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|err| format!("拉取镜像失败：{}", err.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!(
                "拉取镜像失败：HTTP {} {}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        let mut buffer = String::new();
        let mut last_progress: HashMap<String, (String, i64)> = HashMap::new();
        let mut saw_event = false;
        loop {
            let chunk = response
                .chunk()
                .await
                .map_err(|err| format!("读取镜像拉取进度失败：{}", err.without_url()))?;
            let Some(chunk) = chunk else {
                break;
            };
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buffer.find('\n') {
                let line: String = buffer[..pos].chars().filter(|ch| *ch != '\r').collect();
                buffer.drain(..=pos);
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                    saw_event = true;
                    if let Some(error) = value.get("error").and_then(Value::as_str) {
                        return Err(format!("拉取镜像失败：{error}"));
                    }
                    if let Some(text) = format_docker_pull_progress(&value, &mut last_progress) {
                        reporter.info(text);
                    }
                } else {
                    reporter.info(trimmed.to_string());
                }
            }
        }
        let tail = buffer.trim();
        if !tail.is_empty() {
            if let Ok(value) = serde_json::from_str::<Value>(tail) {
                saw_event = true;
                if let Some(error) = value.get("error").and_then(Value::as_str) {
                    return Err(format!("拉取镜像失败：{error}"));
                }
                if let Some(text) = format_docker_pull_progress(&value, &mut last_progress) {
                    reporter.info(text);
                }
            } else {
                reporter.info(tail.to_string());
            }
        }
        if !saw_event {
            reporter.info("镜像仓库未返回逐层进度，拉取请求已完成");
        }
        reporter.success(format!("镜像拉取完成：{image}"));
        Ok(())
    }

    async fn inspect_image(&self, image: &str) -> Result<Value, String> {
        self.get_json(&format!("/images/{image}/json")).await
    }

    async fn ensure_image_id(
        &self,
        image: &str,
        reporter: &TaskReporter,
    ) -> Result<(String, bool), String> {
        if let Ok(info) = self.inspect_image(image).await
            && let Some(id) = info.get("Id").and_then(Value::as_str).filter(|v| !v.is_empty()) {
                reporter.info(format!(
                    "本地已存在镜像：{image}（{}），跳过拉取",
                    short_digest(id)
                ));
                return Ok((id.to_string(), false));
            }
        reporter.info(format!("本地未找到镜像：{image}，准备从镜像仓库拉取"));
        reporter.stage("pull", "拉取镜像", format!("正在拉取镜像：{image}"));
        self.pull_image(image, reporter).await?;
        let info = self.inspect_image(image).await?;
        let id = info
            .get("Id")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "镜像拉取成功但无法获取镜像 ID".to_string())?;
        reporter.info(format!("镜像就绪：{image}（{}）", short_digest(id)));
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

    async fn rename_container(&self, id: &str, name: &str) -> Result<(), String> {
        self.post_empty(
            &format!("/containers/{id}/rename?{}", qs(&[("name", name)])),
            30,
        )
        .await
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

    async fn inspect_network(&self, id: &str) -> Result<Value, String> {
        self.get_json(&format!("/networks/{id}")).await
    }

    async fn list_network_details(&self) -> Result<Vec<DockerNetworkDetail>, String> {
        let value = self.get_json("/networks").await?;
        let mut details = Vec::new();
        let Some(items) = value.as_array() else {
            return Ok(details);
        };
        for item in items {
            let Some(name) = item.get("Name").and_then(Value::as_str) else {
                continue;
            };
            if matches!(name, "host" | "none") {
                continue;
            }
            let driver = item
                .get("Driver")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut subnet = String::new();
            let mut gateway = String::new();
            if let Some(configs) = item.pointer("/IPAM/Config").and_then(Value::as_array) {
                for config in configs {
                    if let Some(value) = config.get("Subnet").and_then(Value::as_str) {
                        if value.contains(':') {
                            continue;
                        }
                        subnet = value.to_string();
                        gateway = config
                            .get("Gateway")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        break;
                    }
                }
            }
            // Docker 29+ omits Containers from GET /networks; inspect the network
            // detail so occupied container IPs are available for random/static IP checks.
            let containers = match item.get("Containers").and_then(Value::as_object) {
                Some(map) => Some(map.clone()),
                None => match item.get("Id").and_then(Value::as_str) {
                    Some(id) => self
                        .inspect_network(id)
                        .await
                        .ok()
                        .and_then(|detail| detail.get("Containers").and_then(Value::as_object).cloned()),
                    None => None,
                },
            };
            let mut used_ips = Vec::new();
            if let Some(containers) = containers {
                for container in containers.values() {
                    if let Some(address) = container.get("IPv4Address").and_then(Value::as_str) {
                        let ip = address.split('/').next().unwrap_or("").trim();
                        if !ip.is_empty() {
                            used_ips.push(ip.to_string());
                        }
                    }
                }
            }
            let supports_static_ip =
                driver == "bridge" && name != "bridge" && parse_ipv4_subnet(&subnet).is_some();
            details.push(DockerNetworkDetail {
                name: name.to_string(),
                driver,
                subnet,
                gateway,
                used_ips,
                supports_static_ip,
            });
        }
        Ok(details)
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
            && let Some(name) = networks
                .keys()
                .find(|name| name.as_str() != "host" && name.as_str() != "none")
            {
                return name.clone();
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
    timeout: Duration,
    reporter: &TaskReporter,
) -> Result<String, String> {
    if base_url.trim().is_empty() {
        return Err("无法确定实例健康检查地址".into());
    }
    let started = Instant::now();
    let mut last_error = String::new();
    let mut last_wait_log = Instant::now();
    reporter.info(format!(
        "等待实例健康检查：{}/version（超时 {} 秒）",
        base_url.trim_end_matches('/'),
        timeout.as_secs()
    ));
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
                let version = if trimmed.is_empty() {
                    "unknown".into()
                } else {
                    trimmed.chars().take(120).collect()
                };
                reporter.success(format!("健康检查通过：{version}"));
                return Ok(version);
            }
            Ok(response) => {
                last_error = format!("HTTP {}", response.status().as_u16());
            }
            Err(err) => {
                last_error = err.without_url().to_string();
            }
        }
        if last_wait_log.elapsed() >= Duration::from_secs(5) {
            reporter.info(format!(
                "仍在等待实例就绪（已等待 {} 秒）：{}",
                started.elapsed().as_secs(),
                last_error
            ));
            last_wait_log = Instant::now();
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    Err(format!(
        "健康检查超时（{}ms）：{}",
        timeout.as_millis(),
        last_error
    ))
}

async fn create_container(
    docker: &DockerClient,
    inst: &ConverterRecord,
    image_id: &str,
    network: &str,
) -> Result<(String, String, String), String> {
    let cfg = inst.docker_config();
    if !cfg.ip_address.is_empty() {
        let details = docker.list_network_details().await.unwrap_or_default();
        validate_static_ip(&details, network, &cfg.ip_address)?;
    }
    let container_name = inst.name.clone();
    let body = build_container_create_body(inst, image_id, &container_name, network);
    let created = docker
        .post_json(
            &format!("/containers/create?{}", qs(&[("name", &container_name)])),
            &body,
            30,
        )
        .await
        .map_err(|err| container_name_conflict(&container_name, err))?;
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

fn container_name_conflict(name: &str, err: String) -> String {
    if err.contains("Conflict") || err.contains("already in use") || err.contains("already exists") {
        format!("容器名称「{name}」已被占用，请更换实例名称或先移除同名容器")
    } else {
        err
    }
}

async fn release_container_name_for_recreate(
    docker: &DockerClient,
    old: &ConverterRecord,
    desired_name: &str,
    reporter: &TaskReporter,
) -> Result<Option<String>, String> {
    if old.container_id.is_empty() || desired_name.is_empty() {
        return Ok(None);
    }
    let actual_name = match docker.inspect_container(&old.container_id).await {
        Ok(info) => info
            .get("Name")
            .and_then(Value::as_str)
            .map(|value| value.trim_start_matches('/').to_string())
            .unwrap_or_default(),
        Err(_) => return Ok(None),
    };
    if actual_name.is_empty() || actual_name != desired_name {
        return Ok(None);
    }
    let temporary_name = format!("{desired_name}-previous-{}", unique_suffix());
    docker
        .rename_container(&old.container_id, &temporary_name)
        .await
        .map_err(|err| format!("释放容器名称「{desired_name}」失败：{err}"))?;
    reporter.info(format!(
        "旧容器已临时重命名为 {temporary_name}，准备使用名称 {desired_name} 创建新容器"
    ));
    Ok(Some(actual_name))
}

async fn restore_container_name(
    docker: &DockerClient,
    old_container_id: &str,
    original_name: Option<&str>,
) {
    if let Some(name) = original_name
        && !old_container_id.is_empty()
    {
        let _ = docker.rename_container(old_container_id, name).await;
    }
}

pub async fn migrate_managed_container_names(state: &AppState) {
    let Ok((docker, _)) = docker_deps(state).await else {
        return;
    };
    let Ok(instances) = state.db.list_converters() else {
        return;
    };
    let _guard = state.converters.ops.lock().await;
    for inst in instances {
        if inst.driver != "docker"
            || inst.container_id.is_empty()
            || inst.name.is_empty()
            || inst.container_name == inst.name
        {
            continue;
        }
        let Ok(info) = docker.inspect_container(&inst.container_id).await else {
            continue;
        };
        let actual_name = info
            .get("Name")
            .and_then(Value::as_str)
            .map(|value| value.trim_start_matches('/').to_string())
            .unwrap_or_default();
        if actual_name == inst.name {
            let mut updated = inst.clone();
            updated.container_name = inst.name;
            let _ = state.db.update_converter(&updated);
            continue;
        }
        if actual_name.is_empty() {
            continue;
        }
        if docker
            .rename_container(&inst.container_id, &inst.name)
            .await
            .is_ok()
        {
            let mut updated = inst.clone();
            updated.container_name = inst.name;
            let _ = state.db.update_converter(&updated);
        }
    }
}

async fn find_backend_by_url(state: &AppState, url: &str) -> Option<crate::models::BackendRecord> {
    state
        .db
        .list_backends()
        .ok()?
        .into_iter()
        .find(|record| record.url == url)
}

fn managed_backend_tags(existing: &str) -> String {
    let mut parts = vec!["managed".to_string(), "subconverter".to_string()];
    for raw in existing
        .split([',', '，'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let lower = raw.to_ascii_lowercase();
        if lower == "managed" || lower == "subconverter" || lower == "adapter" {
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
    let name = inst.name.clone();
    let tags = "managed,subconverter".to_string();
    if let Some(backend_id) = inst.backend_id
        && let Some(mut record) = state.db.get_backend(backend_id).map_err(|e| e.to_string())?
            && record.source == "managed"
        {
            record.name = name;
            record.url = url.to_string();
            record.token = inst.token.clone();
            record.tags = managed_backend_tags(&record.tags);
            record.enabled = enabled;
            record.drain = false;
            record.updated_at = now_ms();
            state.db.update_backend(&record).map_err(|e| e.to_string())?;
            crate::admin::reload_pool_from_db(state)?;
            return Ok(backend_id);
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
        record.tags = managed_backend_tags(&record.tags);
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
        .insert_backend(
            &name,
            url,
            &inst.token,
            100,
            enabled,
            false,
            None,
            &tags,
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

fn build_view(state: &AppState, inst: &ConverterRecord) -> Value {
    let backend_url = inst
        .backend_id
        .and_then(|id| state.pool.snapshot().items.into_iter().find(|item| item.id == id))
        .map(|item| item.url)
        .unwrap_or_default();
    let env_keys: Vec<String> = {
        let mut keys: Vec<String> = inst.env().into_keys().collect();
        keys.sort();
        keys
    };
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
        "envKeys": env_keys,
        "hasPreviousVersion": !inst.previous_image_id.is_empty(),
        "createdAt": inst.created_at,
        "updatedAt": inst.updated_at,
    })
}

async fn start_container_instance(
    state: &AppState,
    inst: &mut ConverterRecord,
    reporter: &TaskReporter,
) -> Result<String, String> {
    reporter.stage("network", "准备容器网络", "正在解析 Docker 网络与实例配置");
    let (docker, settings) = docker_deps(state).await?;
    let network = resolve_instance_network(&docker, inst, &settings).await;
    reporter.info(format!("使用 Docker 网络：{network}"));
    if !inst.container_id.is_empty()
        && let Ok(info) = docker.inspect_container(&inst.container_id).await
    {
        let actual_name = info
            .get("Name")
            .and_then(Value::as_str)
            .map(|value| value.trim_start_matches('/').to_string())
            .unwrap_or_default();
        if !inst.name.is_empty() && actual_name != inst.name {
            docker
                .rename_container(&inst.container_id, &inst.name)
                .await
                .map_err(|err| container_name_conflict(&inst.name, err))?;
            reporter.info(format!(
                "已将现有容器名称由 {} 调整为自定义名称 {}",
                if actual_name.is_empty() { "-" } else { &actual_name },
                inst.name
            ));
        }
        if !inst.name.is_empty() {
            inst.container_name = inst.name.clone();
        }
        reporter.stage("starting", "启动容器", "复用已有容器并启动");
        reporter.info(format!(
            "复用已有容器：{}（{}）",
            if inst.container_name.is_empty() { "-" } else { &inst.container_name },
            short_digest(&inst.container_id)
        ));
        docker.start_container(&inst.container_id).await?;
        let info2 = docker
            .inspect_container(&inst.container_id)
            .await
            .unwrap_or(info);
        let ip = container_ip(&info2, &network);
        if ip.is_empty() {
            return Err("无法获取容器 IP 地址".into());
        }
        reporter.info(format!("容器已启动，容器 IP：{ip}"));
        let url = container_url(&ip, inst.port);
        reporter.stage("health", "等待实例就绪", "容器已启动，等待健康检查通过");
        wait_instance_healthy(&direct_http(), &url, HEALTH_TIMEOUT, reporter).await?;
        reporter.stage("backend", "登记托管后端", "同步托管后端并启用流量");
        sync_managed_backend(state, inst, &url, true).await?;
        reporter.success("托管后端已登记并启用");
        inst.status = "running".into();
        inst.last_error = String::new();
        reporter.success("容器实例已启动");
        return Ok("容器实例已启动".into());
    }
    reporter.stage("image", "准备镜像", "检查本地镜像或从镜像仓库拉取");
    let (image_id, _) = docker.ensure_image_id(&inst.image, reporter).await?;
    reporter.stage("digest", "解析镜像摘要", "正在读取远端镜像摘要");
    let http = state.http.current();
    let digest = resolve_remote_digest(&docker, &http, &inst.image)
        .await
        .unwrap_or_else(|_| image_id.clone());
    reporter.info(format!("镜像摘要：{}", short_digest(&digest)));
    reporter.stage("create", "创建容器", "正在创建并启动 Docker 容器");
    let (container_id, container_name, ip) =
        match create_container(&docker, inst, &image_id, &network).await {
            Ok(value) => value,
            Err(err) => return Err(err),
        };
    reporter.info(format!(
        "容器已创建并启动：{}（{}），容器 IP：{ip}",
        container_name,
        short_digest(&container_id)
    ));
    let url = container_url(&ip, inst.port);
    reporter.stage("health", "等待实例就绪", "容器已启动，等待健康检查通过");
    if let Err(err) = wait_instance_healthy(&direct_http(), &url, HEALTH_TIMEOUT, reporter).await {
        reporter.warn("健康检查失败，正在清理临时容器");
        cleanup_container(&docker, &container_id).await;
        return Err(format!("容器启动后健康检查失败：{err}"));
    }
    inst.container_id = container_id;
    inst.container_name = container_name;
    inst.image_id = image_id;
    inst.current_digest = digest;
    reporter.stage("backend", "登记托管后端", "同步托管后端并启用流量");
    if let Err(err) = sync_managed_backend(state, inst, &url, true).await {
        reporter.warn("登记托管后端失败，正在清理临时容器");
        cleanup_container(&docker, &inst.container_id).await;
        return Err(err);
    }
    reporter.success("托管后端已登记并启用");
    inst.status = "running".into();
    inst.last_error = String::new();
    reporter.success("容器实例已创建并启动");
    Ok("容器实例已创建并启动".into())
}

fn ensure_docker_instance(inst: &ConverterRecord) -> Result<(), String> {
    if inst.driver == "docker" {
        Ok(())
    } else {
        Err(DOCKER_ONLY_ERROR.into())
    }
}

async fn start_instance_inner(
    state: &AppState,
    inst: &mut ConverterRecord,
    reporter: &TaskReporter,
) -> Result<String, String> {
    if let Err(err) = ensure_docker_instance(inst) {
        inst.status = "error".into();
        inst.last_error = err.clone();
        let _ = save_instance(state, inst).await;
        return Err(err);
    }
    let result = start_container_instance(state, inst, reporter).await;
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
    reporter: &TaskReporter,
) -> Result<String, String> {
    ensure_docker_instance(inst)?;
    reporter.stage("stopping", "停止容器", "正在停止 Docker 容器并停用托管后端");
    let (docker, _) = docker_deps(state).await?;
    if inst.container_id.is_empty() {
        reporter.info("实例未关联容器，直接更新实例状态");
    } else {
        reporter.info(format!(
            "停止容器：{}（{}）",
            if inst.container_name.is_empty() { "-" } else { &inst.container_name },
            short_digest(&inst.container_id)
        ));
        let _ = docker.stop_container(&inst.container_id).await;
        reporter.info("Docker 容器已停止");
    }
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
        reporter.info(format!("已停用托管后端：#{backend_id}"));
    }
    let _ = save_instance(state, inst).await;
    reporter.success("实例已停止");
    Ok("容器实例已停止".into())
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
    ensure_docker_instance(inst)?;
    let (docker, _) = docker_deps(state).await?;
    let http = state.http.current();
    let latest = resolve_remote_digest(&docker, &http, &inst.image).await?;
    let current = if !inst.current_digest.is_empty() {
        inst.current_digest.clone()
    } else {
        inst.image_id.clone()
    };
    let available = latest != current && latest != inst.image_id;
    Ok((available, current, latest))
}

async fn update_instance_inner(
    state: &AppState,
    mut inst: ConverterRecord,
    reporter: &TaskReporter,
) -> Result<UpdateOutcome, String> {
    ensure_docker_instance(&inst)?;
    inst.last_checked_at = Some(now_ms());
    reporter.stage("check", "检查远端镜像", format!("检查镜像更新：{}", inst.image));
    let (docker, settings) = docker_deps(state).await?;
    let network = resolve_instance_network(&docker, &inst, &settings).await;
    reporter.info(format!("当前容器网络：{network}"));
    let http = state.http.current();
    let remote_digest = resolve_remote_digest(&docker, &http, &inst.image).await?;
    let current = if inst.current_digest.is_empty() {
        inst.image_id.clone()
    } else {
        inst.current_digest.clone()
    };
    reporter.info(format!("当前摘要：{}", short_digest(&current)));
    reporter.info(format!("远端摘要：{}", short_digest(&remote_digest)));
    if !inst.current_digest.is_empty() && remote_digest == current && remote_digest != inst.image_id
    {
        inst.message = "已是最新版本".into();
        inst.last_error = String::new();
        save_instance(state, &mut inst).await?;
        reporter.success("远端镜像与当前版本一致，无需更新");
        return Ok(UpdateOutcome {
            updated: false,
            message: "已是最新版本".into(),
            from: current.clone(),
            to: current,
        });
    }
    reporter.stage("pull", "拉取镜像", "正在拉取最新镜像");
    docker.pull_image(&inst.image, reporter).await?;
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
        reporter.success("镜像内容未变化，已是最新版本");
        return Ok(UpdateOutcome {
            updated: false,
            message: "已是最新版本".into(),
            from: current.clone(),
            to: current,
        });
    }
    let old = inst.clone();
    let mut old_stopped = false;
    if needs_stop_before_recreate(&inst.docker_config()) && !old.container_id.is_empty()
        && let Ok(info) = docker.inspect_container(&old.container_id).await
            && info
                .pointer("/State/Running")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            reporter.info("当前配置需要先停止旧容器");
            if let Err(err) = docker.stop_container(&old.container_id).await {
                return Err(format!("更新失败（停止旧容器失败）：{err}"));
            }
            old_stopped = true;
        }
    let released_name = match release_container_name_for_recreate(&docker, &old, &inst.name, reporter).await {
        Ok(name) => name,
        Err(err) => {
            restore_stopped_old(&docker, &old, old_stopped).await;
            let mut failed = old.clone();
            failed.last_error = format!("更新失败：{err}");
            save_instance(state, &mut failed).await?;
            return Err(format!("更新失败：{err}"));
        }
    };
    reporter.stage("create", "创建新容器", "使用新镜像创建并启动容器");
    reporter.info(format!("创建新容器：网络 {network}"));
    let (new_container_id, new_container_name, ip) =
        match create_container(&docker, &inst, &new_image_id, &network).await {
            Ok(value) => value,
            Err(err) => {
                restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
                restore_stopped_old(&docker, &old, old_stopped).await;
                let mut failed = old.clone();
                failed.last_error = format!("更新失败：{err}");
                save_instance(state, &mut failed).await?;
                return Err(format!("更新失败：{err}"));
            }
        };
    reporter.info(format!(
        "新容器已创建并启动：{}（{}），容器 IP：{ip}",
        new_container_name,
        short_digest(&new_container_id)
    ));
    let new_url = container_url(&ip, inst.port);
    reporter.stage("health", "等待新容器就绪", "等待新容器健康检查通过");
    if let Err(err) = wait_instance_healthy(&direct_http(), &new_url, HEALTH_TIMEOUT, reporter).await {
        reporter.warn("新容器健康检查未通过，正在清理并恢复旧版本");
        cleanup_container(&docker, &new_container_id).await;
        restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("更新失败（新容器健康检查未通过）：{err}");
        save_instance(state, &mut failed).await?;
        return Err(format!("更新失败（新容器健康检查未通过）：{err}"));
    }
    inst.previous_image = old.image.clone();
    inst.previous_digest = old.current_digest.clone();
    inst.previous_image_id = old.image_id.clone();
    inst.container_id = new_container_id;
    inst.container_name = new_container_name;
    inst.image_id = new_image_id;
    inst.current_digest = remote_digest.clone();
    inst.status = "running".into();
    inst.last_update_at = Some(now_ms());
    inst.last_error = String::new();
    inst.message = format!("已更新到 {}", short_digest(&remote_digest));
    reporter.stage("backend", "切换托管后端", "正在将托管后端指向新容器");
    if let Err(err) = sync_managed_backend(state, &mut inst, &new_url, true).await {
        cleanup_container(&docker, &inst.container_id).await;
        restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("更新失败（切换后端失败）：{err}");
        save_instance(state, &mut failed).await?;
        return Err(err);
    }
    reporter.success("托管后端已切换到新容器");
    save_instance(state, &mut inst).await?;
    if !old.container_id.is_empty() {
        reporter.info("清理旧容器与临时资源");
        cleanup_container(&docker, &old.container_id).await;
    }
    reporter.success(format!(
        "更新完成：{} → {}",
        short_digest(&current),
        short_digest(&remote_digest)
    ));
    Ok(UpdateOutcome {
        updated: true,
        message: inst.message.clone(),
        from: current,
        to: remote_digest,
    })
}

fn short_digest(digest: &str) -> String {
    let cleaned = digest.trim_start_matches("sha256:");
    cleaned.chars().take(12).collect()
}

fn format_docker_pull_progress(
    value: &Value,
    last: &mut HashMap<String, (String, i64)>,
) -> Option<String> {
    let status = value.get("status").and_then(Value::as_str)?.trim();
    if status.is_empty() {
        return None;
    }
    let id = value.get("id").and_then(Value::as_str).unwrap_or("").trim();
    let progress = value.get("progress").and_then(Value::as_str).unwrap_or("").trim();
    let key = if id.is_empty() {
        "__global__".to_string()
    } else {
        id.to_string()
    };
    if id.is_empty() {
        if last
            .get(&key)
            .is_some_and(|(previous, _)| previous == status)
        {
            return None;
        }
        last.insert(key, (status.to_string(), -1));
        return Some(if progress.is_empty() {
            status.to_string()
        } else {
            format!("{status} {progress}")
        });
    }
    let current = value
        .pointer("/progressDetail/current")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total = value
        .pointer("/progressDetail/total")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let percent = if total > 0 {
        ((current.min(total) as u128 * 100) / total as u128) as i64
    } else {
        -1
    };
    let is_progress = matches!(status, "Downloading" | "Extracting" | "Waiting");
    if is_progress && percent >= 0 {
        let bucket = percent / 10;
        if last
            .get(&key)
            .is_some_and(|(previous, previous_bucket)| previous == status && *previous_bucket == bucket)
        {
            return None;
        }
        last.insert(key, (status.to_string(), bucket));
        let percent_text = format!("{percent}%");
        let progress_text = if progress.is_empty() || progress.starts_with(&percent_text) {
            if progress.is_empty() {
                percent_text
            } else {
                progress.to_string()
            }
        } else {
            format!("{percent_text} {progress}")
        };
        return Some(format!("{id}：{status} {progress_text}"));
    }
    if last
        .get(&key)
        .is_some_and(|(previous, _)| previous == status)
    {
        return None;
    }
    last.insert(key, (status.to_string(), -1));
    Some(if progress.is_empty() {
        format!("{id}：{status}")
    } else {
        format!("{id}：{status} {progress}")
    })
}

async fn rollback_instance_inner(
    state: &AppState,
    mut inst: ConverterRecord,
    reporter: &TaskReporter,
) -> Result<String, String> {
    ensure_docker_instance(&inst)?;
    reporter.stage("check", "检查回滚目标", "确认上一版本镜像是否可用");
    if inst.previous_image_id.is_empty() {
        return Err("没有可回滚的历史镜像版本".into());
    }
    let (docker, settings) = docker_deps(state).await?;
    let network = resolve_instance_network(&docker, &inst, &settings).await;
    let target_image_id = inst.previous_image_id.clone();
    reporter.info(format!("回滚目标镜像 ID：{}", short_digest(&target_image_id)));
    reporter.info(format!("目标摘要：{}", short_digest(&inst.previous_digest)));
    docker
        .inspect_image(&target_image_id)
        .await
        .map_err(|_| "历史镜像已不在本地，无法回滚，请先重新拉取对应镜像".to_string())?;
    reporter.info("本地镜像存在，准备重建容器");
    let old = inst.clone();
    let mut old_stopped = false;
    if needs_stop_before_recreate(&inst.docker_config()) && !old.container_id.is_empty()
        && let Ok(info) = docker.inspect_container(&old.container_id).await
            && info
                .pointer("/State/Running")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            reporter.info("当前配置需要先停止旧容器");
            if let Err(err) = docker.stop_container(&old.container_id).await {
                return Err(format!("回滚失败（停止旧容器失败）：{err}"));
            }
            old_stopped = true;
        }
    let released_name = match release_container_name_for_recreate(&docker, &old, &inst.name, reporter).await {
        Ok(name) => name,
        Err(err) => {
            restore_stopped_old(&docker, &old, old_stopped).await;
            return Err(format!("回滚失败：{err}"));
        }
    };
    reporter.stage("create", "创建回滚容器", "正在使用历史镜像创建容器");
    reporter.info(format!("创建回滚容器：网络 {network}"));
    let (new_container_id, new_container_name, ip) =
        match create_container(&docker, &inst, &target_image_id, &network).await {
            Ok(value) => value,
            Err(err) => {
                restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
                restore_stopped_old(&docker, &old, old_stopped).await;
                return Err(format!("回滚失败：{err}"));
            }
        };
    reporter.info(format!(
        "回滚容器已启动：{}（{}），容器 IP：{ip}",
        new_container_name,
        short_digest(&new_container_id)
    ));
    let new_url = container_url(&ip, inst.port);
    reporter.stage("health", "等待回滚容器就绪", "等待历史版本健康检查通过");
    if let Err(err) = wait_instance_healthy(&direct_http(), &new_url, HEALTH_TIMEOUT, reporter).await {
        reporter.warn("历史版本健康检查未通过，正在清理并恢复原容器");
        cleanup_container(&docker, &new_container_id).await;
        restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        return Err(format!("回滚失败（旧版本健康检查未通过）：{err}"));
    }
    inst.previous_image = old.image.clone();
    inst.previous_digest = old.current_digest.clone();
    inst.previous_image_id = old.image_id.clone();
    inst.container_id = new_container_id;
    inst.container_name = new_container_name;
    inst.image_id = target_image_id;
    inst.current_digest = old.previous_digest.clone();
    inst.status = "running".into();
    inst.last_error = String::new();
    inst.last_update_at = Some(now_ms());
    inst.message = format!("已回滚到 {}", short_digest(&inst.current_digest));
    reporter.stage("backend", "切换托管后端", "正在将托管后端指向回滚容器");
    if let Err(err) = sync_managed_backend(state, &mut inst, &new_url, true).await {
        cleanup_container(&docker, &inst.container_id).await;
        restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("回滚失败（切换后端失败）：{err}");
        save_instance(state, &mut failed).await?;
        return Err(err);
    }
    reporter.success("托管后端已切换到回滚容器");
    save_instance(state, &mut inst).await?;
    if !old.container_id.is_empty() {
        reporter.info("清理原容器");
        cleanup_container(&docker, &old.container_id).await;
    }
    reporter.success(inst.message.clone());
    Ok(inst.message.clone())
}

async fn uninstall_instance_inner(
    state: &AppState,
    inst: &ConverterRecord,
    reporter: &TaskReporter,
) -> Result<(), String> {
    reporter.stage("cleanup", "清理容器", "正在停止并移除转换器容器");
    if inst.driver == "docker" {
        if let Ok((docker, _)) = docker_deps(state).await && !inst.container_id.is_empty() {
            reporter.info(format!(
                "停止并移除容器：{}（{}）",
                if inst.container_name.is_empty() { "-" } else { &inst.container_name },
                short_digest(&inst.container_id)
            ));
            cleanup_container(&docker, &inst.container_id).await;
            reporter.info("容器清理请求已完成");
        } else {
            reporter.info("实例没有关联的 Docker 容器，跳过容器清理");
        }
    } else {
        reporter.info("受管进程模式已移除，仅清理记录");
    }
    reporter.stage("backend", "移除托管后端", "正在移除实例关联的托管后端");
    if let Some(backend_id) = inst.backend_id {
        reporter.info(format!("移除托管后端：#{backend_id}"));
    }
    remove_managed_backend(state, inst.backend_id);
    reporter.stage("delete", "删除实例记录", "正在删除转换器实例记录");
    state
        .db
        .delete_converter(inst.id)
        .map_err(|err| format!("删除转换器实例失败：{err}"))?;
    reporter.info(format!("实例记录已删除：#{}", inst.id));
    reporter.success(format!("实例「{}」已卸载", inst.name));
    Ok(())
}

/// Retire legacy process-driver instances: stop any local process recorded in
/// CONVERTERS_DIR, disable their managed backend, and mark them unsupported so
/// they can be uninstalled from the console. Docker containers are untouched.
pub(crate) fn retire_legacy_process_instances(
    config: &crate::config::ServerConfig,
    db: &crate::db::GuardDatabase,
) {
    let Ok(instances) = db.list_converters() else {
        return;
    };
    for mut inst in instances {
        if inst.driver == "docker" {
            continue;
        }
        if inst.status == "running" {
            let pid_path = PathBuf::from(&config.converters_dir)
                .join(&inst.name)
                .join("process.pid");
            if let Ok(raw) = std::fs::read_to_string(&pid_path) {
                if let Ok(pid) = raw.trim().parse::<u32>() {
                    kill_pid(pid);
                }
                let _ = std::fs::remove_file(&pid_path);
            }
        }
        inst.status = "error".into();
        inst.message = String::new();
        inst.last_error = "受管进程模式已移除，请卸载该实例并改用 Docker 重新安装".into();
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

fn kill_pid(pid: u32) {
    if cfg!(target_os = "windows") {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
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

async fn start_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<String, String> {
    let mut inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    if inst.status == "running" {
        reporter.info("实例已处于运行状态，无需启动");
        return Ok("实例已在运行".into());
    }
    reporter.info(format!(
        "加载实例配置：{} | 镜像：{} | 端口：{}",
        inst.name, inst.image, inst.port
    ));
    reporter.stage("image", "准备镜像", "检查本地镜像或从镜像仓库拉取");
    start_instance_inner(state, &mut inst, reporter).await
}

pub async fn start_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    start_instance_locked(state, id, &TaskReporter::noop()).await
}

async fn stop_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<String, String> {
    let mut inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    if inst.status == "stopped" {
        reporter.info("实例已处于停止状态");
        return Ok("实例已停止".into());
    }
    stop_instance_inner(state, &mut inst, reporter).await
}

pub async fn stop_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    stop_instance_locked(state, id, &TaskReporter::noop()).await
}

async fn restart_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<String, String> {
    let mut inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    reporter.stage("restart", "重启实例", "正在重启容器实例");
    if inst.status == "running" {
        reporter.info("先停止当前运行中的容器");
        if let Err(err) = stop_instance_inner(state, &mut inst, reporter).await {
            reporter.warn(format!("停止旧容器时出现警告：{err}"));
        }
    }
    inst = load_instance(state, id).await?;
    reporter.stage("start", "启动容器", "正在重新启动容器");
    start_instance_inner(state, &mut inst, reporter).await
}

pub async fn restart_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    restart_instance_locked(state, id, &TaskReporter::noop()).await
}

async fn check_update_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<(bool, String, String), String> {
    let mut inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    reporter.stage("check", "检查远端更新", format!("检查镜像更新：{}", inst.image));
    let (available, current, latest) = check_update_inner(state, &inst).await?;
    reporter.info(format!("当前摘要：{}", short_digest(&current)));
    reporter.info(format!("远端摘要：{}", short_digest(&latest)));
    if available {
        reporter.success(format!(
            "发现新版本：{} → {}",
            short_digest(&current),
            short_digest(&latest)
        ));
    } else {
        reporter.success("当前已是最新版本");
    }
    inst.last_checked_at = Some(now_ms());
    inst.last_error = String::new();
    save_instance(state, &mut inst).await?;
    Ok((available, current, latest))
}

pub async fn check_update_instance(state: &AppState, id: i64) -> Result<Value, String> {
    let _guard = state.converters.ops.lock().await;
    let (available, current, latest) =
        check_update_instance_locked(state, id, &TaskReporter::noop()).await?;
    let inst = load_instance(state, id).await?;
    Ok(json!({
        "updateAvailable": available,
        "current": current,
        "latest": latest,
        "instance": build_view(state, &inst),
    }))
}

async fn update_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<UpdateOutcome, String> {
    let inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    update_instance_inner(state, inst, reporter).await
}

pub async fn update_instance(state: &AppState, id: i64) -> Result<Value, String> {
    let _guard = state.converters.ops.lock().await;
    let outcome = update_instance_locked(state, id, &TaskReporter::noop()).await?;
    let fresh = load_instance(state, id).await?;
    Ok(json!({
        "updated": outcome.updated,
        "message": outcome.message,
        "from": outcome.from,
        "to": outcome.to,
        "instance": build_view(state, &fresh),
    }))
}

async fn rollback_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<String, String> {
    let inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    rollback_instance_inner(state, inst, reporter).await
}

pub async fn rollback_instance_api(state: &AppState, id: i64) -> Result<Value, String> {
    let _guard = state.converters.ops.lock().await;
    let message = rollback_instance_locked(state, id, &TaskReporter::noop()).await?;
    let fresh = load_instance(state, id).await?;
    Ok(json!({ "ok": true, "message": message, "instance": build_view(state, &fresh) }))
}

async fn uninstall_instance_locked(
    state: &AppState,
    id: i64,
    reporter: &TaskReporter,
) -> Result<String, String> {
    let inst = load_instance(state, id).await?;
    uninstall_instance_inner(state, &inst, reporter).await?;
    Ok(format!("已卸载转换器实例：{}", inst.name))
}

pub async fn uninstall_instance(state: &AppState, id: i64) -> Result<String, String> {
    let _guard = state.converters.ops.lock().await;
    let inst = load_instance(state, id).await?;
    uninstall_instance_inner(state, &inst, &TaskReporter::noop()).await?;
    Ok("实例已卸载".into())
}

pub async fn logs_instance(state: &AppState, id: i64, tail: u32) -> Result<String, String> {
    let inst = load_instance(state, id).await?;
    ensure_docker_instance(&inst)?;
    let tail = tail.clamp(1, 1000);
    let (docker, _) = docker_deps(state).await?;
    if inst.container_id.is_empty() {
        return Ok(String::new());
    }
    let text = docker.container_logs(&inst.container_id, tail).await?;
    Ok(tail_text(&text, tail as usize))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateResult {
    pub instance_id: i64,
    pub name: String,
    pub updated: bool,
    pub message: String,
}

async fn auto_update_sweep_locked(state: &AppState, reporter: &TaskReporter) -> Vec<AutoUpdateResult> {
    let instances = state.db.list_converters().unwrap_or_default();
    let now = now_ms();
    let mut results = Vec::new();
    for mut inst in instances {
        if inst.driver != "docker" || !inst.auto_update || inst.status != "running" {
            continue;
        }
        let interval_ms = inst.update_interval_sec.max(60) as i64 * 1000;
        if let Some(last) = inst.last_checked_at
            && now - last < interval_ms
        {
            reporter.info(format!("跳过实例「{}」：尚未到检查间隔", inst.name));
            continue;
        }
        reporter.stage("update", "自动更新检查", format!("检查实例「{}」", inst.name));
        reporter.info(format!("开始自动更新检查：{}", inst.name));
        inst.last_checked_at = Some(now);
        let _ = state.db.update_converter(&inst);
        match update_instance_inner(state, inst.clone(), reporter).await {
            Ok(outcome) => {
                reporter.info(format!("实例「{}」：{}", inst.name, outcome.message));
                results.push(AutoUpdateResult {
                    instance_id: inst.id,
                    name: inst.name.clone(),
                    updated: outcome.updated,
                    message: outcome.message,
                });
            }
            Err(err) => {
                reporter.error(format!("实例「{}」自动更新失败：{err}", inst.name));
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

pub async fn auto_update_sweep(state: &AppState) -> Vec<AutoUpdateResult> {
    let _guard = state.converters.ops.lock().await;
    auto_update_sweep_locked(state, &TaskReporter::noop()).await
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
    reporter: &TaskReporter,
) -> Result<String, String> {
    if inst.driver != "docker" {
        return Err("仅 Docker 驱动实例支持容器配置".into());
    }
    reporter.stage("prepare", "检查容器配置", "对比新旧容器配置");
    if inst.docker_config() == new_cfg {
        inst.message = "容器配置未变化".into();
        save_instance(state, &mut inst).await?;
        reporter.info("容器配置没有变化");
        return Ok(inst.message);
    }
    let old = inst.clone();
    let (docker, settings) = docker_deps(state).await?;
    let configured_network = if new_cfg.network.is_empty() {
        settings.docker_network.as_str()
    } else {
        new_cfg.network.as_str()
    };
    reporter.info("读取 Docker 网络配置");
    let network = resolve_network(&docker, configured_network).await;
    reporter.info(format!("应用容器网络：{network}"));
    if inst.container_id.is_empty() {
        inst.set_docker_config(&new_cfg);
        inst.message = "容器配置已保存，将在启动时生效".into();
        inst.last_error = String::new();
        save_instance(state, &mut inst).await?;
        reporter.info("实例尚未创建容器，配置已保存，将在启动时生效");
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
            reporter.warn("原容器不存在，配置已保存，将在启动时生效");
            return Ok(inst.message);
        }
    };
    let was_running = info
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !was_running {
        reporter.info("容器未运行，清理旧容器并保存配置");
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
    reporter.stage("image", "准备镜像", "检查重建容器所需镜像");
    let image_id = if !inst.image_id.is_empty() {
        reporter.info(format!("复用当前镜像 ID：{}", short_digest(&inst.image_id)));
        inst.image_id.clone()
    } else {
        let (id, _) = docker.ensure_image_id(&inst.image, reporter).await?;
        id
    };
    let mut candidate = inst.clone();
    candidate.set_docker_config(&new_cfg);
    candidate.image_id = image_id.clone();
    let mut old_stopped = false;
    if needs_stop_before_recreate(&new_cfg) {
        reporter.info("当前端口映射需要先停止旧容器");
        if let Err(err) = docker.stop_container(&old.container_id).await {
            return Err(format!("停止旧容器失败，无法重建：{err}"));
        }
        old_stopped = true;
    }
    let released_name = match release_container_name_for_recreate(&docker, &old, &candidate.name, reporter).await {
        Ok(name) => name,
        Err(err) => {
            restore_stopped_old(&docker, &old, old_stopped).await;
            let mut failed = old.clone();
            failed.last_error = format!("应用容器配置失败：{err}");
            let _ = save_instance(state, &mut failed).await;
            return Err(failed.last_error);
        }
    };
    reporter.stage("create", "重建容器", "正在使用新配置创建并启动容器");
    reporter.info(format!("创建新容器：网络 {network}"));
    let (new_container_id, new_container_name, ip) =
        match create_container(&docker, &candidate, &image_id, &network).await {
            Ok(value) => value,
            Err(err) => {
                restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
                restore_stopped_old(&docker, &old, old_stopped).await;
                let mut failed = old.clone();
                failed.last_error = format!("应用容器配置失败：{err}");
                let _ = save_instance(state, &mut failed).await;
                return Err(failed.last_error);
            }
        };
    reporter.info(format!(
        "新容器已创建并启动：{}（{}），容器 IP：{ip}",
        new_container_name,
        short_digest(&new_container_id)
    ));
    let new_url = container_url(&ip, candidate.port);
    reporter.stage("health", "等待新容器就绪", "等待重建后的容器健康检查通过");
    if let Err(err) = wait_instance_healthy(&direct_http(), &new_url, HEALTH_TIMEOUT, reporter).await {
        reporter.warn("新容器健康检查未通过，正在清理并恢复旧容器");
        cleanup_container(&docker, &new_container_id).await;
        restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("应用容器配置失败（新容器健康检查未通过）：{err}");
        let _ = save_instance(state, &mut failed).await;
        return Err(failed.last_error);
    }
    candidate.container_id = new_container_id.clone();
    candidate.container_name = new_container_name;
    candidate.image_id = image_id;
    candidate.status = "running".into();
    candidate.last_error = String::new();
    candidate.message = "容器配置已更新并重建容器".into();
    reporter.stage("backend", "切换托管后端", "正在将托管后端指向新容器");
    if let Err(err) = sync_managed_backend(state, &mut candidate, &new_url, true).await {
        cleanup_container(&docker, &new_container_id).await;
        restore_container_name(&docker, &old.container_id, released_name.as_deref()).await;
        restore_stopped_old(&docker, &old, old_stopped).await;
        let mut failed = old.clone();
        failed.last_error = format!("应用容器配置失败（切换后端失败）：{err}");
        let _ = save_instance(state, &mut failed).await;
        return Err(failed.last_error);
    }
    reporter.success("托管后端已切换到新容器");
    save_instance(state, &mut candidate).await?;
    if !old.container_id.is_empty() {
        reporter.info("清理旧容器");
        cleanup_container(&docker, &old.container_id).await;
    }
    reporter.success(candidate.message.clone());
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
    ensure_docker_instance(inst)?;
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
}

async fn apply_bind_backend_overrides(
    state: &AppState,
    backend_id: i64,
    body: &BindBackendBody,
) -> Result<(), String> {
    let Some(mut record) = state
        .db
        .get_backend(backend_id)
        .map_err(|err| format!("读取托管后端失败：{err}"))?
    else {
        return Err("关联的后端不存在".into());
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
        record.tags = managed_backend_tags(&cleaned);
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
            if let Err(err) = apply_bind_backend_overrides(&state, backend_id, &body).await {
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
            "该转换器当前地址已存在手动添加的后端，请先移除或调整该后端",
        );
    }
    let enabled = body.enabled.unwrap_or(true);
    let backend_id = match sync_managed_backend(&state, &mut inst, &url, enabled).await {
        Ok(id) => id,
        Err(err) => return api_error(StatusCode::BAD_GATEWAY, &err),
    };
    if let Err(err) = apply_bind_backend_overrides(&state, backend_id, &body).await {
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
        "drivers": ["docker"],
        "defaults": {
            "dockerApiUrl": settings.docker_api_url,
            "dockerNetwork": settings.docker_network,
        },
        "warnings": [
            "Docker 连接拥有宿主机容器管理权限（挂载本机 docker.sock 等同于宿主机 root 权限）：请仅在可信环境使用，切勿将 Docker API 暴露到公网；如需降低权限可改用受限 docker-socket-proxy（docker-compose.managed.yml）。",
            "自动更新会替换运行中的转换器容器；如上游镜像出现不兼容变更，可使用回滚功能恢复上一版本。"
        ],
    }))
    .into_response()
}

pub async fn get_settings_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let (settings, source, detected) = effective_settings_with_meta(&state);
    Json(json!({
        "dockerApiUrl": settings.docker_api_url,
        "dockerNetwork": settings.docker_network,
        "dockerConfigured": !settings.docker_api_url.is_empty(),
        "dockerApiUrlSource": source,
        "detectedDockerApiUrl": detected,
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
            let value = if trimmed.is_empty() {
                String::new()
            } else {
                match normalize_docker_endpoint(&trimmed) {
                    Ok(value) => value,
                    Err(err) => return api_error(StatusCode::BAD_REQUEST, &err),
                }
            };
            // Saving is allowed without connectivity; only the endpoint format is validated here.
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
    let (effective, source, detected) = effective_settings_with_meta(&state);
    let mut payload = settings_payload(&effective, source, &detected);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("ok".into(), json!(true));
    }
    Json(payload).into_response()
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
    let raw_url = body.docker_api_url.unwrap_or(current.docker_api_url);
    let url = if raw_url.trim().is_empty() {
        resolve_docker_settings(None, &state.config.docker_api_url, detected_local_docker_endpoint()).0
    } else {
        raw_url.trim().to_string()
    };
    let network_override = body.docker_network.unwrap_or(current.docker_network);
    let docker = match DockerClient::connect(&url, &direct_http()).await {
        Ok(docker) => docker,
        Err(err) => {
            return Json(json!({ "ok": false, "error": err })).into_response();
        }
    };
    let details = docker.list_network_details().await.unwrap_or_default();
    let networks: Vec<String> = details.iter().map(|item| item.name.clone()).collect();
    let detected = resolve_network(&docker, &network_override).await;
    Json(json!({
        "ok": true,
        "apiVersion": docker.prefix.trim_start_matches("/v"),
        "networks": networks,
        "details": details,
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
            return Json(json!({ "ok": false, "error": err, "networks": [], "details": [] }))
                .into_response();
        }
    };
    match docker.list_network_details().await {
        Ok(details) => {
            let networks: Vec<String> = details.iter().map(|item| item.name.clone()).collect();
            let resolved = resolve_network(&docker, &settings.docker_network).await;
            Json(json!({
                "ok": true,
                "networks": networks,
                "details": details,
                "resolvedNetwork": resolved,
            }))
            .into_response()
        }
        Err(err) => {
            Json(json!({ "ok": false, "error": err, "networks": [], "details": [] })).into_response()
        }
    }
}

pub async fn list_instances_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let instances = state.db.list_converters().unwrap_or_default();
    let items: Vec<Value> = instances.iter().map(|inst| build_view(&state, inst)).collect();
    let (settings, source, detected) = effective_settings_with_meta(&state);
    Json(json!({
        "items": items,
        "settings": settings_payload(&settings, source, &detected),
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
    pub env: Option<HashMap<String, String>>,
    pub auto_update: Option<bool>,
    pub update_interval_sec: Option<u64>,
    pub docker_config: Option<DockerConfig>,
}

fn resolve_install_port(port: Option<u16>) -> Result<u16, &'static str> {
    match port.unwrap_or(25500) {
        0 => Err("端口无效"),
        value => Ok(value),
    }
}

async fn prepare_install_record(
    state: &AppState,
    body: &InstallConverterBody,
) -> Result<ConverterRecord, (StatusCode, String)> {
    let name = sanitize_converter_name(&body.name).map_err(|err| (StatusCode::BAD_REQUEST, err))?;
    if state.db.get_converter_by_name(&name).ok().flatten().is_some() {
        return Err((StatusCode::CONFLICT, "同名转换器实例已存在".into()));
    }
    let requested_engine = body.engine.trim().to_ascii_lowercase();
    if !requested_engine.is_empty() && requested_engine != "subconverter" {
        return Err((StatusCode::BAD_REQUEST, "当前仅支持 subconverter 转换器引擎".into()));
    }
    let engine = "subconverter".to_string();
    let catalog_item = catalog_entry(&engine).unwrap_or(Value::Null);
    let driver = body
        .driver
        .clone()
        .unwrap_or_else(|| "docker".into())
        .trim()
        .to_ascii_lowercase();
    if driver != "docker" {
        return Err((
            StatusCode::BAD_REQUEST,
            "仅支持 Docker 安装方式；受管进程模式已移除".into(),
        ));
    }
    let port = resolve_install_port(body.port)
        .map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()))?;
    let auto_update = body.auto_update.unwrap_or(false);
    let update_interval_sec = body
        .update_interval_sec
        .unwrap_or(DEFAULT_UPDATE_INTERVAL_SEC)
        .clamp(60, 86_400);
    let env_map = body.env.clone().unwrap_or_default();
    validate_env_map(&env_map).map_err(|err| (StatusCode::BAD_REQUEST, err))?;
    let mut record = ConverterRecord::new(&name, &engine, &driver);
    record.port = port;
    record.auto_update = auto_update;
    record.update_interval_sec = update_interval_sec;
    record.env_json = serde_json::to_string(&env_map).unwrap_or_else(|_| "{}".into());
    record.token = encrypt_token(
        &format!("conv-{}", hex::encode(rand::random::<[u8; 16]>())),
        state.config.secret_key.as_deref(),
    );
    let default_image = catalog_item
        .get("image")
        .and_then(Value::as_str)
        .unwrap_or("asdlokj1qpi23/subconverter:latest");
    let raw_image = body
        .image
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_image);
    let image = normalize_converter_image(&engine, raw_image)
        .map_err(|err| (StatusCode::BAD_REQUEST, err))?;
    record.image = image;
    let docker_config = normalize_docker_config(body.docker_config.clone().unwrap_or_default())
        .map_err(|err| (StatusCode::BAD_REQUEST, err))?;
    if !docker_config.ip_address.is_empty()
        && let Ok((docker, settings)) = docker_deps(state).await
    {
        let configured_network = if docker_config.network.is_empty() {
            settings.docker_network.as_str()
        } else {
            docker_config.network.as_str()
        };
        let resolved_network = resolve_network(&docker, configured_network).await;
        let details = docker.list_network_details().await.unwrap_or_default();
        if let Err(err) = validate_static_ip(&details, &resolved_network, &docker_config.ip_address)
        {
            return Err((StatusCode::BAD_REQUEST, err));
        }
    }
    record.set_docker_config(&docker_config);
    Ok(record)
}

pub async fn install_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<InstallConverterBody>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let record = match prepare_install_record(&state, &body).await {
        Ok(record) => record,
        Err((status, err)) => return api_error(status, &err),
    };
    if query_wants_async(&query) {
        let headers_clone = headers.clone();
        let instance_name = record.name.clone();
        let task = spawn_converter_task(
            &state,
            "install",
            None,
            &instance_name,
            "prepare",
            "准备安装",
            move |st, reporter| async move {
                reporter.stage("prepare", "准备安装", "正在校验配置并写入实例记录");
                reporter.info(format!(
                    "实例名称：{} | 引擎：{} | 镜像：{} | 端口：{}",
                    record.name, record.engine, record.image, record.port
                ));
                let cfg = record.docker_config();
                if !cfg.network.is_empty() {
                    reporter.info(format!("已指定 Docker 网络：{}", cfg.network));
                }
                let mut record = st
                    .db
                    .insert_converter(&record)
                    .map_err(|err| format!("创建转换器实例失败：{err}"))?;
                reporter.set_instance_id(record.id);
                reporter.info(format!("已创建实例记录：#{}", record.id));
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.install",
                    &format!("#{} {}", record.id, record.name),
                    &format!(
                        "engine={} driver={} image={}",
                        record.engine, record.driver, record.image
                    ),
                );
                reporter.stage("start", "创建并启动容器", "开始拉取镜像并启动容器");
                start_instance_inner(&st, &mut record, &reporter).await?;
                Ok(format!("已安装并启动转换器：{}", record.name))
            },
        );
        return accepted_task(task);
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
    match start_instance_inner(&state, &mut record, &TaskReporter::noop()).await {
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
    Query(query): Query<HashMap<String, String>>,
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
    if query_wants_async(&query)
        && let Some(cfg) = docker_config.clone()
    {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let auto_update = body.auto_update;
        let interval = body.update_interval_sec;
        let task = spawn_converter_task(
            &state,
            "configure",
            Some(id),
            &name,
            "prepare",
            "应用容器配置",
            move |st, reporter| async move {
                let mut inst = load_instance(&st, id).await?;
                ensure_docker_instance(&inst)?;
                if let Some(value) = auto_update {
                    inst.auto_update = value;
                }
                if let Some(value) = interval {
                    inst.update_interval_sec = value.clamp(60, 86_400);
                }
                reporter.info(format!("开始应用实例「{}」的新容器配置", inst.name));
                reconfigure_docker_instance_locked(&st, inst, cfg, &reporter).await
            },
        );
        return accepted_task(task);
    }
    let _guard = state.converters.ops.lock().await;
    let mut inst = match load_instance(&state, id).await {
        Ok(inst) => inst,
        Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
    };
    if let Err(err) = ensure_docker_instance(&inst) {
        return api_error(StatusCode::BAD_REQUEST, &err);
    }
    if let Some(auto_update) = body.auto_update {
        inst.auto_update = auto_update;
    }
    if let Some(interval) = body.update_interval_sec {
        inst.update_interval_sec = interval.clamp(60, 86_400);
    }
    if let Some(cfg) = docker_config {
        let message = match reconfigure_docker_instance_locked(&state, inst, cfg, &TaskReporter::noop()).await {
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

pub async fn list_tasks_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let (tasks, active_count) = state.converters.tasks_snapshot();
    Json(json!({ "tasks": tasks, "activeCount": active_count })).into_response()
}

pub async fn get_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<u64>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    match state.converters.task_detail(task_id) {
        Some(task) => Json(json!({ "task": task })).into_response(),
        None => api_error(StatusCode::NOT_FOUND, "操作记录不存在或已过期"),
    }
}

pub async fn delete_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        let name = inst.name.clone();
        let headers_clone = headers.clone();
        let task = spawn_converter_task(
            &state,
            "uninstall",
            Some(id),
            &name,
            "cleanup",
            "卸载实例",
            move |st, reporter| async move {
                let message = uninstall_instance_locked(&st, id, &reporter).await?;
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.uninstall",
                    &format!("#{id}"),
                    &message,
                );
                Ok(message)
            },
        );
        return accepted_task(task);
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
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let headers_clone = headers.clone();
        let task = spawn_converter_task(
            &state,
            "start",
            Some(id),
            &name,
            "start",
            "启动实例",
            move |st, reporter| async move {
                let message = start_instance_locked(&st, id, &reporter).await?;
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.start",
                    &format!("#{id}"),
                    &message,
                );
                Ok(message)
            },
        );
        return accepted_task(task);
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
    if inst.as_ref().is_some_and(|item| item.driver != "docker") {
        return api_error(StatusCode::BAD_REQUEST, &err);
    }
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
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let headers_clone = headers.clone();
        let task = spawn_converter_task(
            &state,
            "stop",
            Some(id),
            &name,
            "stop",
            "停止实例",
            move |st, reporter| async move {
                let message = stop_instance_locked(&st, id, &reporter).await?;
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.stop",
                    &format!("#{id}"),
                    &message,
                );
                Ok(message)
            },
        );
        return accepted_task(task);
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
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let headers_clone = headers.clone();
        let task = spawn_converter_task(
            &state,
            "restart",
            Some(id),
            &name,
            "restart",
            "重启实例",
            move |st, reporter| async move {
                let message = restart_instance_locked(&st, id, &reporter).await?;
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.restart",
                    &format!("#{id}"),
                    &message,
                );
                Ok(message)
            },
        );
        return accepted_task(task);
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
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let task_name = name.clone();
        let task = spawn_converter_task(
            &state,
            "check-update",
            Some(id),
            &task_name,
            "check",
            "检查更新",
            move |st, reporter| async move {
                let (available, _current, latest) =
                    check_update_instance_locked(&st, id, &reporter).await?;
                if available {
                    Ok(format!(
                        "实例「{name}」发现新版本：{}",
                        short_digest(&latest)
                    ))
                } else {
                    Ok(format!("实例「{name}」已是最新版本"))
                }
            },
        );
        return accepted_task(task);
    }
    match check_update_instance(&state, id).await {
        Ok(value) => Json(value).into_response(),
        Err(err) => instance_action_error(&state, id, err),
    }
}

pub async fn update_instance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let headers_clone = headers.clone();
        let task = spawn_converter_task(
            &state,
            "update",
            Some(id),
            &name,
            "check",
            "更新实例",
            move |st, reporter| async move {
                let outcome = update_instance_locked(&st, id, &reporter).await?;
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.update",
                    &format!("#{id}"),
                    &outcome.message,
                );
                Ok(outcome.message)
            },
        );
        return accepted_task(task);
    }
    match update_instance(&state, id).await {
        Ok(value) => {
            crate::admin::audit(
                &state,
                Some(&headers),
                "",
                "converters.update",
                &format!("#{id}"),
                value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("updated"),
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
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let inst = match load_instance(&state, id).await {
            Ok(inst) => inst,
            Err(err) => return api_error(StatusCode::NOT_FOUND, &err),
        };
        if let Err(err) = ensure_docker_instance(&inst) {
            return api_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = inst.name.clone();
        let headers_clone = headers.clone();
        let task = spawn_converter_task(
            &state,
            "rollback",
            Some(id),
            &name,
            "check",
            "回滚实例",
            move |st, reporter| async move {
                let message = rollback_instance_locked(&st, id, &reporter).await?;
                crate::admin::audit(
                    &st,
                    Some(&headers_clone),
                    "",
                    "converters.rollback",
                    &format!("#{id}"),
                    &message,
                );
                Ok(message)
            },
        );
        return accepted_task(task);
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
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    if query_wants_async(&query) {
        let task = spawn_converter_task(
            &state,
            "auto-update",
            None,
            "全部实例",
            "update",
            "自动更新扫描",
            move |st, reporter| async move {
                let results = auto_update_sweep_locked(&st, &reporter).await;
                let updated = results.iter().filter(|item| item.updated).count();
                Ok(format!(
                    "自动更新检查完成：处理 {} 个实例，{} 个已更新",
                    results.len(),
                    updated
                ))
            },
        );
        return accepted_task(task);
    }
    let results = auto_update_sweep(&state).await;
    Json(json!({ "ok": true, "results": results })).into_response()
}

// ---------------------------------------------------------------------------
// Metrics-driven weight suggestions (advisory only; never auto-applied)
// ---------------------------------------------------------------------------

type WeightSuggestionScore = (i64, f64, f64, u64, u64, u64, Option<u64>);

pub fn weight_suggestions(state: &AppState) -> Value {
    let snapshot = state.pool.snapshot();
    let items = snapshot.items;
    let mut scored: Vec<WeightSuggestionScore> = Vec::new();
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
                "rationale": if !item.enabled { "后端已停用，不参与权重建议" } else { "后端已暂停接新请求，不参与权重建议" },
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
                "rationale": "请求不足 5 次，保持当前权重",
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
            "基于成功率、EWMA 延迟与熔断状态计算，不会自动修改后端权重。"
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

    #[test]
    fn install_port_zero_is_rejected() {
        assert_eq!(resolve_install_port(None), Ok(25500));
        assert_eq!(resolve_install_port(Some(25501)), Ok(25501));
        assert_eq!(resolve_install_port(Some(0)), Err("端口无效"));
    }

    fn sample_config() -> DockerConfig {
        DockerConfig {
            network: " app-net ".into(),
            ip_address: " 172.20.0.8 ".into(),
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
        assert!(empty.restart_policy.is_empty());
        assert!(empty.network.is_empty());
        let cfg = normalize_docker_config(sample_config()).unwrap();
        assert_eq!(cfg.network, "app-net");
        assert_eq!(cfg.ip_address, "172.20.0.8");
        assert_eq!(cfg.restart_policy, "on-failure");
        assert_eq!(cfg.ports[0].protocol, "tcp");
        assert_eq!(cfg.mounts[0].source, "/srv/conf");
        assert_eq!(cfg.mounts[0].target, "/etc/subconverter");
    }

    #[test]
    fn docker_config_preserves_unspecified_values_and_accepts_ipv6_host_ip() {
        let normalized_empty = normalize_docker_config(DockerConfig::default()).unwrap();
        assert!(normalized_empty.restart_policy.is_empty());
        assert!(normalized_empty.mounts.is_empty());
        assert!(normalized_empty.ports.is_empty());
        assert!(normalized_empty.network.is_empty());
        assert!(normalized_empty.ip_address.is_empty());

        let mut inst = ConverterRecord::new("conv-default", "subconverter", "docker");
        inst.id = 8;
        inst.set_docker_config(&normalized_empty);
        let body = build_container_create_body(
            &inst,
            "sha256:image",
            "subgate-conv-default-8-1",
            "bridge",
        );
        assert_eq!(body["HostConfig"]["RestartPolicy"]["Name"], "no");
        assert!(body["HostConfig"].get("Binds").is_none());
        assert!(body["HostConfig"].get("PortBindings").is_none());

        let mut cfg = sample_config();
        cfg.ports[0].host_ip = "2001:db8::10".into();
        cfg.ports[0].protocol = "".into();
        let normalized = normalize_docker_config(cfg).unwrap();
        assert_eq!(normalized.ports[0].host_ip, "2001:db8::10");
        assert!(normalized.ports[0].protocol.is_empty());

        let mut declared = DockerConfig::default();
        declared.ports.push(DockerPortMapping {
            host_ip: String::new(),
            host_port: None,
            container_port: 9000,
            protocol: String::new(),
        });
        let declared = normalize_docker_config(declared).unwrap();
        inst.set_docker_config(&declared);
        let declared_body = build_container_create_body(
            &inst,
            "sha256:image",
            "subgate-conv-default-8-2",
            "bridge",
        );
        assert!(declared_body["ExposedPorts"].get("9000/tcp").is_some());
        assert!(declared_body["HostConfig"].get("PortBindings").is_none());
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
        cfg.ports[0].host_port = None;
        assert!(normalize_docker_config(cfg).unwrap_err().contains("宿主机端口"));

        let mut cfg = sample_config();
        cfg.extra_hosts[0].ip = "invalid-ip".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("IP"));

        let mut cfg = sample_config();
        cfg.restart_policy = "sometimes".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("重启策略"));

        let mut cfg = sample_config();
        cfg.ip_address = "not-an-ip".into();
        assert!(normalize_docker_config(cfg).unwrap_err().contains("容器 IP"));
    }

    #[test]
    fn converter_image_must_belong_to_selected_engine_repositories() {
        assert_eq!(
            normalize_converter_image("subconverter", "0.9.0").unwrap(),
            "asdlokj1qpi23/subconverter:0.9.0"
        );
        assert_eq!(
            normalize_converter_image("subconverter", "asdlokj1qpi23/subconverter:latest").unwrap(),
            "asdlokj1qpi23/subconverter:latest"
        );
        assert_eq!(
            normalize_converter_image(
                "subconverter",
                "mirror.example.com/asdlokj1qpi23/subconverter:v0.9.9"
            )
            .unwrap(),
            "mirror.example.com/asdlokj1qpi23/subconverter:v0.9.9"
        );
        assert_eq!(
            normalize_converter_image(
                "subconverter",
                "docker.1ms.run/asdlokj1qpi23/subconverter:latest"
            )
            .unwrap(),
            "docker.1ms.run/asdlokj1qpi23/subconverter:latest"
        );
        assert_eq!(
            normalize_converter_image(
                "subconverter",
                "mirror.example.com/asdlokj1qpi23/subconverter@sha256:abc123"
            )
            .unwrap(),
            "mirror.example.com/asdlokj1qpi23/subconverter@sha256:abc123"
        );
        for rejected in [
            "evil/subconverter:latest",
            "tindy2013/subconverter:latest",
            "mirror.example.com/tindy2013/subconverter:0.8.1",
            "tindy2013/subconverter2:latest",
            "asdlokj1qpi23/subconverter2:latest",
            "docker.1ms.run/evil/asdlokj1qpi23/other:latest",
        ] {
            assert!(
                normalize_converter_image("subconverter", rejected)
                    .unwrap_err()
                    .contains("受支持的镜像仓库"),
                "expected rejection for {rejected}"
            );
        }
    }

    #[test]
    fn static_ip_validation_checks_subnet_gateway_and_bridge() {
        let details = vec![DockerNetworkDetail {
            name: "subgate-net".into(),
            driver: "bridge".into(),
            subnet: "172.20.0.0/24".into(),
            gateway: "172.20.0.1".into(),
            used_ips: vec!["172.20.0.5".into()],
            supports_static_ip: true,
        }];
        assert!(validate_static_ip(&details, "subgate-net", "").is_ok());
        assert!(validate_static_ip(&details, "subgate-net", "172.20.0.23").is_ok());
        assert!(validate_static_ip(&details, "subgate-net", "172.20.0.1").unwrap_err().contains("网关"));
        assert!(validate_static_ip(&details, "subgate-net", "172.20.1.23").unwrap_err().contains("可用主机范围"));
        assert!(validate_static_ip(&details, "bridge", "172.17.0.23").unwrap_err().contains("bridge"));
        assert!(validate_static_ip(&details, "missing", "172.20.0.23").unwrap_err().contains("未找到"));
    }

    #[test]
    fn container_body_maps_advanced_docker_options() {
        let mut inst = ConverterRecord::new("conv1", "subconverter", "docker");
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
            host_port: Some(19054),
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
        assert!(body["HostConfig"]["PortBindings"].get("5353/tcp").is_none());
        assert_eq!(
            body["HostConfig"]["PortBindings"]["5353/udp"][0],
            json!({ "HostIp": "::1", "HostPort": "19054" })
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
            json!(["A=1", "B=2", "SUBGATE_MANAGED_INSTANCE=conv1"])
        );
        assert_eq!(
            body["NetworkingConfig"]["EndpointsConfig"]["app-net"]["Aliases"],
            json!(["subgate-conv1-7-1"])
        );
        assert_eq!(
            body["NetworkingConfig"]["EndpointsConfig"]["app-net"]["IPAMConfig"]["IPv4Address"],
            "172.20.0.8"
        );
    }

    #[test]
    fn managed_backend_tags_preserve_custom_labels() {
        assert_eq!(
            managed_backend_tags("managed,subconverter,东京"),
            "managed,subconverter,东京"
        );
        assert_eq!(
            managed_backend_tags("东京，主力"),
            "managed,subconverter,东京,主力"
        );
        assert_eq!(
            managed_backend_tags("managed,adapter"),
            "managed,subconverter"
        );
    }

    #[test]
    fn container_name_conflicts_are_reported_clearly() {
        let mapped = container_name_conflict(
            "abc",
            "Docker API 返回 HTTP 409：Conflict. The container name \"/abc\" is already in use".into(),
        );
        assert!(mapped.contains("容器名称「abc」已被占用"), "{mapped}");
        assert_eq!(
            container_name_conflict("abc", "other error".into()),
            "other error"
        );
    }

    #[test]
    fn managed_backend_names_migrate_to_instance_names() {
        let db = crate::db::GuardDatabase::open(":memory:").unwrap();
        let backend = db
            .insert_backend(
                "转换器:abc",
                "http://127.0.0.1:9",
                "",
                1,
                true,
                false,
                None,
                "managed,subconverter",
                "managed",
            )
            .unwrap();
        let mut inst = ConverterRecord::new("abc", "subconverter", "docker");
        inst.backend_id = Some(backend.id);
        inst.port = 9;
        db.insert_converter(&inst).unwrap();
        migrate_managed_backend_names(&db);
        assert_eq!(db.get_backend(backend.id).unwrap().unwrap().name, "abc");
    }

    #[test]
    fn docker_endpoint_accepts_socket_proxy_and_tcp() {
        assert_eq!(
            normalize_docker_endpoint(" unix:///var/run/docker.sock ").unwrap(),
            "unix:///var/run/docker.sock"
        );
        assert_eq!(
            normalize_docker_endpoint("unix:///var/run/docker.sock/").unwrap(),
            "unix:///var/run/docker.sock"
        );
        assert_eq!(
            normalize_docker_endpoint("tcp://127.0.0.1:2375").unwrap(),
            "http://127.0.0.1:2375"
        );
        assert_eq!(
            normalize_docker_endpoint("docker-socket-proxy:2375").unwrap(),
            "http://docker-socket-proxy:2375"
        );
        assert_eq!(
            normalize_docker_endpoint("http://docker-socket-proxy:2375/").unwrap(),
            "http://docker-socket-proxy:2375"
        );
        assert_eq!(
            normalize_docker_endpoint("npipe:////./pipe/docker_engine").unwrap(),
            "npipe:////./pipe/docker_engine"
        );
        assert_eq!(
            parse_npipe_path("npipe:////./pipe/docker_engine")
                .unwrap()
                .as_deref(),
            Some(r"\\.\pipe\docker_engine")
        );
        assert!(normalize_docker_endpoint("unix://var/run/docker.sock")
            .unwrap_err()
            .contains("绝对路径"));
        assert!(normalize_docker_endpoint("unix:/var/run/docker.sock")
            .unwrap_err()
            .contains("unix://"));
        assert!(normalize_docker_endpoint("fd://3")
            .unwrap_err()
            .contains("仅支持"));
        assert!(normalize_docker_endpoint("bad endpoint")
            .unwrap_err()
            .contains("格式无效"));
        assert!(normalize_docker_endpoint("npipe:")
            .unwrap_err()
            .contains("npipe"));
        assert_eq!(normalize_docker_endpoint("").unwrap(), "");
    }

    #[test]
    fn settings_payload_reports_source_and_detected_socket() {
        let settings = ConverterSettings {
            docker_api_url: "unix:///var/run/docker.sock".into(),
            docker_network: String::new(),
        };
        let payload = settings_payload(&settings, "detected", "unix:///var/run/docker.sock");
        assert_eq!(payload["dockerApiUrl"], "unix:///var/run/docker.sock");
        assert_eq!(payload["dockerConfigured"], true);
        assert_eq!(payload["dockerApiUrlSource"], "detected");
        assert_eq!(payload["detectedDockerApiUrl"], "unix:///var/run/docker.sock");
    }

    #[test]
    fn converter_catalog_only_bundles_asdlokj1qpi23_image() {
        let catalog = catalog();
        let engine = catalog
            .iter()
            .find(|item| item["id"] == "subconverter")
            .expect("subconverter engine");
        assert_eq!(engine["image"], "asdlokj1qpi23/subconverter:latest");
        assert_eq!(engine["imageRepository"], "asdlokj1qpi23/subconverter");
        let repositories = engine["imageRepositories"].as_array().expect("repositories array");
        assert_eq!(repositories.len(), 1);
        assert_eq!(repositories[0], "asdlokj1qpi23/subconverter");
        let images = engine["images"].as_array().expect("images array");
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["id"], "latest");
        assert_eq!(images[0]["image"], "asdlokj1qpi23/subconverter:latest");
        assert_eq!(
            engine_image_repositories("subconverter"),
            vec!["asdlokj1qpi23/subconverter"]
        );
    }

    #[test]
    fn docker_settings_resolution_prefers_mounted_socket_then_saved_then_env() {
        let (url, source) = resolve_docker_settings(
            Some("http://saved-proxy:2375"),
            "http://env-proxy:2375",
            Some("unix:///var/run/docker.sock".into()),
        );
        assert_eq!(url, "unix:///var/run/docker.sock");
        assert_eq!(source, "detected");

        let (url, source) = resolve_docker_settings(
            Some("http://saved-proxy:2375"),
            "http://env-proxy:2375",
            None,
        );
        assert_eq!(url, "http://saved-proxy:2375");
        assert_eq!(source, "saved");

        let (url, source) = resolve_docker_settings(None, "http://env-proxy:2375", None);
        assert_eq!(url, "http://env-proxy:2375");
        assert_eq!(source, "env");

        let (url, source) = resolve_docker_settings(Some("  "), "", None);
        assert_eq!(url, "");
        assert_eq!(source, "none");
    }

    use crate::config::ServerConfig;
    use crate::db::GuardDatabase;

    #[test]
    fn retire_legacy_process_instances_marks_process_unsupported_and_keeps_docker() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let mut cfg = ServerConfig::from_env();
        cfg.converters_dir = std::env::temp_dir()
            .join(format!("subgate-retire-{}", now_ms()))
            .to_string_lossy()
            .to_string();
        let p_backend = db
            .insert_backend(
                "转换器:p1",
                "http://127.0.0.1:9",
                "",
                1,
                true,
                false,
                None,
                "managed",
                "managed",
            )
            .unwrap();
        let mut proc_rec = ConverterRecord::new("p1", "subconverter", "process");
        proc_rec.status = "running".into();
        proc_rec.backend_id = Some(p_backend.id);
        proc_rec.port = 9;
        let proc_rec = db.insert_converter(&proc_rec).unwrap();

        let d_backend = db
            .insert_backend(
                "转换器:d1",
                "http://127.0.0.1:8",
                "",
                1,
                true,
                false,
                None,
                "managed",
                "managed",
            )
            .unwrap();
        let mut docker_rec = ConverterRecord::new("d1", "subconverter", "docker");
        docker_rec.status = "running".into();
        docker_rec.backend_id = Some(d_backend.id);
        docker_rec.port = 8;
        let docker_rec = db.insert_converter(&docker_rec).unwrap();

        retire_legacy_process_instances(&cfg, &db);

        let after_proc = db.get_converter(proc_rec.id).unwrap().unwrap();
        assert_eq!(after_proc.status, "error");
        assert!(after_proc.last_error.contains("受管进程模式已移除"));
        assert!(!db.get_backend(p_backend.id).unwrap().unwrap().enabled);
        let after_docker = db.get_converter(docker_rec.id).unwrap().unwrap();
        assert_eq!(after_docker.status, "running");
        assert!(db.get_backend(d_backend.id).unwrap().unwrap().enabled);
    }

    #[test]
    fn docker_pull_progress_handles_large_counters_without_overflow() {
        let mut last = std::collections::HashMap::new();
        let value = serde_json::json!({
            "status": "Downloading",
            "id": "layer-1",
            "progress": "",
            "progressDetail": { "current": u64::MAX, "total": u64::MAX }
        });
        let text = format_docker_pull_progress(&value, &mut last).expect("progress line");
        assert!(text.contains("100%"), "unexpected progress text: {text}");
    }
}
