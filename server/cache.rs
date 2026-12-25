use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use tokio::sync::watch;

use crate::db::now_ms;
use crate::models::{AttemptRecord, CacheStats, SubscriptionUserInfo};
use crate::parser::ResponseKind;

/// 响应缓存总内存硬上限，避免按条目数配置时缓存体量无限增长。
const MAX_CACHE_TOTAL_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CachedResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

/// 响应分类与展示元数据：在写入缓存或构造并发结果时计算一次，
/// 后续缓存命中、等待者复用与日志记录直接共享，避免重复解析大响应体。
#[derive(Debug)]
pub struct ResponseMeta {
    pub response_kind: ResponseKind,
    pub node_count: Option<u32>,
    pub userinfo: Option<SubscriptionUserInfo>,
    pub error_sample: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CachedHit {
    pub response: Arc<CachedResponse>,
    pub meta: Arc<ResponseMeta>,
}

#[derive(Debug, Clone)]
pub struct FlightResult {
    pub response: Arc<CachedResponse>,
    pub meta: Arc<ResponseMeta>,
    pub used_stale: bool,
    pub backend_id: Option<i64>,
    pub backend_name: Option<String>,
    pub attempts: Vec<AttemptRecord>,
    pub upstream_status: Option<u16>,
    pub error_message: Option<String>,
}

impl FlightResult {
    pub fn attempt_count(&self) -> i64 {
        self.attempts.len() as i64
    }
    pub fn failover(&self) -> bool {
        self.attempts.len() > 1
    }
}

pub struct FlightLeader {
    cache: Arc<ResponseCache>,
    key: String,
    tx: watch::Sender<Option<Arc<FlightResult>>>,
}

impl FlightLeader {
    pub fn complete(mut self, result: Arc<FlightResult>) {
        let _ = self.tx.send(Some(Arc::clone(&result)));
        self.remove_from_map();
        // Keep tx alive until after map removal; Drop will skip removal flag.
        self.key.clear();
    }

    fn remove_from_map(&self) {
        if self.key.is_empty() {
            return;
        }
        if let Ok(mut flights) = self.cache.flights.lock() {
            flights.remove(&self.key);
        }
    }
}

impl Drop for FlightLeader {
    fn drop(&mut self) {
        // If the leader was cancelled before completing, remove the flight entry so
        // waiters wake up (watch channel closes) and can retry/take over.
        self.remove_from_map();
    }
}

pub enum FlightRole {
    Leader(FlightLeader),
    Waiter(watch::Receiver<Option<Arc<FlightResult>>>),
}

struct CacheInner {
    entries: HashMap<String, CacheEntry>,
    order: BTreeMap<(i64, u64), String>,
    next_order_seq: u64,
    total_bytes: usize,
    hits: u64,
    misses: u64,
    coalesced: u64,
    stale_hits: u64,
    evictions: u64,
}

struct CacheEntry {
    response: Arc<CachedResponse>,
    meta: Arc<ResponseMeta>,
    created_at: i64,
    expires_at: i64,
    order_seq: u64,
}

pub struct ResponseCache {
    inner: Mutex<CacheInner>,
    flights: Mutex<HashMap<String, watch::Receiver<Option<Arc<FlightResult>>>>>,
}

impl Default for ResponseCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ResponseCache {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(CacheInner {
                entries: HashMap::new(),
                order: BTreeMap::new(),
                next_order_seq: 0,
                total_bytes: 0,
                hits: 0,
                misses: 0,
                coalesced: 0,
                stale_hits: 0,
                evictions: 0,
            }),
            flights: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_fresh(&self, key: &str) -> Option<CachedHit> {
        let now = now_ms();
        let mut inner = self.inner.lock().ok()?;
        let now_hit = inner
            .entries
            .get(key)
            .filter(|e| e.expires_at > now)
            .map(|e| CachedHit {
                response: Arc::clone(&e.response),
                meta: Arc::clone(&e.meta),
            });
        if now_hit.is_some() {
            inner.hits += 1;
        }
        now_hit
    }

    /// Returns a previously cached response even if its TTL has expired, as long as
    /// it is not older than `max_age_ms`. Used for stale-if-error degradation.
    pub fn get_stale(&self, key: &str, max_age_ms: i64) -> Option<CachedHit> {
        let now = now_ms();
        let inner = self.inner.lock().ok()?;
        let entry = inner.entries.get(key)?;
        if now - entry.created_at <= max_age_ms {
            Some(CachedHit {
                response: Arc::clone(&entry.response),
                meta: Arc::clone(&entry.meta),
            })
        } else {
            None
        }
    }

    pub fn note_miss(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.misses += 1;
        }
    }

