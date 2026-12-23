use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};

use bytes::Bytes;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};

use std::sync::Arc;

use crate::alert::AlertEvent;
use crate::cache::ResponseMeta;
use crate::app::AppState;
use crate::db::{GuardDatabase, NewSnapshotNode, NewSubscriptionSnapshot};
use crate::models::{SnapshotNodeChange, SubscriptionNodeRecord};
use crate::nodes::parse_subscription_nodes;
use crate::parser::ParsedSubRequest;
use crate::upstream::{decrypt_bytes, encrypt_bytes};

/// 单个订阅响应原文的最大保存大小；超过后跳过快照但日志仍正常记录。
pub const MAX_SNAPSHOT_BODY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
struct SnapshotJob {
    body: Bytes,
    response_meta: Option<Arc<ResponseMeta>>,
    content_type: String,
    status_code: u16,
    backend_id: Option<i64>,
    backend_name: Option<String>,
    log_id: Option<i64>,
    ts: i64,
    sub_ids: Vec<String>,
    sub_domains: Vec<String>,
    sub_urls: Vec<String>,
    config_url: String,
    target: String,
}

fn sha256_hex_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn snapshot_identity(job: &SnapshotJob) -> (String, String, String) {
    let sub_ids: Vec<String> = job
        .sub_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    let primary = sub_ids.first().cloned().unwrap_or_default();
    let sub_key = if !primary.is_empty() {
        primary.clone()
    } else {
        let basis = job
            .sub_urls
            .iter()
            .map(|value| value.trim())
            .find(|value| !value.is_empty())
            .or_else(|| {
                let trimmed = job.config_url.trim();
                (!trimmed.is_empty()).then_some(trimmed)
            })
            .unwrap_or("");
        if basis.is_empty() {
            "unknown".to_string()
        } else {
            format!("url:{}", &sha256_hex_bytes(basis.as_bytes())[..16])
        }
    };
    let sub_domain = job.sub_domains.first().cloned().unwrap_or_default();
    (sub_key, primary, sub_domain)
}

fn gzip_compress(raw: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(raw)?;
    encoder.finish()
}

fn gzip_decompress(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = GzDecoder::new(raw);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|error| format!("快照解压失败：{error}"))?;
    Ok(out)
}

fn encode_snapshot_body(body: &[u8], secret: Option<&str>) -> (Vec<u8>, String) {
    let (payload, compressed) = match gzip_compress(body) {
        Ok(compressed) if compressed.len() < body.len() => (compressed, true),
        _ => (body.to_vec(), false),
    };
    let (stored, encrypted) = encrypt_bytes(&payload, secret);
    let encoding = match (compressed, encrypted) {
        (true, true) => "gzip+aesgcm",
        (true, false) => "gzip",
        (false, true) => "raw+aesgcm",
        (false, false) => "raw",
    };
    (stored, encoding.to_string())
}

/// 还原快照原文；如果快照使用 AES-GCM 加密但密钥缺失或错误，返回可读错误。
pub fn decode_snapshot_body(
    stored: &[u8],
    encoding: &str,
    secret: Option<&str>,
) -> Result<Vec<u8>, String> {
    let encrypted = encoding.ends_with("+aesgcm");
    let compressed = encoding.starts_with("gzip");
    let raw = if encrypted {
        decrypt_bytes(stored, secret).ok_or_else(|| {
            if secret.filter(|s| !s.is_empty()).is_none() {
                "快照已使用 SUBGATE_SECRET_KEY 加密，当前未配置该密钥，无法解密".to_string()
            } else {
                "快照解密失败：SUBGATE_SECRET_KEY 可能已变更".to_string()
            }
        })?
    } else {
        stored.to_vec()
    };
    if compressed {
        gzip_decompress(&raw)
    } else {
        Ok(raw)
    }
}

