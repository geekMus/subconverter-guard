use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use rand::Rng;
use reqwest::Client;
use sha2::{Digest, Sha256};

use crate::alert::{AlertEvent, AlertManager};
use crate::db::now_ms;
use crate::models::{
    BackendAction, BackendCapabilities, BackendHourBucket, BackendListResponse, BackendRecord,
    BackendStatus, BackendView, PoolSummary, RouteDemand, RouteSimulationCandidate,
    RouteSimulationResult, RoutingSettings,
};

const ENC_PREFIX: &str = "enc:v1:";

fn derive_key(secret: &str) -> [u8; 32] {
    let digest = Sha256::digest(secret.as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

pub fn encrypt_token(plain: &str, secret: Option<&str>) -> String {
    if plain.is_empty() {
        return String::new();
    }
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return plain.to_string();
    };
    let cipher = Aes256Gcm::new_from_slice(&derive_key(secret)).expect("32-byte key");
    let mut nonce_bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce_bytes);
    match cipher.encrypt(Nonce::from_slice(&nonce_bytes), plain.as_bytes()) {
        Ok(ct) => format!(
            "{ENC_PREFIX}{}:{}",
            hex::encode(nonce_bytes),
            hex::encode(ct)
        ),
        Err(_) => plain.to_string(),
    }
}

pub fn decrypt_token(stored: &str, secret: Option<&str>) -> String {
    if stored.is_empty() {
        return String::new();
    }
    if !stored.starts_with(ENC_PREFIX) {
        return stored.to_string();
    }
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let rest = &stored[ENC_PREFIX.len()..];
    let Some((nonce_hex, ct_hex)) = rest.split_once(':') else {
        return String::new();
    };
    let (Ok(nonce_bytes), Ok(ct)) = (hex::decode(nonce_hex), hex::decode(ct_hex)) else {
        return String::new();
    };
    if nonce_bytes.len() != 12 {
        return String::new();
    }
    let cipher = Aes256Gcm::new_from_slice(&derive_key(secret)).expect("32-byte key");
    cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ct.as_slice())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

/// 使用 AES-256-GCM 加密二进制内容；未配置密钥时原样返回并标记 false。
pub fn encrypt_bytes(data: &[u8], secret: Option<&str>) -> (Vec<u8>, bool) {
    let Some(secret) = secret.filter(|s| !s.is_empty()) else {
        return (data.to_vec(), false);
    };
    let cipher = Aes256Gcm::new_from_slice(&derive_key(secret)).expect("32-byte key");
    let mut nonce_bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce_bytes);
    match cipher.encrypt(Nonce::from_slice(&nonce_bytes), data) {
        Ok(ciphertext) => {
            let mut out = Vec::with_capacity(12 + ciphertext.len());
            out.extend_from_slice(&nonce_bytes);
            out.extend_from_slice(&ciphertext);
            (out, true)
        }
        Err(_) => (data.to_vec(), false),
    }
}

/// 解密 `encrypt_bytes` 的输出（前 12 字节为 nonce）。
pub fn decrypt_bytes(data: &[u8], secret: Option<&str>) -> Option<Vec<u8>> {
    let secret = secret.filter(|s| !s.is_empty())?;
    if data.len() <= 12 {
        return None;
    }
    let (nonce_bytes, ciphertext) = data.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(&derive_key(secret)).expect("32-byte key");
    cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .ok()
}

