//! 订阅地址的落库加密（AES-256-GCM）。
//!
//! 设计约束：
//! - 密钥首次启动自动生成，保存在数据库同目录的 \`db.key\`（Unix 下权限 0600），需要自行备份；
//!   丢失后已加密字段不可恢复，相关记录会读出空值。
//! - 密文格式 \`enc:v1:<hex(nonce)>:<hex(ciphertext)>\`，与后端 Token 的加密格式一致；
//!   不带该前缀的值视为历史明文，读取时原样返回，便于分批迁移。
//! - 只加密订阅地址类字段（请求地址、配置地址、订阅链接、短链目标、聚合源地址），
//!   不改变网关转换流程；后台是否展示明文由 Star 门禁在接口层决定。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use rand::Rng;
use sha2::{Digest, Sha256};

const ENC_PREFIX: &str = "enc:v1:";
const KEY_FILE: &str = "db.key";
const NONCE_LEN: usize = 12;

/// 未通过 Star 验证时的旧占位地址（保留用于向后兼容检测）。
#[allow(dead_code)]
pub const HIDDEN_URL: &str = "https://hidden.invalid/star-required";

/// 打码占位符：用于保留域名并隐藏敏感路径段或参数值。
pub const MASK_BULLET: &str = "•••";

/// 打码订阅 ID（如 `f400c54473c8beec7f01289f70307269` -> `f4•••69`）。
pub fn mask_sub_id(raw: &str) -> String {
    mask_secret_value(raw)
}

/// 打码订阅统计聚合键（`id:<sub_id>` 或 `addr:<url_or_domain>`）。
pub fn mask_subscription_key(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("id:") {
        return format!("id:{}", mask_sub_id(rest));
    }
    if let Some(rest) = raw.strip_prefix("addr:") {
        if rest.starts_with("http://") || rest.starts_with("https://") || rest.starts_with('/') {
            return format!("addr:{}", mask_url(rest));
        }
        return raw.to_string();
    }
    raw.to_string()
}

/// 判断字符串是否已经过结构化打码（避免编辑/提交时把打码值覆盖回数据库）。
pub fn is_masked_url(value: &str) -> bool {
    value.contains(MASK_BULLET)
}

fn is_plain_domain(token: &str) -> bool {
    if !token.contains('.')
        || token.contains('/')
        || token.contains('?')
        || token.contains('#')
        || token.contains('@')
        || token.contains('_')
    {
        return false;
    }
    token.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn mask_reason_token(token: &str) -> String {
    if token.is_empty() || is_masked_url(token) {
        return token.to_string();
    }
    if token.starts_with("http://") || token.starts_with("https://") || token.starts_with('/') {
        return mask_url(token);
    }
    if is_plain_domain(token) {
        return token.to_string();
    }
    mask_sub_id(token)
}

fn mask_inline_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let next_http = rest.find("http://");
        let next_https = rest.find("https://");
        let start = match (next_http, next_https) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };
        out.push_str(&rest[..start]);
        let url_part = &rest[start..];
        let raw_end = url_part
            .find(|ch: char| ch.is_whitespace())
            .unwrap_or(url_part.len());
        let candidate = &url_part[..raw_end];
        let trimmed = candidate.trim_end_matches([')', '）', '」', '】', '，', '、', '。', ',', ';', '"', '\'']);
        let trailing = &candidate[trimmed.len()..];
        if is_masked_url(trimmed) {
            out.push_str(trimmed);
        } else {
            out.push_str(&mask_url(trimmed));
        }
        out.push_str(trailing);
        rest = &url_part[raw_end..];
    }
    out
}

