use std::collections::HashMap;
use std::sync::Mutex;

use rand::Rng;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::db::now_ms;

pub const SESSION_COOKIE: &str = "sg_session";

const MAX_LOGIN_FAILURES: u32 = 5;
const LOGIN_WINDOW_MS: i64 = 5 * 60 * 1000;
const LOGIN_LOCK_MS: i64 = 5 * 60 * 1000;

pub fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

pub fn verify_secret(candidate: &str, expected: &str) -> bool {
    let candidate_hash = Sha256::digest(candidate.as_bytes());
    let expected_hash = Sha256::digest(expected.as_bytes());
    candidate_hash
        .as_slice()
        .ct_eq(expected_hash.as_slice())
        .into()
}

/// Generate a random initial administrator password (24 hex characters, 96 bits).
pub fn generate_admin_password() -> String {
    let mut bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Hash a persisted administrator password as "salt:sha256hex".
pub fn hash_secret(secret: &str) -> String {
    let mut salt = [0u8; 16];
    rand::rng().fill_bytes(&mut salt);
    let salt_hex = hex::encode(salt);
    let digest = Sha256::digest(format!("{salt_hex}{secret}").as_bytes());
    format!("{salt_hex}:{}", hex::encode(digest))
}

pub fn verify_secret_hash(candidate: &str, stored: &str) -> bool {
    let Some((salt, expected_hex)) = stored.split_once(':') else {
        return false;
    };
    if salt.is_empty() || expected_hex.is_empty() {
        return false;
    }
    let Ok(expected) = hex::decode(expected_hex) else {
        return false;
    };
    let digest = Sha256::digest(format!("{salt}{candidate}").as_bytes());
    digest.as_slice().ct_eq(expected.as_slice()).into()
}

#[derive(Clone, Debug)]
pub enum AdminCredential {
    Plain(String),
    Hashed(String),
}

impl AdminCredential {
    pub fn verify(&self, candidate: &str) -> bool {
        match self {
            Self::Plain(expected) => verify_secret(candidate, expected),
            Self::Hashed(stored) => verify_secret_hash(candidate, stored),
        }
    }
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[derive(Default)]
struct FailureState {
    count: u32,
    window_start: i64,
    locked_until: i64,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, i64>,
    failures: HashMap<String, FailureState>,
}

#[derive(Default)]
pub struct SessionStore {
    inner: Mutex<Inner>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub fn create_session(&self, ttl_hours: u64) -> (String, i64) {
        let token = random_token();
        let now = now_ms();
        let expires_at = now + (ttl_hours.max(1) as i64) * 3600 * 1000;
        let mut inner = self.lock();
        inner.sessions.retain(|_, exp| *exp > now);
        inner.sessions.insert(sha256_hex(&token), expires_at);
        (token, expires_at)
    }

    pub fn validate_session(&self, token: &str) -> Option<i64> {
        if token.is_empty() {
            return None;
        }
        let key = sha256_hex(token);
        let now = now_ms();
        let mut inner = self.lock();
        match inner.sessions.get(&key).copied() {
            Some(exp) if exp > now => Some(exp),
            Some(_) => {
                inner.sessions.remove(&key);
                None
            }
            None => None,
        }
    }

    pub fn remove_session(&self, token: &str) {
        if token.is_empty() {
            return;
        }
        self.lock().sessions.remove(&sha256_hex(token));
    }

    /// Revoke every active admin session (used after changing the admin password).
    pub fn invalidate_all(&self) {
        self.lock().sessions.clear();
    }

    pub fn login_retry_after_secs(&self, ip: &str) -> Option<u64> {
        let now = now_ms();
        let inner = self.lock();
        let entry = inner.failures.get(ip)?;
        if entry.locked_until > now {
            let remaining_ms = (entry.locked_until - now) as u64;
            Some(remaining_ms.saturating_add(999) / 1000)
        } else {
            None
        }
    }

    pub fn record_login_failure(&self, ip: &str) {
        let now = now_ms();
        let mut inner = self.lock();
        if inner.failures.len() > 4096 {
            inner
                .failures
                .retain(|_, f| f.locked_until > now || now - f.window_start <= LOGIN_WINDOW_MS);
        }
        let entry = inner.failures.entry(ip.to_string()).or_default();
        if entry.locked_until > now {
            return;
        }
        if entry.window_start == 0 || now - entry.window_start > LOGIN_WINDOW_MS {
            entry.count = 0;
            entry.window_start = now;
        }
        entry.count = entry.count.saturating_add(1);
        if entry.count >= MAX_LOGIN_FAILURES {
            entry.locked_until = now + LOGIN_LOCK_MS;
            entry.count = 0;
            entry.window_start = now;
        }
    }

    pub fn clear_login_failures(&self, ip: &str) {
        self.lock().failures.remove(ip);
    }

    pub fn cleanup(&self) {
        let now = now_ms();
        let mut inner = self.lock();
        inner.sessions.retain(|_, exp| *exp > now);
        inner
            .failures
            .retain(|_, f| f.locked_until > now || now - f.window_start <= LOGIN_WINDOW_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salted_secret_hash_roundtrips() {
        let stored = hash_secret("correct horse battery staple");
        assert!(stored.contains(':'));
        assert!(verify_secret_hash("correct horse battery staple", &stored));
        assert!(!verify_secret_hash("wrong", &stored));
        assert!(!verify_secret_hash("correct horse battery staple", "invalid"));
    }

    #[test]
    fn generated_admin_password_is_random_hex() {
        let first = generate_admin_password();
        let second = generate_admin_password();
        assert_eq!(first.len(), 24);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
        assert!(AdminCredential::Plain(first.clone()).verify(&first));
        assert!(!AdminCredential::Plain(first.clone()).verify(&second));
        let hashed = AdminCredential::Hashed(hash_secret(&first));
        assert!(hashed.verify(&first));
        assert!(!hashed.verify(&second));
    }
}