#[derive(Debug, Clone)]
pub struct Backend {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub token: String,
    pub weight: u32,
    pub enabled: bool,
    pub drain: bool,
    pub timeout_ms: Option<u64>,
    pub tags: String,
    pub engine: String,
    pub capabilities: BackendCapabilities,
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Backend {
    pub fn from_record(record: BackendRecord, secret: Option<&str>) -> Self {
        Self {
            id: record.id,
            name: record.name,
            url: record.url.trim_end_matches('/').to_string(),
            token: decrypt_token(&record.token, secret),
            weight: record.weight.max(1),
            enabled: record.enabled,
            drain: record.drain,
            timeout_ms: record.timeout_ms,
            tags: record.tags,
            engine: record.engine,
            capabilities: record.capabilities,
            source: record.source,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }

    pub fn has_token(&self) -> bool {
        !self.token.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CircuitState {
    Closed,
    Open { until_ms: i64 },
    HalfOpen,
}

#[derive(Debug, Clone)]
struct HourBucket {
    ts: i64,
    requests: u64,
    failures: u64,
}

#[derive(Debug, Clone)]
struct RuntimeState {
    current_weight: i64,
    inflight: u64,
    total_requests: u64,
    successes: u64,
    failures: u64,
    failovers_out: u64,
    failovers_in: u64,
    consecutive_failures: u32,
    probe_failures: u32,
    circuit: CircuitState,
    half_open_probe: bool,
    ewma_latency_ms: Option<f64>,
    online: bool,
    version: Option<String>,
    probe_latency_ms: Option<u64>,
    last_error: Option<String>,
    checked_at: Option<i64>,
    hourly: VecDeque<HourBucket>,
}

impl Default for RuntimeState {
    fn default() -> Self {
        Self {
            current_weight: 0,
            inflight: 0,
            total_requests: 0,
            successes: 0,
            failures: 0,
            failovers_out: 0,
            failovers_in: 0,
            consecutive_failures: 0,
            probe_failures: 0,
            circuit: CircuitState::Closed,
            half_open_probe: false,
            ewma_latency_ms: None,
            online: true,
            version: None,
            probe_latency_ms: None,
            last_error: None,
            checked_at: None,
            hourly: VecDeque::new(),
        }
    }
}

impl RuntimeState {
    fn status_name(&self, now: i64) -> &'static str {
        match self.circuit {
            CircuitState::Closed => "closed",
            CircuitState::Open { until_ms } if now >= until_ms => "half_open",
            CircuitState::Open { .. } => "open",
            CircuitState::HalfOpen => "half_open",
        }
    }

    fn circuit_available(&self, now: i64) -> bool {
        match self.circuit {
            CircuitState::Closed => true,
            CircuitState::Open { until_ms } => now >= until_ms && !self.half_open_probe,
            CircuitState::HalfOpen => !self.half_open_probe,
        }
    }

    fn record_bucket(&mut self, now: i64, failed: bool) {
        let hour = (now / 3_600_000) * 3_600_000;
        if let Some(last) = self.hourly.back_mut() {
            if last.ts == hour {
                last.requests += 1;
                if failed {
                    last.failures += 1;
                }
                return;
            }
        }
        self.hourly.push_back(HourBucket {
            ts: hour,
            requests: 1,
            failures: failed as u64,
        });
        while self.hourly.len() > 24 {
            self.hourly.pop_front();
        }
    }

    fn mark_bucket_failure(&mut self, now: i64) {
        let hour = (now / 3_600_000) * 3_600_000;
        if let Some(last) = self.hourly.back_mut() {
            if last.ts == hour {
                last.failures += 1;
                return;
            }
        }
        self.hourly.push_back(HourBucket {
            ts: hour,
            requests: 1,
            failures: 1,
        });
        while self.hourly.len() > 24 {
            self.hourly.pop_front();
        }
    }

    fn update_latency(&mut self, latency_ms: u64) {
        let sample = latency_ms as f64;
        self.ewma_latency_ms = Some(match self.ewma_latency_ms {
            Some(prev) => prev * 0.7 + sample * 0.3,
            None => sample,
        });
    }

    fn hourly_view(&self) -> Vec<BackendHourBucket> {
        self.hourly
            .iter()
            .map(|b| BackendHourBucket {
                ts: b.ts,
                requests: b.requests,
                failures: b.failures,
            })
            .collect()
    }
}

struct PoolInner {
    backends: Vec<Backend>,
    routing: RoutingSettings,
    runtime: HashMap<i64, RuntimeState>,
}

#[derive(Debug, Clone, Default)]
pub struct SelectionContext {
    pub client_ip: String,
    pub sub_id: Option<String>,
    pub sticky_url: String,
    pub demand: RouteDemand,
}

pub struct AttemptLease {
    pool: Arc<BackendPool>,
    backend: Backend,
    probe: bool,
    finished: bool,
    route_rule: Option<String>,
    route_reason: String,
}

impl AttemptLease {
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    pub fn route_rule(&self) -> Option<&str> {
        self.route_rule.as_deref()
    }

    pub fn route_reason(&self) -> &str {
        &self.route_reason
    }

    pub fn finish_success(mut self, latency_ms: u64) {
        self.finished = true;
        self.pool.record_success(self.backend.id, latency_ms);
    }

    pub fn finish_neutral(mut self, latency_ms: u64) {
        self.finished = true;
        self.pool.record_neutral(self.backend.id, latency_ms);
    }

    pub fn finish_failure(mut self, latency_ms: u64, error: &str) {
        self.finished = true;
        self.pool.record_failure(self.backend.id, latency_ms, error);
    }
}

impl Drop for AttemptLease {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.pool.inner.lock() {
            if let Some(rt) = inner.runtime.get_mut(&self.backend.id) {
                rt.inflight = rt.inflight.saturating_sub(1);
                if self.probe && !self.finished {
                    rt.half_open_probe = false;
                }
            }
        }
    }
}

pub struct BackendPool {
    inner: Mutex<PoolInner>,
    alerts: Option<Arc<AlertManager>>,
}

fn fnv1a(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn rendezvous_score(key: &str, backend_id: i64, weight: u32) -> f64 {
    let seed = format!("{key}:{backend_id}");
    let u = ((fnv1a(&seed) >> 11) as f64 + 0.5) / ((1u64 << 53) as f64);
    -(weight.max(1) as f64) / u.ln()
}

impl BackendPool {
    pub fn new(
        backends: Vec<Backend>,
        routing: RoutingSettings,
        alerts: Option<Arc<AlertManager>>,
    ) -> Self {
        let mut runtime = HashMap::new();
        for backend in &backends {
            runtime.insert(backend.id, RuntimeState::default());
        }
        Self {
            inner: Mutex::new(PoolInner {
                backends,
                routing: routing.normalized(),
                runtime,
            }),
            alerts,
        }
    }

    pub fn reload(&self, backends: Vec<Backend>, routing: RoutingSettings) {
        if let Ok(mut inner) = self.inner.lock() {
            let mut old_runtime = std::mem::take(&mut inner.runtime);
            let mut new_runtime = HashMap::new();
            for backend in &backends {
                let mut rt = old_runtime.remove(&backend.id).unwrap_or_default();
                rt.current_weight = 0;
                new_runtime.insert(backend.id, rt);
            }
            inner.backends = backends;
            inner.routing = routing.normalized();
            inner.runtime = new_runtime;
        }
    }

    pub fn set_routing(&self, routing: RoutingSettings) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.routing = routing.normalized();
        }
    }

    pub fn routing(&self) -> RoutingSettings {
        self.inner
            .lock()
            .map(|inner| inner.routing.clone())
            .unwrap_or_default()
    }

    pub fn backends(&self) -> Vec<Backend> {
        self.inner
            .lock()
            .map(|inner| inner.backends.clone())
            .unwrap_or_default()
    }

    pub fn backend_by_id(&self, id: i64) -> Option<Backend> {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.backends.iter().find(|b| b.id == id).cloned())
    }

    fn emit_events(&self, events: Vec<AlertEvent>) {
        if let Some(alerts) = &self.alerts {
            for event in events {
                alerts.emit(event);
            }
        }
    }