fn mask_insight_reason_prefix(text: &str) -> String {
    const ZH_PREFIX: &str = "来自订阅统计";
    const EN_PREFIX: &str = "From subscription insights";

    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let zh_pos = rest.find(ZH_PREFIX).map(|idx| (idx, ZH_PREFIX.len()));
        let en_pos = rest
            .char_indices()
            .find(|(idx, _)| {
                let slice = &rest[*idx..];
                slice.len() >= EN_PREFIX.len()
                    && slice.is_char_boundary(EN_PREFIX.len())
                    && slice[..EN_PREFIX.len()].eq_ignore_ascii_case(EN_PREFIX)
            })
            .map(|(idx, _)| (idx, EN_PREFIX.len()));
        let found = match (zh_pos, en_pos) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some((pos, prefix_len)) = found else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos + prefix_len]);
        let after_prefix = &rest[pos + prefix_len..];
        let ws_end = after_prefix
            .find(|ch: char| !ch.is_whitespace())
            .unwrap_or(after_prefix.len());
        if ws_end == 0 {
            rest = after_prefix;
            continue;
        }
        out.push_str(&after_prefix[..ws_end]);
        let token_start = &after_prefix[ws_end..];
        let token_end = token_start
            .find(|ch: char| ch.is_whitespace())
            .unwrap_or(token_start.len());
        let token = &token_start[..token_end];
        out.push_str(&mask_reason_token(token));
        rest = &token_start[token_end..];
    }
    out
}

/// 打码黑名单备注中的订阅 ID 与内联订阅 URL（保留前缀与纯域名）。
pub fn mask_blacklist_reason(reason: &str) -> String {
    if reason.is_empty() {
        return String::new();
    }
    let with_insight_masked = mask_insight_reason_prefix(reason);
    mask_inline_urls(&with_insight_masked)
}

/// 按字符长度脱敏单个敏感值（token、路径 ID 等）。
pub fn mask_secret_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    match chars.len() {
        0..=4 => MASK_BULLET.to_string(),
        5..=7 => format!("{}{MASK_BULLET}{}", chars[0], chars[chars.len() - 1]),
        _ => format!(
            "{}{}{MASK_BULLET}{}{}",
            chars[0],
            chars[1],
            chars[chars.len() - 2],
            chars[chars.len() - 1]
        ),
    }
}

fn is_safe_path_segment(segment: &str) -> bool {
    matches!(
        segment.to_ascii_lowercase().as_str(),
        "api"
            | "v1"
            | "v2"
            | "v3"
            | "client"
            | "subscribe"
            | "sub"
            | "link"
            | "s"
            | "d"
            | "download"
            | "clash"
            | "singbox"
            | "getprofile"
            | "getruleset"
            | "render"
            | "convert"
            | "sub2clashr"
            | "surge2clash"
            | "qx-rewrite"
            | "qx-script"
            | "agg"
    )
}

fn is_safe_query_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "target"
            | "ver"
            | "list"
            | "emoji"
            | "udp"
            | "tfo"
            | "scv"
            | "sort"
            | "new_name"
            | "clash"
            | "mu"
            | "sub"
            | "expand"
            | "classic"
    )
}

fn decode_query_component(raw: &str) -> String {
    let replaced = raw.replace('+', " ");
    percent_encoding::percent_decode_str(&replaced)
        .decode_utf8_lossy()
        .into_owned()
}

fn mask_query_value(key: &str, raw_value: &str) -> String {
    let decoded = decode_query_component(raw_value);
    if decoded.is_empty() {
        return String::new();
    }
    let lower = key.to_ascii_lowercase();
    if lower == "url" || lower == "config" {
        return decoded
            .split('|')
            .map(|part| {
                let p = part.trim();
                if p.is_empty() {
                    String::new()
                } else {
                    mask_url(p)
                }
            })
            .collect::<Vec<_>>()
            .join("|");
    }
    if is_safe_query_key(&lower) && decoded.chars().count() <= 16 {
        return decoded;
    }
    mask_secret_value(&decoded)
}

