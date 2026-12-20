use std::collections::HashMap;
use std::sync::Mutex;

use rand::Rng;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::db::now_ms;

pub const SESSION_COOKIE: &str = "sg_session";
pub const REMEMBER_LOGIN_DAYS: i64 = 30;
pub const REMEMBER_TTL_MS: i64 = REMEMBER_LOGIN_DAYS * 24 * 60 * 60 * 1000;
pub const REMEMBER_TTL_SECS: u64 = REMEMBER_LOGIN_DAYS as u64 * 24 * 60 * 60;

const MAX_LOGIN_FAILURES: u32 = 5;
const LOGIN_WINDOW_MS: i64 = 60 * 1000;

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

#[derive(Clone, Copy)]
struct SessionEntry {
    expires_at: i64,
    remember: bool,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, SessionEntry>,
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
        let ttl_ms = (ttl_hours.max(1) as i64).saturating_mul(3600 * 1000);
        self.create_session_with_ttl(ttl_ms, false)
    }

    /// Create a persistent login session that survives restarts (backed by SQLite).
    pub fn create_remember_session(&self) -> (String, i64) {
        self.create_session_with_ttl(REMEMBER_TTL_MS, true)
    }

    fn create_session_with_ttl(&self, ttl_ms: i64, remember: bool) -> (String, i64) {
        let token = random_token();
        let now = now_ms();
        let expires_at = now + ttl_ms.max(1000);
        let mut inner = self.lock();
        inner.sessions.retain(|_, entry| entry.expires_at > now);
        inner.sessions.insert(
            sha256_hex(&token),
            SessionEntry {
                expires_at,
                remember,
            },
        );
        (token, expires_at)
    }

    pub fn validate_session(&self, token: &str) -> Option<i64> {
        self.session_info(token).map(|(expires_at, _)| expires_at)
    }

    /// Returns (expires_at, remember) for a valid in-memory session.
    pub fn session_info(&self, token: &str) -> Option<(i64, bool)> {
        if token.is_empty() {
            return None;
        }
        let key = sha256_hex(token);
        let now = now_ms();
        let mut inner = self.lock();
        match inner.sessions.get(&key).copied() {
            Some(entry) if entry.expires_at > now => Some((entry.expires_at, entry.remember)),
            Some(_) => {
                inner.sessions.remove(&key);
                None
            }
            None => None,
        }
    }

    /// Restore a persisted remember session into memory after a restart / DB fallback.
    pub fn restore_remember_session(&self, token: &str, expires_at: i64) {
        if token.is_empty() || expires_at <= now_ms() {
            return;
        }
        self.lock().sessions.insert(
            sha256_hex(token),
            SessionEntry {
                expires_at,
                remember: true,
            },
        );
    }

    /// Slide a valid in-memory session expiry forward (used for remember-me renewal).
    pub fn renew_session(&self, token: &str, expires_at: i64) -> bool {
        if token.is_empty() {
            return false;
        }
        let key = sha256_hex(token);
        let now = now_ms();
        let mut inner = self.lock();
        match inner.sessions.get_mut(&key) {
            Some(entry) if entry.remember && entry.expires_at > now => {
                entry.expires_at = entry.expires_at.max(expires_at);
                true
            }
            _ => false,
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
            entry.locked_until = (entry.window_start + LOGIN_WINDOW_MS).max(now + 1_000);
            entry.count = 0;
        }
    }

    pub fn clear_login_failures(&self, ip: &str) {
        self.lock().failures.remove(ip);
    }

    /// Clear all login failure counters (used after a successful password change).
    pub fn clear_all_login_failures(&self) {
        self.lock().failures.clear();
    }

    pub fn cleanup(&self) {
        let now = now_ms();
        let mut inner = self.lock();
        inner.sessions.retain(|_, entry| entry.expires_at > now);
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

    #[test]
    fn login_failures_lock_for_one_minute_window() {
        let store = SessionStore::new();
        for _ in 0..5 {
            store.record_login_failure("127.0.0.1");
        }
        let retry = store.login_retry_after_secs("127.0.0.1").expect("locked");
        assert!((1..=60).contains(&retry), "unexpected retry window: {retry}");
        store.clear_all_login_failures();
        assert!(store.login_retry_after_secs("127.0.0.1").is_none());
    }

    #[test]
    fn remember_session_is_flagged_and_renewable() {
        let store = SessionStore::new();
        let (token, expires_at) = store.create_remember_session();
        let info = store.session_info(&token).expect("remember session should exist");
        assert!(info.1);
        assert_eq!(info.0, expires_at);
        let renewed = expires_at + 60_000;
        assert!(store.renew_session(&token, renewed));
        assert_eq!(store.validate_session(&token), Some(renewed));
        assert!(store.session_info(&token).unwrap().1);

        let (normal, _) = store.create_session(1);
        assert!(!store.session_info(&normal).unwrap().1);
        assert!(!store.renew_session(&normal, renewed + 1));

        store.remove_session(&token);
        assert!(store.session_info(&token).is_none());
    }
}
