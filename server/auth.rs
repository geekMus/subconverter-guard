use std::collections::HashMap;
use std::sync::Mutex;

use argon2::Argon2;
use hmac::{Hmac, Mac};
use rand::Rng;
use sha1::Sha1;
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

/// Hash a persisted administrator password with Argon2id as "argon2id$salthex$hashhex".
pub fn hash_secret(secret: &str) -> String {
    let mut salt = [0u8; 16];
    rand::rng().fill_bytes(&mut salt);
    let mut digest = [0u8; 32];
    Argon2::default()
        .hash_password_into(secret.as_bytes(), &salt, &mut digest)
        .expect("argon2 hash should succeed with valid salt");
    format!("{}{}{}{}{}", "argon2id", "$", hex::encode(salt), "$", hex::encode(digest))
}

pub fn is_legacy_secret_hash(stored: &str) -> bool {
    !stored.starts_with("argon2id$")
}

pub fn verify_secret_hash(candidate: &str, stored: &str) -> bool {
    if let Some(rest) = stored.strip_prefix("argon2id$") {
        let Some((salt_hex, expected_hex)) = rest.split_once('$') else {
            return false;
        };
        let (Ok(salt), Ok(expected)) = (hex::decode(salt_hex), hex::decode(expected_hex)) else {
            return false;
        };
        if salt.is_empty() || expected.len() != 32 {
            return false;
        }
        let mut digest = [0u8; 32];
        if Argon2::default()
            .hash_password_into(candidate.as_bytes(), &salt, &mut digest)
            .is_err()
        {
            return false;
        }
        return digest.as_slice().ct_eq(expected.as_slice()).into();
    }
    // Legacy format: "salthex:sha256hex" from earlier versions.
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

const TOTP_DIGITS: u32 = 6;
const TOTP_STEP_SECS: u64 = 30;

pub fn generate_totp_secret_hex() -> String {
    let mut bytes = [0u8; 20];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// RFC 4648 base32 without padding (used by authenticator apps).
pub fn base32_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn totp_code_for_counter(secret: &[u8], counter: u64) -> Option<String> {
    type HmacSha1 = Hmac<Sha1>;
    let mut mac = HmacSha1::new_from_slice(secret).ok()?;
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 0x0f);
    let binary = ((u32::from(digest[offset]) & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    Some(format!("{:0width$}", binary % 10u32.pow(TOTP_DIGITS), width = TOTP_DIGITS as usize))
}

#[cfg(test)]
pub fn totp_code(secret_hex: &str, timestamp_secs: u64) -> Option<String> {
    let secret = hex::decode(secret_hex).ok()?;
    totp_code_for_counter(&secret, timestamp_secs / TOTP_STEP_SECS)
}

#[cfg(test)]
pub fn verify_totp_code(secret_hex: &str, code: &str, timestamp_secs: u64) -> bool {
    verify_totp_code_step(secret_hex, code, timestamp_secs).is_some()
}

/// Returns the matched 30-second TOTP time-step counter when valid.
pub fn verify_totp_code_step(
    secret_hex: &str,
    code: &str,
    timestamp_secs: u64,
) -> Option<u64> {
    let code = code.trim();
    if code.len() != TOTP_DIGITS as usize || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secret = hex::decode(secret_hex).ok()?;
    let counter = timestamp_secs / TOTP_STEP_SECS;
    for offset in [-1i64, 0, 1] {
        let Some(step) = counter.checked_add_signed(offset) else {
            continue;
        };
        if let Some(expected) = totp_code_for_counter(&secret, step)
            && expected.as_bytes().ct_eq(code.as_bytes()).into()
        {
            return Some(step);
        }
    }
    None
}

pub fn totp_otpauth_uri(secret_base32: &str) -> String {
    format!("otpauth://totp/Subgate%3Aadmin?secret={secret_base32}&issuer=Subgate")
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
    last_totp_step: Option<u64>,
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

    /// Reject replayed TOTP codes within the same 30-second step window.
    pub fn accept_totp_step(&self, step: u64) -> bool {
        let mut inner = self.lock();
        if let Some(last) = inner.last_totp_step
            && step <= last
        {
            return false;
        }
        inner.last_totp_step = Some(step);
        true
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
        assert!(stored.starts_with("argon2id$"));
        assert!(verify_secret_hash("correct horse battery staple", &stored));
        assert!(!verify_secret_hash("wrong", &stored));
        assert!(!verify_secret_hash("correct horse battery staple", "invalid"));
        assert!(!is_legacy_secret_hash(&stored));

        // Legacy salted SHA-256 hashes remain valid for existing databases.
        let salt = "00112233445566778899aabbccddeeff";
        let legacy = format!(
            "{salt}:{}",
            hex::encode(Sha256::digest(format!("{salt}legacy-secret").as_bytes()))
        );
        assert!(is_legacy_secret_hash(&legacy));
        assert!(verify_secret_hash("legacy-secret", &legacy));
        assert!(!verify_secret_hash("wrong", &legacy));
    }

    #[test]
    fn totp_matches_rfc_6238_vector_and_base32() {
        let secret_hex = hex::encode(b"12345678901234567890");
        assert_eq!(
            base32_encode(b"12345678901234567890"),
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        );
        // RFC 6238 SHA-1 vector at T=59 (8 digits: 94287082), truncated to 6 digits.
        assert_eq!(totp_code(&secret_hex, 59).as_deref(), Some("287082"));
        assert!(verify_totp_code(&secret_hex, "287082", 59));
        assert!(verify_totp_code(&secret_hex, "287082", 89));
        assert!(!verify_totp_code(&secret_hex, "000000", 59));
        assert!(!verify_totp_code(&secret_hex, "abc", 59));
    }

    #[test]
    fn admin_credential_verifies_plain_and_hashed_secrets() {
        let secret = "test-secret-123";
        assert!(AdminCredential::Plain(secret.into()).verify(secret));
        assert!(!AdminCredential::Plain(secret.into()).verify("wrong-secret"));
        let hashed = AdminCredential::Hashed(hash_secret(secret));
        assert!(hashed.verify(secret));
        assert!(!hashed.verify("wrong-secret"));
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