/// 脱敏原始查询串（`request_logs.query_raw`），先 URL 解码再按参数规则打码。
pub fn mask_query_raw(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('?');
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => {
                let key = decode_query_component(k);
                let masked = mask_query_value(&key, v);
                format!("{key}={masked}")
            }
            None => mask_secret_value(&decode_query_component(pair)),
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn mask_path_segments(path: &str, has_query: bool) -> String {
    if path.is_empty() || path == "/" {
        return path.to_string();
    }
    let leading_slash = path.starts_with('/');
    let raw_segs: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    if raw_segs.is_empty() {
        return path.to_string();
    }
    let all_safe = raw_segs.iter().all(|seg| is_safe_path_segment(seg));
    let mut masked: Vec<String> = raw_segs
        .iter()
        .map(|seg| {
            let decoded = decode_query_component(seg);
            if is_safe_path_segment(&decoded) {
                decoded
            } else {
                mask_secret_value(&decoded)
            }
        })
        .collect();
    if all_safe && !has_query && let Some(last) = masked.last_mut() {
        *last = MASK_BULLET.to_string();
    }
    if leading_slash {
        format!("/{}", masked.join("/"))
    } else {
        masked.join("/")
    }
}

/// 结构化打码订阅地址：保留协议与域名，对敏感路径段与参数值打码；支持 `/sub?...` 相对路径。
pub fn mask_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed == HIDDEN_URL {
        return trimmed.to_string();
    }
    if trimmed.starts_with('/') {
        let without_frag = match trimmed.split_once('#') {
            Some((before, _)) => (before, true),
            None => (trimmed, false),
        };
        let (path, query) = match without_frag.0.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (without_frag.0, None),
        };
        let masked_path = mask_path_segments(path, query.is_some());
        let mut out = masked_path;
        if let Some(q) = query {
            let mq = mask_query_raw(q);
            if !mq.is_empty() {
                out.push('?');
                out.push_str(&mq);
            }
        }
        if without_frag.1 {
            out.push('#');
            out.push_str(MASK_BULLET);
        }
        return out;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return mask_secret_value(trimmed);
    };
    let Some(host) = parsed.host_str() else {
        return mask_secret_value(trimmed);
    };
    let mut out = format!("{}://", parsed.scheme());
    if !parsed.username().is_empty() || parsed.password().is_some() {
        out.push_str(MASK_BULLET);
        out.push('@');
    }
    out.push_str(host);
    if let Some(port) = parsed.port() {
        out.push(':');
        out.push_str(&port.to_string());
    }
    let has_query = parsed.query().is_some();
    out.push_str(&mask_path_segments(parsed.path(), has_query));
    if let Some(q) = parsed.query() {
        let mq = mask_query_raw(q);
        if !mq.is_empty() {
            out.push('?');
            out.push_str(&mq);
        }
    }
    if parsed.fragment().is_some() {
        out.push('#');
        out.push_str(MASK_BULLET);
    }
    out
}

#[derive(Clone)]
pub struct SecureStore {
    cipher: Aes256Gcm,
}