    fn sticky_value(&self, ctx: &SelectionContext, routing: &RoutingSettings) -> String {
        match routing.sticky_key.as_str() {
            "ip" => ctx.client_ip.clone(),
            "url" => ctx.sticky_url.clone(),
            _ => ctx
                .sub_id
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if !ctx.sticky_url.is_empty() {
                        ctx.sticky_url.clone()
                    } else {
                        ctx.client_ip.clone()
                    }
                }),
        }
    }

    pub fn pick_next(
        self: &Arc<Self>,
        ctx: &SelectionContext,
        tried: &[i64],
    ) -> Option<AttemptLease> {
        let now = now_ms();
        let tried_set: HashSet<i64> = tried.iter().copied().collect();
        let mut all_down_alert: Option<AlertEvent> = None;

        let chosen = {
            let mut inner = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return None,
            };
            let routing = inner.routing.clone();
            let candidate_indices: Vec<usize> = inner
                .backends
                .iter()
                .enumerate()
                .filter(|(_, b)| b.enabled && !b.drain && !tried_set.contains(&b.id))
                .map(|(i, _)| i)
                .collect();
            if candidate_indices.is_empty() {
                None
            } else {
                let matched_rule =
                    crate::routing::first_matching_rule(&routing, &ctx.demand).cloned();
                let mut rule_fallback = false;
                let cap_candidates: Vec<usize> = if routing.capability_filter_enabled {
                    let filtered: Vec<usize> = candidate_indices
                        .iter()
                        .copied()
                        .filter(|&i| {
                            crate::routing::check_backend(
                                &inner.backends[i],
                                &routing,
                                &ctx.demand,
                                matched_rule.as_ref(),
                            )
                            .is_ok()
                        })
                        .collect();
                    if filtered.is_empty()
                        && !candidate_indices.is_empty()
                        && matched_rule
                            .as_ref()
                            .is_some_and(crate::routing::allows_fallback)
                    {
                        let fallback: Vec<usize> = candidate_indices
                            .iter()
                            .copied()
                            .filter(|&i| {
                                crate::routing::check_backend(
                                    &inner.backends[i],
                                    &routing,
                                    &ctx.demand,
                                    None,
                                )
                                .is_ok()
                            })
                            .collect();
                        if !fallback.is_empty() {
                            rule_fallback = true;
                            fallback
                        } else {
                            filtered
                        }
                    } else {
                        filtered
                    }
                } else {
                    candidate_indices.clone()
                };
                if cap_candidates.is_empty() {
                    None
                } else {
                let mut eligible: Vec<usize> = cap_candidates
                    .iter()
                    .copied()
                    .filter(|&i| {
                        let id = inner.backends[i].id;
                        inner
                            .runtime
                            .get(&id)
                            .map(|rt| rt.circuit_available(now))
                            .unwrap_or(true)
                    })
                    .collect();

                let mut fail_open = false;
                if eligible.is_empty() {
                    // All remaining candidates are circuit-open: let one probe through
                    // (fail-open) so a fully degraded pool can still try best-effort.
                    eligible = cap_candidates
                        .iter()
                        .copied()
                        .filter(|&i| {
                            let id = inner.backends[i].id;
                            inner
                                .runtime
                                .get(&id)
                                .map(|rt| !rt.half_open_probe)
                                .unwrap_or(true)
                        })
                        .collect();
                    fail_open = true;
                }

                if eligible.is_empty() {
                    if tried.is_empty() {
                        let healthy = inner
                            .backends
                            .iter()
                            .filter(|b| b.enabled && !b.drain)
                            .count();
                        if healthy > 0 {
                            all_down_alert = Some(AlertEvent {
                                key: "pool-all-down".into(),
                                level: "error".into(),
                                title: "所有转换后端均不可用".into(),
                                message: format!(
                                    "{} 个已启用的后端节点都处于自动暂停或检测中状态，请检查后端服务",
                                    healthy
                                ),
                            });
                        }
                    }
                    None
                } else {
                    let sticky_value = self.sticky_value(ctx, &routing);
                    let canary_choice = if !fail_open
                        && routing.canary_percent > 0
                        && let Some(cid) = routing.canary_backend_id
                        && (fnv1a(&format!("canary:{sticky_value}")) % 100)
                            < routing.canary_percent as u64
                    {
                        eligible
                            .iter()
                            .copied()
                            .find(|&i| inner.backends[i].id == cid)
                    } else {
                        None
                    };

                    let chosen_idx = if let Some(idx) = canary_choice {
                        idx
                    } else {
                        match routing.strategy.as_str() {
                            "least_latency" => {
                                let mut best: Option<(usize, f64)> = None;
                                for &i in &eligible {
                                    let backend = &inner.backends[i];
                                    let rt = inner
                                        .runtime
                                        .get(&backend.id)
                                        .cloned()
                                        .unwrap_or_default();
                                    let base = rt
                                        .ewma_latency_ms
                                        .or(rt.probe_latency_ms.map(|v| v as f64))
                                        .unwrap_or(100.0)
                                        .max(1.0);
                                    let score = base * (1.0 + rt.inflight as f64)
                                        / backend.weight.max(1) as f64;
                                    let better = match best {
                                        None => true,
                                        Some((_, best_score)) => score < best_score - f64::EPSILON,
                                    };
                                    if better {
                                        best = Some((i, score));
                                    }
                                }
                                best.map(|(i, _)| i).unwrap_or(eligible[0])
                            }
                            "sticky" => {
                                let mut best = eligible[0];
                                let mut best_score = f64::NEG_INFINITY;
                                for &i in &eligible {
                                    let backend = &inner.backends[i];
                                    let score = rendezvous_score(
                                        &sticky_value,
                                        backend.id,
                                        backend.weight,
                                    );
                                    if score > best_score {
                                        best_score = score;
                                        best = i;
                                    }
                                }
                                best
                            }
                            _ => {
                                // Smooth weighted round-robin (Nginx SWRR).
                                let weighted: Vec<(usize, i64, i64)> = eligible
                                    .iter()
                                    .map(|&i| {
                                        let b = &inner.backends[i];
                                        (i, b.id, b.weight.max(1) as i64)
                                    })
                                    .collect();
                                let total_weight: i64 =
                                    weighted.iter().map(|(_, _, w)| *w).sum();
                                let mut best_i = weighted[0].0;
                                let mut best_current = i64::MIN;
                                for (idx, id, weight) in &weighted {
                                    let rt = inner.runtime.entry(*id).or_default();
                                    rt.current_weight += *weight;
                                    if rt.current_weight > best_current {
                                        best_current = rt.current_weight;
                                        best_i = *idx;
                                    }
                                }
                                if let Some((_, id, _)) =
                                    weighted.iter().find(|(idx, _, _)| *idx == best_i)
                                    && let Some(rt) = inner.runtime.get_mut(id)
                                {
                                    rt.current_weight -= total_weight;
                                }
                                best_i
                            }
                        }
                    };

                    let route_rule_name = matched_rule.as_ref().map(|rule| rule.name.clone());
                    let mut route_reason = if let Some(rule) = &matched_rule {
                        let mut text = format!("rule={} ({})", rule.name, rule.id);
                        if rule_fallback {
                            text.push_str("; fallback=no-rule-candidate");
                        }
                        if !rule.action.require_features.is_empty() {
                            text.push_str(&format!(
                                "; requiredFeatures={}",
                                rule.action.require_features.join(",")
                            ));
                        }
                        text
                    } else if routing.capability_filter_enabled {
                        if ctx.demand.target.is_empty() {
                            "capability-filter".into()
                        } else {
                            format!("capability-filter; target={}", ctx.demand.target)
                        }
                    } else {
                        String::new()
                    };
                    if fail_open {
                        route_reason.push_str("; fail-open");
                    }
                    let backend = inner.backends[chosen_idx].clone();
                    let was_retry = !tried.is_empty();
                    let rt = inner.runtime.entry(backend.id).or_default();
                    let mut is_probe = false;
                    match rt.circuit {
                        CircuitState::Closed => {
                            if fail_open {
                                rt.half_open_probe = true;
                                is_probe = true;
                            }
                        }
                        CircuitState::Open { until_ms } => {
                            if now >= until_ms || fail_open {
                                rt.circuit = CircuitState::HalfOpen;
                                rt.half_open_probe = true;
                                is_probe = true;
                            }
                        }
                        CircuitState::HalfOpen => {
                            rt.half_open_probe = true;
                            is_probe = true;
                        }
                    }
                    rt.inflight += 1;
                    rt.total_requests += 1;
                    if was_retry {
                        rt.failovers_in += 1;
                    }
                    let now_bucket = now;
                    let rt = inner.runtime.get_mut(&backend.id).unwrap();
                    rt.record_bucket(now_bucket, false);
                    Some((backend, is_probe, route_rule_name, route_reason))
                }
                }
            }
        };

        if let Some(event) = all_down_alert {
            self.emit_events(vec![event]);
        }

        chosen.map(|(backend, probe, route_rule, route_reason)| AttemptLease {
            pool: Arc::clone(self),
            backend,
            probe,
            finished: false,
            route_rule,
            route_reason,
        })
    }

    /// Reserve a specific backend for admin test-console requests, bypassing
    /// scheduling/circuit gating (useful to test a disabled or broken node).
    pub fn reserve_specific(self: &Arc<Self>, id: i64) -> Option<AttemptLease> {
        let mut inner = self.inner.lock().ok()?;
        let backend = inner.backends.iter().find(|b| b.id == id).cloned()?;
        let rt = inner.runtime.entry(backend.id).or_default();
        rt.inflight += 1;
        rt.total_requests += 1;
        rt.record_bucket(now_ms(), false);
        drop(inner);
        Some(AttemptLease {
            pool: Arc::clone(self),
            backend,
            probe: false,
            finished: false,
            route_rule: None,
            route_reason: "pinned-backend".into(),
        })
    }

    /// 仅用于后台规则模拟：不消耗分配状态，返回命中规则、候选过滤原因与估算选中后端。
    pub fn simulate_route(&self, ctx: &SelectionContext) -> RouteSimulationResult {
        let demand = ctx.demand.clone();
        let Ok(inner) = self.inner.lock() else {
            return RouteSimulationResult {
                demand,
                matched_rule: None,
                rule_fallback: false,
                selected_backend_id: None,
                selected_backend_name: None,
                candidates: Vec::new(),
            };
        };
        let routing = &inner.routing;
        let now = now_ms();
        let matched_rule = crate::routing::first_matching_rule(routing, &demand).cloned();

        let rule_checks: Vec<(Result<(), String>, Result<(), String>)> = inner
            .backends
            .iter()
            .map(|backend| {
                (
                    crate::routing::check_backend(backend, routing, &demand, matched_rule.as_ref()),
                    crate::routing::check_backend(backend, routing, &demand, None),
                )
            })
            .collect();
        let any_rule_candidate = inner.backends.iter().enumerate().any(|(index, backend)| {
            let rt = inner.runtime.get(&backend.id).cloned().unwrap_or_default();
            backend.enabled
                && !backend.drain
                && rule_checks[index].0.is_ok()
                && rt.circuit_available(now)
                && rt.online
        });
        let rule_fallback = matched_rule.is_some()
            && !any_rule_candidate
            && matched_rule
                .as_ref()
                .is_some_and(crate::routing::allows_fallback);

        let mut candidates = Vec::with_capacity(inner.backends.len());
        let mut eligible_indices: Vec<usize> = Vec::new();
        for (index, backend) in inner.backends.iter().enumerate() {
            let rt = inner.runtime.get(&backend.id).cloned().unwrap_or_default();
            let mut reasons: Vec<String> = Vec::new();
            if !backend.enabled {
                reasons.push("已停用".into());
            }
            if backend.drain {
                reasons.push("已暂停接新请求".into());
            }
            let (rule_result, base_result) = &rule_checks[index];
            let capability_ok = if !routing.capability_filter_enabled {
                true
            } else if matched_rule.is_some() && !rule_fallback {
                match rule_result {
                    Ok(()) => true,
                    Err(reason) => {
                        reasons.push(format!("规则过滤：{reason}"));
                        false
                    }
                }
            } else {
                match base_result {
                    Ok(()) => true,
                    Err(reason) => {
                        reasons.push(format!("能力过滤：{reason}"));
                        false
                    }
                }
            };
            if rule_fallback {
                reasons.push("规则无可用后端，按 fallbackAny 退回基础能力候选".into());
            }
            let available = rt.circuit_available(now) && rt.online;
            if !available {
                reasons.push("后端离线或处于熔断/探测状态".into());
            }
            let eligible = backend.enabled && !backend.drain && capability_ok && available;
            if eligible {
                eligible_indices.push(index);
            } else if reasons.is_empty() {
                reasons.push("可用".into());
            }
            candidates.push(RouteSimulationCandidate {
                backend_id: backend.id,
                name: backend.name.clone(),
                engine: backend.engine.clone(),
                enabled: backend.enabled,
                drain: backend.drain,
                online: rt.online,
                eligible,
                reasons,
                capabilities: backend.capabilities.clone(),
            });
        }

        let mut selected_idx: Option<usize> = None;
        if !eligible_indices.is_empty() {
            let sticky_value = self.sticky_value(ctx, routing);
            let canary_choice = if routing.canary_percent > 0
                && let Some(cid) = routing.canary_backend_id
                && (fnv1a(&format!("canary:{sticky_value}")) % 100)
                    < routing.canary_percent as u64
            {
                eligible_indices
                    .iter()
                    .copied()
                    .find(|&index| inner.backends[index].id == cid)
            } else {
                None
            };
            selected_idx = canary_choice.or_else(|| match routing.strategy.as_str() {
                "least_latency" => {
                    let mut best: Option<(usize, f64)> = None;
                    for &index in &eligible_indices {
                        let backend = &inner.backends[index];
                        let rt = inner.runtime.get(&backend.id).cloned().unwrap_or_default();
                        let base = rt
                            .ewma_latency_ms
                            .or(rt.probe_latency_ms.map(|v| v as f64))
                            .unwrap_or(100.0)
                            .max(1.0);
                        let score = base * (1.0 + rt.inflight as f64)
                            / backend.weight.max(1) as f64;
                        if best.is_none_or(|(_, best_score)| score < best_score) {
                            best = Some((index, score));
                        }
                    }
                    best.map(|(index, _)| index).or_else(|| eligible_indices.first().copied())
                }
                "sticky" => {
                    let mut best = eligible_indices[0];
                    let mut best_score = f64::NEG_INFINITY;
                    for &index in &eligible_indices {
                        let backend = &inner.backends[index];
                        let score =
                            rendezvous_score(&sticky_value, backend.id, backend.weight);
                        if score > best_score {
                            best_score = score;
                            best = index;
                        }
                    }
                    Some(best)
                }
                _ => {
                    let mut best: Option<(usize, i64)> = None;
                    for &index in &eligible_indices {
                        let backend = &inner.backends[index];
                        let rt = inner.runtime.get(&backend.id).cloned().unwrap_or_default();
                        let score = rt.current_weight + backend.weight.max(1) as i64;
                        if best.is_none_or(|(_, best_score)| score > best_score) {
                            best = Some((index, score));
                        }
                    }
                    best.map(|(index, _)| index)
                }
            });
        }
        let (selected_backend_id, selected_backend_name) = selected_idx
            .map(|index| {
                let backend = &inner.backends[index];
                (Some(backend.id), Some(backend.name.clone()))
            })
            .unwrap_or((None, None));
        RouteSimulationResult {
            demand,
            matched_rule,
            rule_fallback,
            selected_backend_id,
            selected_backend_name,
            candidates,
        }
    }

    pub fn mark_failover_out(&self, backend_id: i64) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(rt) = inner.runtime.get_mut(&backend_id) {
                rt.failovers_out += 1;
            }
        }
    }

    fn record_success(&self, backend_id: i64, latency_ms: u64) {
        let now = now_ms();
        let mut events = Vec::new();
        {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            let backend = inner.backends.iter().find(|b| b.id == backend_id).cloned();
            let Some(rt) = inner.runtime.get_mut(&backend_id) else {
                return;
            };
            rt.successes += 1;
            rt.consecutive_failures = 0;
            rt.probe_failures = 0;
            rt.last_error = None;
            rt.update_latency(latency_ms);
            let _ = now;
            let was_open = !matches!(rt.circuit, CircuitState::Closed);
            rt.circuit = CircuitState::Closed;
            rt.half_open_probe = false;
            if !rt.online {
                rt.online = true;
            }
            if was_open && let Some(b) = backend {
                events.push(AlertEvent {
                    key: format!("backend-up-{}", b.id),
                    level: "info".into(),
                    title: "转换后端已恢复".into(),
                    message: format!("节点 {} ({}) 已恢复正常并重新加入调度", b.name, b.url),
                });
            }
        }
        self.emit_events(events);
    }

    fn record_neutral(&self, backend_id: i64, latency_ms: u64) {
        let now = now_ms();
        let mut events = Vec::new();
        {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            let backend = inner.backends.iter().find(|b| b.id == backend_id).cloned();
            let Some(rt) = inner.runtime.get_mut(&backend_id) else {
                return;
            };
            rt.update_latency(latency_ms);
            let _ = now;
            rt.consecutive_failures = 0;
            rt.probe_failures = 0;
            rt.last_error = None;
            rt.online = true;
            let was_open = !matches!(rt.circuit, CircuitState::Closed);
            if matches!(rt.circuit, CircuitState::HalfOpen) {
                rt.circuit = CircuitState::Closed;
            }
            rt.half_open_probe = false;
            if was_open && matches!(rt.circuit, CircuitState::Closed) && let Some(b) = backend {
                events.push(AlertEvent {
                    key: format!("backend-up-{}", b.id),
                    level: "info".into(),
                    title: "转换后端已恢复".into(),
                    message: format!("节点 {} ({}) 已恢复响应", b.name, b.url),
                });
            }
        }
        self.emit_events(events);
    }

    fn record_failure(&self, backend_id: i64, _latency_ms: u64, error: &str) {
        let now = now_ms();
        let mut events = Vec::new();
        {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            let routing = inner.routing.clone();
            let backend = inner.backends.iter().find(|b| b.id == backend_id).cloned();
            let Some(rt) = inner.runtime.get_mut(&backend_id) else {
                return;
            };
            rt.failures += 1;
            rt.consecutive_failures += 1;
            rt.last_error = Some(error.chars().take(300).collect());
            rt.mark_bucket_failure(now);
            rt.half_open_probe = false;
            let cooldown_ms = routing.cooldown_sec as i64 * 1000;
            let mut opened = false;
            match rt.circuit {
                CircuitState::Closed => {
                    if rt.consecutive_failures >= routing.failure_threshold {
                        rt.circuit = CircuitState::Open {
                            until_ms: now + cooldown_ms,
                        };
                        opened = true;
                    }
                }
                CircuitState::HalfOpen => {
                    rt.circuit = CircuitState::Open {
                        until_ms: now + cooldown_ms,
                    };
                    opened = true;
                }
                CircuitState::Open { .. } => {
                    rt.circuit = CircuitState::Open {
                        until_ms: now + cooldown_ms,
                    };
                }
            }
            if opened
                && let Some(b) = backend
            {
                events.push(AlertEvent {
                    key: format!("backend-down-{}", b.id),
                    level: "error".into(),
                    title: "转换后端已自动暂停".into(),
                    message: format!(
                        "节点 {} ({}) 连续失败 {} 次，已暂停分配请求 {} 秒：{}",
                        b.name, b.url, rt.consecutive_failures, routing.cooldown_sec, error
                    ),
                });
            }
        }
        self.emit_events(events);
    }

    pub fn record_probe(&self, backend_id: i64, result: Result<(String, u64), String>) {
        let now = now_ms();
        let mut events = Vec::new();
        {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            let routing = inner.routing.clone();
            let backend = inner.backends.iter().find(|b| b.id == backend_id).cloned();
            let Some(rt) = inner.runtime.get_mut(&backend_id) else {
                return;
            };
            match result {
                Ok((version, latency_ms)) => {
                    let was_online = rt.online;
                    let was_open = !matches!(rt.circuit, CircuitState::Closed);
                    rt.online = true;
                    rt.version = Some(version);
                    rt.probe_latency_ms = Some(latency_ms);
                    rt.checked_at = Some(now);
                    rt.probe_failures = 0;
                    rt.consecutive_failures = 0;
                    rt.last_error = None;
                    // 探测确认后端可用时同步关闭熔断，避免界面长期停留在“正在尝试恢复”。
                    rt.circuit = CircuitState::Closed;
                    rt.half_open_probe = false;
                    if (!was_online || was_open)
                        && let Some(b) = backend
                    {
                        events.push(AlertEvent {
                            key: format!("backend-probe-up-{}", b.id),
                            level: "info".into(),
                            title: if was_open {
                                "转换后端已恢复".into()
                            } else {
                                "转换后端连接检测恢复".into()
                            },
                            message: format!("节点 {} ({}) 连接检测恢复正常并重新加入调度", b.name, b.url),
                        });
                    }
                }
                Err(err) => {
                    let was_online = rt.online;
                    rt.online = false;
                    rt.checked_at = Some(now);
                    rt.last_error = Some(err.chars().take(300).collect());
                    rt.probe_failures += 1;
                    let mut just_opened = false;
                    let cooldown_ms = routing.cooldown_sec as i64 * 1000;
                    match rt.circuit {
                        CircuitState::Closed => {
                            if rt.probe_failures >= routing.failure_threshold {
                                rt.circuit = CircuitState::Open {
                                    until_ms: now + cooldown_ms,
                                };
                                just_opened = true;
                            }
                        }
                        CircuitState::Open { .. } | CircuitState::HalfOpen => {
                            rt.circuit = CircuitState::Open {
                                until_ms: now + cooldown_ms,
                            };
                            rt.half_open_probe = false;
                        }
                    }
                    if let Some(b) = backend {
                        if was_online || just_opened {
                            events.push(AlertEvent {
                                key: format!("backend-probe-down-{}", b.id),
                                level: "warn".into(),
                                title: "转换后端连接检测失败".into(),
                                message: format!("节点 {} ({}) 连接检测失败：{}", b.name, b.url, err),
                            });
                        }
                    }
                }
            }
        }
        self.emit_events(events);
    }

    pub fn snapshot(&self) -> BackendListResponse {
        let now = now_ms();
        let Ok(inner) = self.inner.lock() else {
            return BackendListResponse {
                items: Vec::new(),
                summary: PoolSummary {
                    total: 0,
                    enabled: 0,
                    healthy: 0,
                    open_circuit: 0,
                    draining: 0,
                    active_requests: 0,
                    strategy: "weighted_rr".into(),
                },
                routing: RoutingSettings::default(),
            };
        };
        let mut items = Vec::with_capacity(inner.backends.len());
        let mut healthy = 0;
        let mut enabled = 0;
        let mut open_circuit = 0;
        let mut draining = 0;
        let mut active_requests = 0u64;
        for backend in &inner.backends {
            let rt = inner.runtime.get(&backend.id).cloned().unwrap_or_default();
            if backend.enabled {
                enabled += 1;
            }
            if backend.enabled && backend.drain {
                draining += 1;
            }
            let circuit = rt.status_name(now).to_string();
            if backend.enabled && circuit == "open" {
                open_circuit += 1;
            }
            if backend.enabled && !backend.drain && rt.online && circuit == "closed" {
                healthy += 1;
            }
            active_requests += rt.inflight;
            items.push(BackendView {
                id: backend.id,
                name: backend.name.clone(),
                url: backend.url.clone(),
                has_token: backend.has_token(),
                weight: backend.weight,
                enabled: backend.enabled,
                drain: backend.drain,
                timeout_ms: backend.timeout_ms,
                tags: backend.tags.clone(),
                engine: backend.engine.clone(),
                capabilities: backend.capabilities.clone(),
                source: backend.source.clone(),
                created_at: backend.created_at,
                updated_at: backend.updated_at,
                online: rt.online,
                circuit,
                version: rt.version.clone(),
                probe_latency_ms: rt.probe_latency_ms,
                ewma_latency_ms: rt.ewma_latency_ms.map(|v| v.round() as u64),
                consecutive_failures: rt.consecutive_failures,
                last_error: rt.last_error.clone(),
                checked_at: rt.checked_at,
                active_requests: rt.inflight,
                requests: rt.total_requests,
                successes: rt.successes,
                failures: rt.failures,
                failovers_out: rt.failovers_out,
                failovers_in: rt.failovers_in,
                hourly: rt.hourly_view(),
            });
        }
        BackendListResponse {
            items,
            summary: PoolSummary {
                total: inner.backends.len(),
                enabled,
                healthy,
                open_circuit,
                draining,
                active_requests,
                strategy: inner.routing.strategy.clone(),
            },
            routing: inner.routing.clone(),
        }
    }

    /// Compatibility shape for the legacy /api/admin/backend/status endpoint.
    pub fn legacy_status(&self) -> BackendStatus {
        let response = self.snapshot();
        let now = now_ms();
        let probes: Vec<u64> = response
            .items
            .iter()
            .filter_map(|b| b.probe_latency_ms)
            .collect();
        let avg_latency = if probes.is_empty() {
            None
        } else {
            Some(probes.iter().sum::<u64>() / probes.len() as u64)
        };
        let first = response.items.first();
        BackendStatus {
            online: response.summary.healthy > 0,
            upstream_url: first
                .map(|b| b.url.clone())
                .unwrap_or_else(|| "no backends configured".into()),
            version: Some(format!(
                "{}/{} backends online",
                response.summary.healthy, response.summary.total
            )),
            latency_ms: avg_latency,
            has_upstream_token: response.items.iter().any(|b| b.has_token),
            error: if response.summary.healthy == 0 {
                Some("no healthy backends available".into())
            } else {
                None
            },
            checked_at: now,
        }
    }
}

