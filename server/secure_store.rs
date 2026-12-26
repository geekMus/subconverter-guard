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

/// 未通过 Star 验证时对外返回的占位地址（保留 URL 形态，避免界面渲染成无效链接）。
#[allow(dead_code)] // 供 Star 门禁在接口层复用
pub const HIDDEN_URL: &str = "https://hidden.invalid/star-required";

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

/// 在指定加密器的上下文中执行；退出时恢复原值。
pub(crate) fn with_current<T>(store: SecureStore, f: impl FnOnce() -> T) -> T {
    let previous = CURRENT_STORE.with(|cell| cell.replace(Some(store)));
    let result = f();
    CURRENT_STORE.with(|cell| *cell.borrow_mut() = previous);
    result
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
}