impl SecureStore {
    /// 加载或生成数据库同目录的密钥文件；内存库使用一次性随机密钥。
    pub fn load_for_db(db_path: &str) -> Result<Self, String> {
        if db_path == ":memory:" {
            return Ok(Self::ephemeral());
        }
        let key_path = Path::new(db_path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.join(KEY_FILE))
            .unwrap_or_else(|| PathBuf::from(KEY_FILE));
        let key = match fs::read_to_string(&key_path) {
            Ok(raw) => parse_key(raw.trim()).ok_or_else(|| {
                // 文件存在但内容无效时拒绝启动，避免静默覆盖或回退到弱密钥。
                format!(
                    "密钥文件 {} 内容无效（应为 64 位十六进制），请检查或从备份恢复",
                    key_path.display()
                )
            })?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                match write_new_key(&key_path) {
                    Ok(key) => {
                        eprintln!(
                            "[secure-store] 已生成数据库加密密钥 {}，请备份；丢失后订阅地址类字段不可恢复",
                            key_path.display()
                        );
                        key
                    }
                    Err(write_err) if write_err.kind() == std::io::ErrorKind::AlreadyExists => {
                        let raw = fs::read_to_string(&key_path).map_err(|read_err| {
                            format!(
                                "无法读取数据库加密密钥文件 {}：{read_err}",
                                key_path.display()
                            )
                        })?;
                        parse_key(raw.trim()).ok_or_else(|| {
                            format!(
                                "密钥文件 {} 内容无效（应为 64 位十六进制），请检查或从备份恢复",
                                key_path.display()
                            )
                        })?
                    }
                    Err(write_err) => {
                        return Err(format!(
                            "无法写入数据库加密密钥文件 {}：{write_err}",
                            key_path.display()
                        ));
                    }
                }
            }
            Err(err) => {
                return Err(format!(
                    "无法读取数据库加密密钥文件 {}：{err}",
                    key_path.display()
                ));
            }
        };
        Ok(Self {
            cipher: Aes256Gcm::new_from_slice(&key).expect("32-byte key"),
        })
    }

    /// 仅用于测试与内存库：每次进程使用一次性密钥。
    pub fn ephemeral() -> Self {
        let mut key = [0u8; 32];
        rand::rng().fill_bytes(&mut key);
        Self {
            cipher: Aes256Gcm::new_from_slice(&key).expect("32-byte key"),
        }
    }

    /// 加密单个字段；空字符串保持为空，避免噪声。
    pub fn encrypt(&self, plain: &str) -> String {
        if plain.is_empty() {
            return String::new();
        }
        if is_encrypted(plain) {
            return plain.to_string();
        }
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::try_from(&nonce_bytes[..]).expect("AES-GCM nonce must be 12 bytes");
        match self.cipher.encrypt(&nonce, plain.as_bytes()) {
            Ok(ciphertext) => format!(
                "{ENC_PREFIX}{}:{}",
                hex::encode(nonce_bytes),
                hex::encode(ciphertext)
            ),
            // 加密失败时保留明文比丢数据更安全，但明确记录。
            Err(_) => {
                eprintln!("[secure-store] 字段加密失败，已写入明文");
                plain.to_string()
            }
        }
    }

    /// 解密单个字段；历史明文原样返回，解密失败返回空字符串。
    pub fn decrypt(&self, stored: &str) -> String {
        if stored.is_empty() || !is_encrypted(stored) {
            return stored.to_string();
        }
        let rest = &stored[ENC_PREFIX.len()..];
        let Some((nonce_hex, ciphertext_hex)) = rest.split_once(':') else {
            return String::new();
        };
        let (Ok(nonce_bytes), Ok(ciphertext)) = (hex::decode(nonce_hex), hex::decode(ciphertext_hex))
        else {
            return String::new();
        };
        if nonce_bytes.len() != NONCE_LEN {
            return String::new();
        }
        self.cipher
            .decrypt(
                &Nonce::try_from(nonce_bytes.as_slice()).expect("AES-GCM nonce must be 12 bytes"),
                ciphertext.as_slice(),
            )
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default()
    }

    /// 加密字符串数组并按 JSON 存储（订阅链接列表）。
    pub fn encrypt_list_json(&self, values: &[String]) -> String {
        let encrypted: Vec<String> = values.iter().map(|value| self.encrypt(value)).collect();
        serde_json::to_string(&encrypted).unwrap_or_else(|_| "[]".to_string())
    }

    /// 读取并解密 JSON 字符串数组。
    pub fn decrypt_list_json(&self, raw: &str) -> Vec<String> {
        serde_json::from_str::<Vec<String>>(raw)
            .unwrap_or_default()
            .into_iter()
            .map(|value| self.decrypt(&value))
            .collect()
    }
}

/// 是否为加密字段（历史明文返回 false）。
pub fn is_encrypted(value: &str) -> bool {
    value.starts_with(ENC_PREFIX)
}

/// 精确匹配用的哈希：加密字段无法用 LIKE 检索，改为按哈希等值筛选。
pub fn match_hash(value: &str) -> String {
    let normalized = value.trim();
    hex::encode(Sha256::digest(normalized.as_bytes()))
}

fn parse_key(raw: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode(raw).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

fn write_new_key(path: &Path) -> std::io::Result<[u8; 32]> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut key = [0u8; 32];
    rand::rng().fill_bytes(&mut key);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(hex::encode(key).as_bytes())?;
    file.flush()?;
    Ok(key)
}

thread_local! {
    /// 当前线程正在使用的加密器：由数据库连接层设置，供直连 SQL 的模块复用。
    static CURRENT_STORE: std::cell::RefCell<Option<SecureStore>> =
        const { std::cell::RefCell::new(None) };
}

