//! Cryptographic helpers: AES-GCM encryption for secrets at rest,
//! secure random tokens, hashing and TOTP (2FA).
//!
//! All randomness comes from [`ring`] (CSPRNG). Encryption requires a
//! 32-byte base64 key (the `ENCRYPTION_KEY` env var).

use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::digest;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

use crate::error::{AppError, Result};

/// Length of the AES-GCM nonce in bytes.
const NONCE_LEN: usize = 12;

/// Loads the 32-byte encryption key from base64.
fn load_key(key_b64: &str) -> Result<LessSafeKey> {
    let key_bytes = base64::engine::general_purpose::STANDARD
        .decode(key_b64.trim())
        .map_err(|e| AppError::Config(format!("ENCRYPTION_KEY is not valid base64: {e}")))?;
    if key_bytes.len() != 32 {
        return Err(AppError::Config(
            "ENCRYPTION_KEY must decode to exactly 32 bytes".into(),
        ));
    }
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
        .map_err(|e| AppError::Config(format!("invalid AES key: {e}")))?;
    Ok(LessSafeKey::new(unbound))
}

/// Encrypts `plaintext` with AES-256-GCM.
///
/// Output layout: `nonce (12 bytes) || ciphertext || tag`, returned as bytes.
pub fn encrypt(plaintext: &[u8], key_b64: &str) -> Result<Vec<u8>> {
    let key = load_key(key_b64)?;
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| AppError::Config("CSPRNG failure".into()))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| AppError::Config("AES-GCM sealing failed".into()))?;
    let mut out = Vec::with_capacity(NONCE_LEN + in_out.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&in_out);
    Ok(out)
}