fn capture_blocking(
    db: &GuardDatabase,
    secret: Option<&str>,
    job: SnapshotJob,
) -> Result<Option<AlertEvent>, String> {
    let (sub_key, sub_id, sub_domain) = snapshot_identity(&job);
    let sha256 = match job.response_meta.as_deref() {
        Some(meta) => meta
            .sha256
            .get_or_init(|| sha256_hex_bytes(&job.body))
            .clone(),
        None => sha256_hex_bytes(&job.body),
    };
    let created_at = job.ts.max(1);
    if db
        .touch_snapshot_by_hash(
            &sub_key,
            &sha256,
            created_at,
            job.log_id,
            job.backend_id,
            job.backend_name.as_deref(),
        )
        .map_err(|error| error.to_string())?
    {
        return Ok(None);
    }
    let content_type = job
        .content_type
        .trim()
        .chars()
        .take(200)
        .collect::<String>();
    let parsed = parse_subscription_nodes(
        &job.body,
        if content_type.is_empty() {
            None
        } else {
            Some(content_type.as_str())
        },
    );
    let node_count = parsed.nodes.len() as i64;
    let target = job.target.trim().chars().take(64).collect::<String>();
    let previous_detail = db
        .latest_snapshot_for_target(&sub_key, &target)
        .ok()
        .flatten()
        .and_then(|summary| db.get_snapshot_detail(summary.id).ok().flatten());
    let current_nodes: Vec<SubscriptionNodeRecord> = if previous_detail.is_some() {
        parsed
            .nodes
            .iter()
            .map(|node| SubscriptionNodeRecord {
                name: node.name.clone(),
                protocol: node.protocol.clone(),
                server: node.server.clone(),
                port: node.port,
                detail: serde_json::from_str(&node.detail_json)
                    .unwrap_or_else(|_| serde_json::Value::String(node.detail_json.clone())),
            })
            .collect()
    } else {
        Vec::new()
    };
    let nodes: Vec<NewSnapshotNode> = parsed
        .nodes
        .into_iter()
        .map(|node| NewSnapshotNode {
            name: node.name,
            protocol: node.protocol,
            server: node.server,
            port: node.port,
            detail_json: node.detail_json,
        })
        .collect();
    let (stored_body, encoding) = encode_snapshot_body(&job.body, secret);
    let original_bytes = job.body.len() as i64;
    let stored_bytes = stored_body.len() as i64;
    let snapshot = NewSubscriptionSnapshot {
        sub_key,
        sub_id,
        sub_ids: job.sub_ids,
        sub_domain,
        target,
        content_type,
        status_code: job.status_code,
        backend_id: job.backend_id,
        backend_name: job.backend_name,
        log_id: job.log_id,
        sha256,
        original_bytes,
        stored_bytes,
        encoding,
        body: stored_body,
        node_count,
        parse_status: parsed.status,
        parser_error: parsed.error,
        parser_format: parsed.format,
        created_at,
        last_seen_at: created_at,
        nodes,
    };
    let label = if !snapshot.sub_id.trim().is_empty() {
        crate::alert::mask_subscription_label(snapshot.sub_id.trim())
    } else {
        snapshot.sub_key.chars().take(24).collect::<String>()
    };
    let alert_key = format!(
        "snapshot-change-{}",
        &sha256_hex_bytes(snapshot.sub_key.as_bytes())[..12]
    );
    let inserted = db
        .insert_snapshot_or_touch(snapshot)
        .map_err(|error| error.to_string())?;
    if !inserted {
        return Ok(None);
    }
    let Some(previous) = previous_detail else {
        return Ok(None);
    };
    let (added, removed, changed, _) = diff_snapshot_nodes(&previous.nodes, &current_nodes);
    if added.is_empty() && removed.is_empty() && changed.is_empty() {
        return Ok(None);
    }
    let mut message = format!(
        "订阅 {} 节点发生变化：新增 {}、移除 {}、变更 {}（当前 {} 个节点）",
        label,
        added.len(),
        removed.len(),
        changed.len(),
        node_count
    );
    if let Some(node) = added.first() {
        message.push_str(&format!("；新增示例：{}", node.name));
    }
    if let Some(node) = removed.first() {
        message.push_str(&format!("；移除示例：{}", node.name));
    }
    if let Some(change) = changed.first() {
        let field_labels = change
            .fields
            .iter()
            .map(|field| match field.as_str() {
                "name" => "名称",
                "protocol" => "协议",
                "server" => "服务器",
                "port" => "端口",
                "config" => "配置",
                other => other,
            })
            .collect::<Vec<_>>()
            .join("/");
        message.push_str(&format!("；变更示例：{}（{}）", change.name, field_labels));
    }
    Ok(Some(AlertEvent {
        key: alert_key,
        level: "warn".into(),
        title: "订阅节点发生变化".into(),
        message,
    }))
}