/// 在指定加密器的上下文中执行；退出（包括 panic）时恢复原值。
pub(crate) fn with_current<T>(store: SecureStore, f: impl FnOnce() -> T) -> T {
    struct RestoreGuard(Option<SecureStore>);
    impl Drop for RestoreGuard {
        fn drop(&mut self) {
            let previous = self.0.take();
            CURRENT_STORE.with(|cell| *cell.borrow_mut() = previous);
        }
    }
    let previous = CURRENT_STORE.with(|cell| cell.replace(Some(store)));
    let _guard = RestoreGuard(previous);
    f()
}

/// 用当前线程的加密器加密；未设置时原样返回（测试直连场景）。
pub fn encrypt_current(value: &str) -> String {
    CURRENT_STORE.with(|cell| match cell.borrow().as_ref() {
        Some(store) => store.encrypt(value),
        None => value.to_string(),
    })
}

/// 用当前线程的加密器解密；未设置时原样返回。
pub fn decrypt_current(value: &str) -> String {
    CURRENT_STORE.with(|cell| match cell.borrow().as_ref() {
        Some(store) => store.decrypt(value),
        None => value.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_keeps_legacy_plaintext() {
        let store = SecureStore::ephemeral();
        let secret = "https://panel.example.com/api/v1/client/subscribe?token=abc";
        let encrypted = store.encrypt(secret);
        assert!(is_encrypted(&encrypted));
        assert!(!encrypted.contains("subscribe"));
        assert_eq!(store.decrypt(&encrypted), secret);
        // 历史明文继续可读，便于分批迁移。
        assert_eq!(store.decrypt(secret), secret);
        // 多次加密产生不同密文（随机 nonce）。
        assert_ne!(store.encrypt(secret), encrypted);
        // 空值保持为空。
        assert!(store.encrypt("").is_empty());
    }

    #[test]
    fn encrypts_lists_and_hashes_for_exact_match() {
        let store = SecureStore::ephemeral();
        let urls = vec![
            "https://a.example.com/sub?token=1".to_string(),
            "https://b.example.com/sub?token=2".to_string(),
        ];
        let stored = store.encrypt_list_json(&urls);
        assert!(!stored.contains("example.com/sub?token"));
        assert_eq!(store.decrypt_list_json(&stored), urls);
        assert_eq!(match_hash("  abc  "), match_hash("abc"));
        assert_ne!(match_hash("abc"), match_hash("abd"));
    }

    #[test]
    fn wrong_key_returns_empty_instead_of_garbage() {
        let first = SecureStore::ephemeral();
        let second = SecureStore::ephemeral();
        let encrypted = first.encrypt("https://secret.example.com");
        assert_eq!(second.decrypt(&encrypted), "");
    }

    #[test]
    fn load_for_db_rejects_corrupted_key_file() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-secure-store-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join(KEY_FILE);
        fs::write(&key_path, "not-a-valid-hex-key").unwrap();
        let db_path = dir.join("subgate.db");
        let err = match SecureStore::load_for_db(db_path.to_str().unwrap()) {
            Ok(_) => panic!("corrupted db.key must fail fast"),
            Err(msg) => msg,
        };
        assert!(err.contains("内容无效"), "unexpected error: {err}");
        // 损坏的密钥文件不得被静默覆盖。
        assert_eq!(
            fs::read_to_string(&key_path).unwrap(),
            "not-a-valid-hex-key"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_for_db_creates_and_reloads_valid_key() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-secure-store-ok-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db_path = dir.join("subgate.db");
        let first = SecureStore::load_for_db(db_path.to_str().unwrap()).unwrap();
        let cipher = first.encrypt("https://sub.example.com/test");
        let second = SecureStore::load_for_db(db_path.to_str().unwrap()).unwrap();
        assert_eq!(second.decrypt(&cipher), "https://sub.example.com/test");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn masks_urls_preserving_domain_and_hiding_secrets() {
        let airport = "https://panel.example.com/api/v1/client/subscribe?token=abc123456789";
        let masked_airport = mask_url(airport);
        assert_eq!(
            masked_airport,
            "https://panel.example.com/api/v1/client/subscribe?token=ab•••89"
        );
        assert!(!masked_airport.contains("abc123456789"));
        assert!(is_masked_url(&masked_airport));

        let path_secret = "https://sub.airport.net/link/9f8a7b6c5d4e3f2a?clash=1";
        let masked_path = mask_url(path_secret);
        assert_eq!(
            masked_path,
            "https://sub.airport.net/link/9f•••2a?clash=1"
        );
        assert!(!masked_path.contains("9f8a7b6c5d4e3f2a"));

        let nested = "/sub?target=clash&url=https%3A%2F%2Fpanel.example.com%2Fapi%2Fv1%2Fclient%2Fsubscribe%3Ftoken%3Dsupersecret99";
        let masked_nested = mask_url(nested);
        assert!(masked_nested.starts_with("/sub?target=clash&url=https://panel.example.com/"));
        assert!(masked_nested.contains("token=su•••99"));
        assert!(!masked_nested.contains("supersecret99"));

        let raw_q = "target=clash&token=secretvalue&url=https%3A%2F%2Fa.example.com%2Fs%2Fxyz987654";
        let masked_q = mask_query_raw(raw_q);
        assert!(masked_q.contains("target=clash"));
        assert!(masked_q.contains("token=se•••ue"));
        assert!(masked_q.contains("a.example.com/s/xy•••54"));
        assert!(!masked_q.contains("secretvalue"));
        assert!(!masked_q.contains("xyz987654"));

        // 全通用路径且无查询串时，尾段仍打码，避免裸露敏感端点路径。
        assert_eq!(
            mask_url("https://panel.example.com/api/v1/subscribe"),
            "https://panel.example.com/api/v1/•••"
        );
        // userinfo 与 fragment 一并打码。
        let with_auth = mask_url("https://user:pass@panel.example.com/sub?token=1234#myfrag");
        assert!(with_auth.starts_with("https://•••@panel.example.com/sub?token=•••#•••"));
        assert!(!with_auth.contains("pass"));
        assert!(!with_auth.contains("myfrag"));

        // 订阅 ID 与统计聚合键打码。
        assert_eq!(mask_sub_id("f400c54473c8beec7f01289f70307269"), "f4•••69");
        assert_eq!(mask_sub_id("user_token_99"), "us•••99");
        assert_eq!(mask_sub_id(""), "");
        assert_eq!(
            mask_subscription_key("id:f400c54473c8beec7f01289f70307269"),
            "id:f4•••69"
        );
        assert!(
            mask_subscription_key("addr:https://panel.example.com/sub?token=secret1234")
                .contains("token=se•••34")
        );
        assert_eq!(
            mask_subscription_key("addr:panel.example.com"),
            "addr:panel.example.com"
        );
    }

    #[test]
    fn masks_blacklist_reason_preserving_prefix_and_domain() {
        assert_eq!(
            mask_blacklist_reason("来自订阅统计 f400c54473c8beec7f01289f70307269"),
            "来自订阅统计 f4•••69"
        );
        assert_eq!(
            mask_blacklist_reason("From subscription insights f400c54473c8beec7f01289f70307269"),
            "From subscription insights f4•••69"
        );
        assert_eq!(
            mask_blacklist_reason("from subscription insights f400c54473c8beec7f01289f70307269"),
            "from subscription insights f4•••69"
        );
        let url_reason =
            mask_blacklist_reason("来自订阅统计 https://panel.example.com/sub?token=secret1234");
        assert!(url_reason.starts_with("来自订阅统计 https://panel.example.com/"));
        assert!(url_reason.contains("token=se•••34"));
        assert!(!url_reason.contains("secret1234"));
        assert_eq!(
            mask_blacklist_reason("来自订阅统计 sub.example.com"),
            "来自订阅统计 sub.example.com"
        );
        let inline_reason =
            mask_blacklist_reason("人工备注（https://panel.example.com/api/v1/sub?token=abcd9876）");
        assert!(inline_reason.contains("panel.example.com"));
        assert!(inline_reason.contains("token=ab•••76"));
        assert!(inline_reason.ends_with('）'));
        assert!(!inline_reason.contains("abcd9876"));
        assert_eq!(mask_blacklist_reason("来自日志 #12"), "来自日志 #12");
    }
}