pub async fn probe_backend(http: &Client, backend: &Backend) -> Result<(String, u64), String> {
    let start = Instant::now();
    let url = format!("{}/version", backend.url);
    let direct;
    let http = if backend.source == "managed" {
        direct = crate::converters::direct_http();
        &direct
    } else {
        http
    };
    let res = http
        .get(&url)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default().trim().to_string();
    if !status.is_success() {
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            text.chars().take(120).collect::<String>()
        ));
    }
    Ok((
        if text.is_empty() {
            "unknown".into()
        } else {
            text
        },
        start.elapsed().as_millis() as u64,
    ))
}

pub async fn execute_backend_action_for(
    http: &Client,
    backend: &Backend,
    action: BackendAction,
) -> (bool, u16, String) {
    if backend.engine == "adapter" {
        return crate::adapter::call_adapter_action(&crate::converters::direct_http(), backend, action).await;
    }
    let direct = if backend.source == "managed" {
        Some(crate::converters::direct_http())
    } else {
        None
    };
    let http = direct.as_ref().unwrap_or(http);
    let path = match action {
        BackendAction::Readconf => "/readconf",
        BackendAction::Refreshrules => "/refreshrules",
        BackendAction::Flushcache => "/flushcache",
    };
    let Ok(mut url) = url::Url::parse(&format!("{}{}", backend.url, path)) else {
        return (false, 502, "Invalid backend URL".into());
    };
    if !backend.token.is_empty() {
        url.query_pairs_mut().append_pair("token", &backend.token);
    }
    match http
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
    {
        Ok(res) => {
            let status = res.status().as_u16();
            let ok = res.status().is_success();
            let body = res.text().await.unwrap_or_default().trim().to_string();
            (ok, status, body)
        }
        Err(err) => (false, 502, err.without_url().to_string()),
    }
}