    pub fn note_coalesced(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.coalesced += 1;
        }
    }

    pub fn note_stale_hit(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.stale_hits += 1;
        }
    }

    pub fn insert(
        &self,
        key: String,
        response: Arc<CachedResponse>,
        meta: Arc<ResponseMeta>,
        ttl_sec: u64,
        max_entries: u32,
    ) {
        let now = now_ms();
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let max_entries = max_entries.max(1) as usize;
        let body_len = response.body.len();
        if body_len > MAX_CACHE_TOTAL_BYTES {
            return;
        }
        if let Some(existing) = inner.entries.remove(&key) {
            inner.total_bytes = inner
                .total_bytes
                .saturating_sub(existing.response.body.len());
            inner.order.remove(&(existing.created_at, existing.order_seq));
        }
        while !inner.entries.is_empty()
            && (inner.entries.len() >= max_entries
                || inner.total_bytes.saturating_add(body_len) > MAX_CACHE_TOTAL_BYTES)
        {
            let Some((_, oldest_key)) = inner.order.pop_first() else {
                break;
            };
            if let Some(removed) = inner.entries.remove(&oldest_key) {
                inner.total_bytes = inner
                    .total_bytes
                    .saturating_sub(removed.response.body.len());
                inner.evictions += 1;
            }
        }
        inner.total_bytes = inner.total_bytes.saturating_add(body_len);
        inner.next_order_seq = inner.next_order_seq.wrapping_add(1);
        let order_seq = inner.next_order_seq;
        inner.order.insert((now, order_seq), key.clone());
        inner.entries.insert(
            key,
            CacheEntry {
                response,
                meta,
                created_at: now,
                expires_at: now + (ttl_sec.max(1) as i64 * 1000),
                order_seq,
            },
        );
    }

    pub fn purge(&self) -> usize {
        match self.inner.lock() {
            Ok(mut inner) => {
                let n = inner.entries.len();
                inner.entries.clear();
                inner.order.clear();
                inner.total_bytes = 0;
                n
            }
            Err(_) => 0,
        }
    }

    pub fn stats(&self, enabled: bool, max_entries: u32) -> CacheStats {
        let inner = self.inner.lock().ok();
        match inner {
            Some(i) => CacheStats {
                enabled,
                entries: i.entries.len(),
                max_entries,
                hits: i.hits,
                misses: i.misses,
                coalesced: i.coalesced,
                stale_hits: i.stale_hits,
                evictions: i.evictions,
            },
            None => CacheStats {
                enabled,
                entries: 0,
                max_entries,
                hits: 0,
                misses: 0,
                coalesced: 0,
                stale_hits: 0,
                evictions: 0,
            },
        }
    }

    /// Single-flight gate: the first caller for a key becomes the leader, concurrent
    /// callers receive a watch receiver that resolves when the leader completes.
    pub fn begin_flight(self: &Arc<Self>, key: &str) -> FlightRole {
        let mut flights = match self.flights.lock() {
            Ok(g) => g,
            Err(_) => return FlightRole::Waiter(watch::channel(None).1),
        };
        if let Some(rx) = flights.get(key) {
            return FlightRole::Waiter(rx.clone());
        }
        let (tx, rx) = watch::channel(None);
        flights.insert(key.to_string(), rx);
        FlightRole::Leader(FlightLeader {
            cache: Arc::clone(self),
            key: key.to_string(),
            tx,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ResponseKind;

    fn response(size: usize) -> Arc<CachedResponse> {
        Arc::new(CachedResponse {
            status: 200,
            headers: Vec::new(),
            body: Bytes::from(vec![b'x'; size]),
        })
    }

    fn meta() -> Arc<ResponseMeta> {
        Arc::new(ResponseMeta {
            response_kind: ResponseKind::Other,
            node_count: None,
            userinfo: None,
            error_sample: None,
        })
    }

    #[test]
    fn evicts_oldest_entry_in_constant_order_when_at_capacity() {
        let cache = ResponseCache::new();
        cache.insert("a".into(), response(4), meta(), 60, 2);
        cache.insert("b".into(), response(4), meta(), 60, 2);
        cache.insert("c".into(), response(4), meta(), 60, 2);
        assert!(cache.get_fresh("a").is_none());
        assert!(cache.get_fresh("b").is_some());
        assert!(cache.get_fresh("c").is_some());
        let stats = cache.stats(true, 2);
        assert_eq!(stats.entries, 2);
        assert_eq!(stats.evictions, 1);

        // Replacing an existing key removes its old order slot without evicting
        // the other entry or leaking stale ordering metadata.
        cache.insert("b".into(), response(4), meta(), 60, 2);
        assert!(cache.get_fresh("b").is_some());
        assert!(cache.get_fresh("c").is_some());
        assert_eq!(cache.stats(true, 2).entries, 2);
        cache.insert("d".into(), response(4), meta(), 60, 2);
        assert!(cache.get_fresh("c").is_none());
        assert!(cache.get_fresh("b").is_some());
        assert!(cache.get_fresh("d").is_some());
        cache.purge();
        assert_eq!(cache.stats(true, 2).entries, 0);
        assert!(cache.inner.lock().unwrap().order.is_empty());
    }
}