/// Decrypts data produced by [`encrypt`].
pub fn decrypt(ciphertext: &[u8], key_b64: &str) -> Result<Vec<u8>> {
    if ciphertext.len() < NONCE_LEN {
        return Err(AppError::Config("ciphertext too short".into()));
    }
    let key = load_key(key_b64)?;
    let (nonce_bytes, data) = ciphertext.split_at(NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(nonce_bytes)
        .map_err(|_| AppError::Config("invalid nonce".into()))?;
    let mut in_out = data.to_vec();
    key.open_in_place(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| AppError::Config("decryption failed (wrong key or tampered data)".into()))?;
    // ring leaves the 16-byte authentication tag appended after the plaintext.
    in_out.truncate(in_out.len().saturating_sub(16));
    Ok(in_out)
}

/// Generates a cryptographically secure URL-safe random token
/// (used for sessions, API keys, OAuth state, …).
pub fn random_token(bytes: usize) -> Result<String> {
    let rng = SystemRandom::new();
    let mut buf = vec![0u8; bytes];
    rng.fill(&mut buf)
        .map_err(|_| AppError::Config("CSPRNG failure".into()))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

/// SHA-256 hash, hex-encoded (for API keys and integrity checks).
pub fn sha256_hex(data: &[u8]) -> String {
    let d = digest::digest(&digest::SHA256, data);
    let mut out = String::with_capacity(64);
    for b in d.as_ref() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Constant-time comparison of two byte slices.
///
/// Implemented manually (XOR accumulation) because ring's helper is
/// deprecated; equal-length inputs always run the full loop.
pub fn const_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Generates a new base32 TOTP secret (20 bytes → 32 base32 chars).
pub fn generate_totp_secret() -> Result<String> {
    let rng = SystemRandom::new();
    let mut buf = [0u8; 20];
    rng.fill(&mut buf)
        .map_err(|_| AppError::Config("CSPRNG failure".into()))?;
    Ok(base32_encode(&buf))
}

const BASE32_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648 base32 encoding (used for TOTP secrets).
fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &b in data {
        buffer = (buffer << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((buffer >> bits) & 0x1f) as usize;
            out.push(BASE32_ALPHABET[idx] as char);
        }
    }
    if bits > 0 {
        let idx = ((buffer << (5 - bits)) & 0x1f) as usize;
        out.push(BASE32_ALPHABET[idx] as char);
    }
    out
}

/// Decodes a base32 string (tolerant of lowercase and padding).
fn base32_decode(s: &str) -> Result<Vec<u8>> {
    let s = s.trim().to_uppercase().replace('=', "");
    let mut buffer = 0u32;
    let mut bits = 0u32;
    let mut out = Vec::new();
    for c in s.chars() {
        let val = BASE32_ALPHABET
            .iter()
            .position(|&a| a == c as u8)
            .ok_or_else(|| AppError::Config(format!("invalid base32 character '{c}'")))?;
        buffer = (buffer << 5) | u32::try_from(val).unwrap_or_default();
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Computes the TOTP code (RFC 6238, SHA-1, 6 digits, 30s step) for a
/// base32 secret at the given unix time.
pub fn totp_code(secret_b32: &str, time_secs: i64) -> Result<String> {
    let key = hmac::Key::new(
        hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        &base32_decode(secret_b32)?,
    );
    let counter = (time_secs / 30) as u64;
    let msg = counter.to_be_bytes();
    let tag = hmac::sign(&key, &msg);
    let hash = tag.as_ref();
    let offset = usize::from(hash[hash.len() - 1] & 0x0f);
    let bin = ((u32::from(hash[offset]) & 0x7f) << 24)
        | ((u32::from(hash[offset + 1]) & 0xff) << 16)
        | ((u32::from(hash[offset + 2]) & 0xff) << 8)
        | (u32::from(hash[offset + 3]) & 0xff);
    Ok(format!("{:06}", bin % 1_000_000))
}

/// Verifies a user-supplied TOTP code, allowing ±1 time step drift.
pub fn verify_totp(secret_b32: &str, code: &str, now_secs: i64) -> bool {
    for step in [-1i64, 0, 1] {
        if let Ok(expected) = totp_code(secret_b32, now_secs + step * 30) {
            if const_eq(expected.as_bytes(), code.trim().as_bytes()) {
                return true;
            }
        }
    }
    false
}

/// Builds the `otpauth://` URI for QR-code provisioning in authenticator apps.
pub fn totp_uri(secret_b32: &str, account: &str, issuer: &str) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&digits=6&period=30",
        issuer,
        urlencoding(account),
        secret_b32,
        urlencoding(issuer)
    )
}

/// Percent-encodes a string for use in URIs (RFC 3986 unreserved set kept).
pub fn urlencoding(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const TEST_KEY: &str = "6NDqmY+bsYnSrCKQ6EBDJZS6IKtZXteG0hqCHveyUNU=";

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let plaintext = b"super secret value";
        let enc = encrypt(plaintext, TEST_KEY).expect("encrypt");
        let dec = decrypt(&enc, TEST_KEY).expect("decrypt");
        assert_eq!(dec, plaintext);
    }

    #[test]
    fn decrypt_with_wrong_key_fails() {
        let other = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        let enc = encrypt(b"data", TEST_KEY).expect("encrypt");
        assert!(decrypt(&enc, &other).is_err());
    }

    #[test]
    fn invalid_key_lengths_rejected() {
        let short = base64::engine::general_purpose::STANDARD.encode([1u8; 16]);
        assert!(encrypt(b"x", &short).is_err());
        assert!(encrypt(b"x", "not base64 !!!").is_err());
    }

    #[test]
    fn random_tokens_are_unique_and_url_safe() {
        let a = random_token(32).expect("token");
        let b = random_token(32).expect("token");
        assert_ne!(a, b);
        assert!(a
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn totp_matches_rfc_vectors() {
        // RFC 6238 test secret "12345678901234567890" in base32.
        // The 8-digit vectors 94287082 / 07081804 truncate to these 6-digit codes.
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(totp_code(secret, 59).expect("code"), "287082");
        assert_eq!(totp_code(secret, 1111111109).expect("code"), "081804");
        assert!(verify_totp(secret, "287082", 59));
        assert!(!verify_totp(secret, "000000", 59));
    }

    #[test]
    fn base32_roundtrip() {
        let enc = base32_encode(b"hello world");
        assert_eq!(base32_decode(&enc).expect("decode"), b"hello world");
    }

    #[test]
    fn sha256_hex_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