/// Build a backend pool handle from raw database records.
pub fn build_pool_from_records(
    records: Vec<BackendRecord>,
    routing: RoutingSettings,
    secret: Option<&str>,
    alerts: Option<Arc<AlertManager>>,
) -> BackendPool {
    let backends = records
        .into_iter()
        .map(|r| Backend::from_record(r, secret))
        .collect();
    BackendPool::new(backends, routing, alerts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backend(id: i64, name: &str, url: &str, weight: u32) -> Backend {
        Backend {
            id,
            name: name.into(),
            url: url.into(),
            token: String::new(),
            weight,
            enabled: true,
            drain: false,
            timeout_ms: None,
            tags: String::new(),
            engine: String::new(),
            capabilities: BackendCapabilities::default(),
            source: "manual".into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn pool(backends: Vec<Backend>, routing: RoutingSettings) -> Arc<BackendPool> {
        Arc::new(BackendPool::new(backends, routing, None))
    }

    #[test]
    fn token_roundtrip_with_secret() {
        let enc = encrypt_token("up-secret", Some("master-key"));
        assert!(enc.starts_with(ENC_PREFIX));
        assert_ne!(enc, "up-secret");
        assert_eq!(decrypt_token(&enc, Some("master-key")), "up-secret");
        assert_eq!(decrypt_token(&enc, Some("wrong-key")), "");
        assert_eq!(encrypt_token("plain", None), "plain");
        assert_eq!(decrypt_token("plain", Some("master-key")), "plain");
    }

    #[test]
    fn weighted_round_robin_distribution() {
        let pool = pool(
            vec![
                backend(1, "a", "http://a:25500", 7),
                backend(2, "b", "http://b:25500", 3),
            ],
            RoutingSettings::default(),
        );
        let ctx = SelectionContext {
            client_ip: "127.0.0.1".into(),
            sub_id: Some("u1".into()),
            sticky_url: "https://x/sub".into(),
            demand: RouteDemand::default(),
        };
        let mut counts = HashMap::new();
        for _ in 0..10 {
            let lease = pool.pick_next(&ctx, &[]).expect("candidate");
            *counts.entry(lease.backend().id).or_insert(0) += 1;
            lease.finish_success(10);
        }
        assert_eq!(counts.get(&1).copied().unwrap_or(0), 7);
        assert_eq!(counts.get(&2).copied().unwrap_or(0), 3);
    }

    #[test]
    fn circuit_breaker_opens_and_half_open_probe_is_single_flight() {
        let routing = RoutingSettings {
            failure_threshold: 2,
            cooldown_sec: 30,
            max_attempts: 2,
            ..RoutingSettings::default()
        };
        let pool = pool(vec![backend(1, "a", "http://a:25500", 1)], routing);
        let ctx = SelectionContext::default();
        for _ in 0..2 {
            let lease = pool.pick_next(&ctx, &[]).unwrap();
            lease.finish_failure(5, "connection refused");
        }
        let snap = pool.snapshot();
        assert_eq!(snap.items[0].circuit, "open");
        assert_eq!(snap.items[0].failures, 2);
        // Only one fail-open probe is allowed at a time.
        let probe = pool.pick_next(&ctx, &[]).expect("fail-open probe");
        assert!(pool.pick_next(&ctx, &[]).is_none());
        probe.finish_success(3);
        let snap = pool.snapshot();
        assert_eq!(snap.items[0].circuit, "closed");
        assert_eq!(snap.items[0].consecutive_failures, 0);
        assert_eq!(snap.items[0].last_error, None);

        // Successful health probes must also recover the circuit after request failures.
        for _ in 0..2 {
            let lease = pool.pick_next(&ctx, &[]).unwrap();
            lease.finish_failure(5, "error sending request");
        }
        assert_eq!(pool.snapshot().items[0].circuit, "open");
        assert!(pool.snapshot().items[0].last_error.is_some());
        pool.record_probe(1, Ok(("subconverter v1.0".into(), 1)));
        let snap = pool.snapshot();
        assert_eq!(snap.items[0].online, true);
        assert_eq!(snap.items[0].circuit, "closed");
        assert_eq!(snap.items[0].version.as_deref(), Some("subconverter v1.0"));
        assert_eq!(snap.items[0].last_error, None);
        assert_eq!(snap.items[0].consecutive_failures, 0);

        // Failed probes must not leave the circuit stuck in half_open forever.
        for _ in 0..2 {
            let lease = pool.pick_next(&ctx, &[]).unwrap();
            lease.finish_failure(5, "error sending request");
        }
        pool.record_probe(1, Err("connection refused".into()));
        let snap = pool.snapshot();
        assert_eq!(snap.items[0].online, false);
        assert_eq!(snap.items[0].circuit, "open");
    }

    #[test]
    fn sticky_routing_is_deterministic() {
        let routing = RoutingSettings {
            strategy: "sticky".into(),
            sticky_key: "sub_id".into(),
            ..RoutingSettings::default()
        };
        let pool = pool(
            vec![
                backend(1, "a", "http://a:25500", 1),
                backend(2, "b", "http://b:25500", 1),
                backend(3, "c", "http://c:25500", 1),
            ],
            routing,
        );
        let ctx = SelectionContext {
            client_ip: "10.0.0.1".into(),
            sub_id: Some("token-abc".into()),
            sticky_url: "https://airport.example/sub".into(),
            demand: RouteDemand::default(),
        };
        let first = pool.pick_next(&ctx, &[]).unwrap().backend().id;
        let first_lease = pool.pick_next(&ctx, &[]).unwrap().backend().id;
        assert_eq!(first, first_lease);
        drop(pool);
    }

    #[test]
    fn canary_routing_targets_canary_backend() {
        let routing = RoutingSettings {
            canary_backend_id: Some(2),
            canary_percent: 100,
            ..RoutingSettings::default()
        };
        let pool = pool(
            vec![
                backend(1, "a", "http://a:25500", 1),
                backend(2, "b", "http://b:25500", 1),
            ],
            routing,
        );
        let ctx = SelectionContext {
            client_ip: "10.0.0.1".into(),
            sub_id: Some("token-abc".into()),
            sticky_url: String::new(),
            demand: RouteDemand::default(),
        };
        let lease = pool.pick_next(&ctx, &[]).unwrap();
        assert_eq!(lease.backend().id, 2);
    }

    #[test]
    fn drain_backend_is_skipped() {
        let pool = pool(
            vec![
                {
                    let mut b = backend(1, "a", "http://a:25500", 1);
                    b.drain = true;
                    b
                },
                backend(2, "b", "http://b:25500", 1),
            ],
            RoutingSettings::default(),
        );
        let ctx = SelectionContext::default();
        for _ in 0..5 {
            let lease = pool.pick_next(&ctx, &[]).unwrap();
            assert_eq!(lease.backend().id, 2);
            lease.finish_success(1);
        }
    }
}