/// 将订阅响应快照加入后台阻塞任务；失败不影响请求本身。
#[allow(clippy::too_many_arguments)]
pub fn enqueue_snapshot_capture(
    state: &AppState,
    parsed: &ParsedSubRequest,
    log_id: Option<i64>,
    status_code: u16,
    backend_id: Option<i64>,
    backend_name: Option<&str>,
    content_type: Option<&str>,
    body: Bytes,
    ts: i64,
    response_meta: Option<Arc<ResponseMeta>>,
) {
    if !state.get_settings().snapshot_enabled {
        return;
    }
    if body.is_empty() || body.len() > MAX_SNAPSHOT_BODY_BYTES {
        return;
    }
    let job = SnapshotJob {
        body,
        response_meta,
        content_type: content_type.unwrap_or("").to_string(),
        status_code,
        backend_id,
        backend_name: backend_name.map(str::to_string),
        log_id,
        ts,
        sub_ids: parsed.sub_ids.clone(),
        sub_domains: parsed.sub_domains.clone(),
        sub_urls: parsed.sub_urls.clone(),
        config_url: parsed.config_url.clone(),
        target: parsed.target.clone(),
    };
    let db = state.db.clone();
    let secret = state.config.secret_key.clone();
    let alerts = state.alerts.clone();
    let run = move || match capture_blocking(db.as_ref(), secret.as_deref(), job) {
        Ok(Some(event)) => alerts.emit(event),
        Ok(None) => {}
        Err(error) => eprintln!("[subgate] snapshot capture failed: {error}"),
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn_blocking(run);
    } else {
        run();
    }
}

fn node_exact_key(node: &SubscriptionNodeRecord) -> String {
    format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        node.name,
        node.protocol,
        node.server,
        node.port.map(i64::from).unwrap_or(-1),
        node.detail
    )
}

fn find_changed_base(
    node: &SubscriptionNodeRecord,
    base: &[SubscriptionNodeRecord],
    used: &[bool],
) -> Option<usize> {
    let available = |idx: usize| !used[idx];
    // 1) 名称、协议、服务器与端口一致，仅配置参数变化。
    if let Some(idx) = (0..base.len()).find(|&idx| {
        available(idx)
            && base[idx].name == node.name
            && base[idx].protocol == node.protocol
            && base[idx].server == node.server
            && base[idx].port == node.port
    }) {
        return Some(idx);
    }
    // 2) 协议、服务器与端口一致，仅节点改名或配置变化。
    if let Some(idx) = (0..base.len()).find(|&idx| {
        available(idx)
            && base[idx].protocol == node.protocol
            && base[idx].server == node.server
            && base[idx].port == node.port
            && !node.server.is_empty()
    }) {
        return Some(idx);
    }
    // 3) 节点名称一致，服务器/端口/协议或配置发生变化。
    (0..base.len()).find(|&idx| available(idx) && base[idx].name == node.name && !node.name.is_empty())
}

fn build_node_change(before: &SubscriptionNodeRecord, after: &SubscriptionNodeRecord) -> SnapshotNodeChange {
    let mut fields = Vec::new();
    if before.name != after.name {
        fields.push("name".to_string());
    }
    if before.protocol != after.protocol {
        fields.push("protocol".to_string());
    }
    if before.server != after.server {
        fields.push("server".to_string());
    }
    if before.port != after.port {
        fields.push("port".to_string());
    }
    if before.detail != after.detail {
        fields.push("config".to_string());
    }
    SnapshotNodeChange {
        name: after.name.clone(),
        fields,
        before: before.clone(),
        after: after.clone(),
    }
}

fn take_available(deck: &mut VecDeque<usize>, used: &mut [bool]) -> Option<usize> {
    while let Some(index) = deck.pop_front() {
        if !used[index] {
            used[index] = true;
            return Some(index);
        }
    }
    None
}

/// 对比两个快照的节点列表，返回 (新增, 移除, 变更, 未变化数量)。
pub fn diff_snapshot_nodes(
    base: &[SubscriptionNodeRecord],
    current: &[SubscriptionNodeRecord],
) -> (
    Vec<SubscriptionNodeRecord>,
    Vec<SubscriptionNodeRecord>,
    Vec<SnapshotNodeChange>,
    usize,
) {
    let mut base_used = vec![false; base.len()];
    let mut exact: HashMap<String, VecDeque<usize>> = HashMap::with_capacity(base.len());
    for (index, node) in base.iter().enumerate() {
        exact
            .entry(node_exact_key(node))
            .or_default()
            .push_back(index);
    }
    let mut unmatched_current = Vec::new();
    let mut unchanged = 0usize;
    for (current_index, node) in current.iter().enumerate() {
        let key = node_exact_key(node);
        let matched = exact.get_mut(&key).is_some_and(|indices| {
            while let Some(index) = indices.pop_front() {
                if !base_used[index] {
                    base_used[index] = true;
                    return true;
                }
            }
            false
        });
        if matched {
            unchanged += 1;
        } else {
            unmatched_current.push(current_index);
        }
    }
    let mut added = Vec::new();
    let mut changed = Vec::new();
    if !unmatched_current.is_empty() {
        if unmatched_current.len().saturating_mul(base.len()) <= 4096 {
            for current_index in unmatched_current {
                let node = &current[current_index];
                if let Some(base_index) = find_changed_base(node, base, &base_used) {
                    base_used[base_index] = true;
                    changed.push(build_node_change(&base[base_index], node));
                } else {
                    added.push(node.clone());
                }
            }
        } else {
            type NodeKey = (String, String, String, Option<u16>);
            type EndpointKey = (String, String, Option<u16>);
            let mut by_identity: HashMap<NodeKey, VecDeque<usize>> =
                HashMap::with_capacity(base.len());
            let mut by_endpoint: HashMap<EndpointKey, VecDeque<usize>> =
                HashMap::with_capacity(base.len());
            let mut by_name: HashMap<String, VecDeque<usize>> =
                HashMap::with_capacity(base.len());
            for (index, node) in base.iter().enumerate() {
                if base_used[index] {
                    continue;
                }
                by_identity
                    .entry((
                        node.name.clone(),
                        node.protocol.clone(),
                        node.server.clone(),
                        node.port,
                    ))
                    .or_default()
                    .push_back(index);
                by_endpoint
                    .entry((node.protocol.clone(), node.server.clone(), node.port))
                    .or_default()
                    .push_back(index);
                if !node.name.is_empty() {
                    by_name
                        .entry(node.name.clone())
                        .or_default()
                        .push_back(index);
                }
            }
            for current_index in unmatched_current {
                let node = &current[current_index];
                let picked = by_identity
                    .get_mut(&(
                        node.name.clone(),
                        node.protocol.clone(),
                        node.server.clone(),
                        node.port,
                    ))
                    .and_then(|deck| take_available(deck, &mut base_used))
                    .or_else(|| {
                        if node.server.is_empty() {
                            return None;
                        }
                        by_endpoint
                            .get_mut(&(node.protocol.clone(), node.server.clone(), node.port))
                            .and_then(|deck| take_available(deck, &mut base_used))
                    })
                    .or_else(|| {
                        if node.name.is_empty() {
                            return None;
                        }
                        by_name
                            .get_mut(&node.name)
                            .and_then(|deck| take_available(deck, &mut base_used))
                    });
                if let Some(base_index) = picked {
                    changed.push(build_node_change(&base[base_index], node));
                } else {
                    added.push(node.clone());
                }
            }
        }
    }
    let removed = base
        .iter()
        .enumerate()
        .filter(|(index, _)| !base_used[*index])
        .map(|(_, node)| node.clone())
        .collect();
    (added, removed, changed, unchanged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_subscription_request;

    fn sample_clash_body() -> Vec<u8> {
        let mut body = String::from("proxies:\n");
        for index in 0..12 {
            body.push_str(&format!(
                "  - name: \"Node {index}\"\n    type: vmess\n    server: node{index}.example.com\n    port: 443\n    uuid: 00000000-0000-0000-0000-000000000000\n"
            ));
        }
        body.into_bytes()
    }

    fn sample_job(body: Vec<u8>) -> SnapshotJob {
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fsub.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dtok_alpha123",
        );
        SnapshotJob {
            body: body.into(),
            response_meta: None,
            content_type: "text/yaml".into(),
            status_code: 200,
            backend_id: Some(1),
            backend_name: Some("默认后端".into()),
            log_id: Some(42),
            ts: 1_800_000_000_000,
            sub_ids: parsed.sub_ids,
            sub_domains: parsed.sub_domains,
            sub_urls: parsed.sub_urls,
            config_url: parsed.config_url,
            target: parsed.target,
        }
    }

    #[test]
    fn snapshot_roundtrip_compress_encrypt_and_dedupe() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let body = sample_clash_body();
        let job = sample_job(body.clone());
        capture_blocking(&db, Some("unit-secret"), job).unwrap();

        let list = db.list_recent_snapshots(10).unwrap();
        assert_eq!(list.len(), 1);
        let summary = &list[0];
        assert_eq!(summary.node_count, 12);
        assert_eq!(summary.parse_status, "ok");
        assert_eq!(summary.parser_format, "clash");
        assert_eq!(summary.original_bytes as usize, body.len());
        assert!(summary.encoding.ends_with("+aesgcm"));
        assert_eq!(summary.sub_ids.len(), 1);

        let detail = db.get_snapshot_detail(summary.id).unwrap().unwrap();
        assert_eq!(detail.nodes.len(), 12);
        assert_eq!(detail.nodes[0].name, "Node 0");
        assert_eq!(detail.nodes[0].protocol, "vmess");
        assert_eq!(detail.nodes[0].server, "node0.example.com");
        assert_eq!(detail.nodes[0].port, Some(443));
        assert_eq!(
            detail.nodes[0].detail["uuid"],
            "00000000-0000-0000-0000-000000000000"
        );

        let stored = db.get_snapshot_body(summary.id).unwrap().unwrap();
        let decoded = decode_snapshot_body(&stored.body, &stored.encoding, Some("unit-secret")).unwrap();
        assert_eq!(decoded, body);
        assert!(decode_snapshot_body(&stored.body, &stored.encoding, Some("wrong-secret")).is_err());
        let missing = decode_snapshot_body(&stored.body, &stored.encoding, None).unwrap_err();
        assert!(missing.contains("SUBGATE_SECRET_KEY"));

        // 相同内容再次捕获时只更新 last_seen / seen_count，不重复插入节点。
        let mut repeated = sample_job(body.clone());
        repeated.ts += 5_000;
        repeated.log_id = Some(43);
        capture_blocking(&db, Some("unit-secret"), repeated).unwrap();
        let list = db.list_recent_snapshots(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].seen_count, 2);
        assert_eq!(list[0].last_seen_at, 1_800_000_005_000);
        assert_eq!(list[0].log_id, Some(43));
        assert_eq!(db.get_snapshot_detail(summary.id).unwrap().unwrap().nodes.len(), 12);
    }

    #[test]
    fn snapshot_plain_and_base64_support_without_secret() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let body = sample_clash_body();
        capture_blocking(&db, None, sample_job(body.clone())).unwrap();
        let list = db.list_recent_snapshots(10).unwrap();
        let stored = db.get_snapshot_body(list[0].id).unwrap().unwrap();
        assert!(stored.encoding == "gzip" || stored.encoding == "raw");
        let decoded = decode_snapshot_body(&stored.body, &stored.encoding, None).unwrap();
        assert_eq!(decoded, body);
        assert_eq!(gzip_decompress(&gzip_compress(&body).unwrap()).unwrap(), body);
    }

    #[test]
    fn prune_snapshots_applies_age_count_and_size_caps() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let base_ts = crate::db::now_ms() - 100 * 86_400_000;
        for index in 0..6 {
            let mut body = sample_clash_body();
            body.extend_from_slice(format!("# version {index}\n").as_bytes());
            let mut job = sample_job(body);
            job.ts = base_ts + index * 10_000;
            capture_blocking(&db, None, job).unwrap();
        }
        assert_eq!(db.list_recent_snapshots(20).unwrap().len(), 6);
        let deleted = db.prune_snapshots(3650, 4, 1_000_000_000).unwrap();
        assert_eq!(deleted, 2);
        assert_eq!(db.list_recent_snapshots(20).unwrap().len(), 4);
        let deleted = db.prune_snapshots(3650, 100, 1).unwrap();
        assert_eq!(deleted, 3);
        let remaining = db.list_recent_snapshots(20).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(db.get_snapshot_detail(remaining[0].id).unwrap().unwrap().nodes.len(), 12);
        // 超过保留天数（last_seen_at 早于 cutoff）的快照被清理。
        let deleted = db.prune_snapshots(1, 100, 1_000_000_000).unwrap();
        assert_eq!(deleted, 1);
        assert!(db.list_recent_snapshots(20).unwrap().is_empty());
        assert_eq!(db.get_table_stats().iter().find(|t| t.key == "subscription_nodes").unwrap().rows, 0);
    }

    #[test]
    fn snapshot_diff_classifies_added_removed_and_changed_nodes() {
        let node = |name: &str, protocol: &str, server: &str, port: u16, detail: serde_json::Value| {
            SubscriptionNodeRecord {
                name: name.into(),
                protocol: protocol.into(),
                server: server.into(),
                port: Some(port),
                detail,
            }
        };
        let base = vec![
            node("A", "vmess", "a.example", 443, serde_json::json!({"uuid": "a"})),
            node("B", "trojan", "b.example", 443, serde_json::json!({"password": "b"})),
            node("C", "ss", "c.example", 8388, serde_json::json!({"cipher": "c"})),
            node("D", "vless", "d.example", 443, serde_json::json!({"uuid": "d"})),
            node("E", "ss", "e.example", 1000, serde_json::json!({"cipher": "e"})),
        ];
        let current = vec![
            node("A", "vmess", "a.example", 443, serde_json::json!({"uuid": "a"})),
            node("B", "trojan", "b.example", 8443, serde_json::json!({"password": "b"})),
            node("D-new", "vless", "d.example", 443, serde_json::json!({"uuid": "d"})),
            node("E", "ss", "e.example", 1000, serde_json::json!({"cipher": "f"})),
            node("F", "vmess", "f.example", 443, serde_json::json!({"uuid": "f"})),
        ];
        let (added, removed, changed, unchanged) = diff_snapshot_nodes(&base, &current);
        assert_eq!(unchanged, 1);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].name, "F");
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].name, "C");
        assert_eq!(changed.len(), 3);
        let by_name: std::collections::HashMap<_, _> =
            changed.iter().map(|change| (change.name.as_str(), change)).collect();
        assert_eq!(by_name["B"].fields, vec!["port"]);
        assert_eq!(by_name["D-new"].fields, vec!["name"]);
        assert_eq!(by_name["E"].fields, vec!["config"]);
        assert_eq!(by_name["D-new"].before.name, "D");
        assert!(diff_snapshot_nodes(&current, &current).2.is_empty());
    }

    #[test]
    fn snapshot_diff_large_indexed_matching_keeps_priority_and_counts() {
        let node = |name: &str, protocol: &str, server: &str, port: u16, detail: serde_json::Value| {
            SubscriptionNodeRecord {
                name: name.into(),
                protocol: protocol.into(),
                server: server.into(),
                port: Some(port),
                detail,
            }
        };
        let base: Vec<_> = (0..120)
            .map(|index| {
                node(
                    &format!("N{index}"),
                    "vmess",
                    &format!("s{index}.example"),
                    443,
                    serde_json::json!({"uuid": format!("u{index}")}),
                )
            })
            .collect();
        let mut current = Vec::new();
        for index in 0..120 {
            if index % 12 == 0 {
                continue; // 10 removed
            }
            let mut detail = serde_json::json!({"uuid": format!("u{index}")});
            let mut name = format!("N{index}");
            if index % 10 == 1 {
                name = format!("N{index}-renamed"); // 12 renamed
            }
            if index % 11 == 2 {
                detail = serde_json::json!({"uuid": format!("changed-{index}")}); // changed detail
            }
            current.push(node(&name, "vmess", &format!("s{index}.example"), 443, detail));
        }
        for index in 0..15 {
            current.push(node(
                &format!("new-{index}"),
                "trojan",
                &format!("new{index}.example"),
                8443,
                serde_json::json!({"password": "x"}),
            ));
        }
        let (added, removed, changed, unchanged) = diff_snapshot_nodes(&base, &current);
        assert_eq!(removed.len(), 10);
        assert_eq!(added.len(), 15);
        assert_eq!(unchanged, 89);
        assert_eq!(changed.len(), 21);
        // 名称一致但配置变化优先归为“配置”变更
        assert!(changed.iter().any(|change| change.fields == vec!["config"]));
        // 仍复用旧位置、仅改名的节点归为“名称”变更
        assert!(changed.iter().any(|change| change.fields == vec!["name"]));
    }

    #[test]
    fn snapshot_change_emits_alert_event_for_new_version() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let body_v1 = sample_clash_body();
        let first = capture_blocking(&db, None, sample_job(body_v1.clone())).unwrap();
        assert!(first.is_none(), "首个快照没有历史版本，不应触发告警");

        let text = String::from_utf8(body_v1.clone())
            .unwrap()
            .replace("node0.example.com", "node0-new.example.com")
            .replace("\"Node 1\"", "\"Node 1-new\"");
        let mut job_v2 = sample_job(text.into_bytes());
        job_v2.ts += 1_000;
        let event = capture_blocking(&db, None, job_v2.clone())
            .unwrap()
            .expect("节点变化应产生告警事件");
        assert_eq!(event.level, "warn");
        assert_eq!(event.title, "订阅节点发生变化");
        assert!(event.key.starts_with("snapshot-change-"), "{}", event.key);
        assert!(!event.key.contains("tok_alpha123"), "告警去重键不应包含订阅凭据");
        assert!(event.message.contains("变更 2"), "{}", event.message);
        assert!(event.message.contains("新增 0、移除 0"), "{}", event.message);

        // 相同响应重复到达只更新去重计数，不应再次告警。
        let repeated = capture_blocking(&db, None, job_v2).unwrap();
        assert!(repeated.is_none());
    }
}
