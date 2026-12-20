//! Audited Rust cryptography helpers: ChaCha20-Poly1305 AEAD, HKDF-SHA256, HMAC-SHA256,
//! constant-time comparison, and zeroized secret buffers.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoError(pub &'static str);

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for CryptoError {}

/// Derive a 32-byte per-pack key from `master_secret` and a random 32-byte `salt` via HKDF-SHA256.
pub fn derive_pack_key(master_secret: &[u8], salt: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(Some(salt), master_secret);
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(b"vm-obf-pack-v1", &mut *okm)
        .expect("32-byte HKDF output always valid");
    okm
}

/// Derive a 32-byte per-chunk key from `pack_key`, `token`, and 1-based `chunk_idx` via HKDF-SHA256.
pub fn derive_chunk_key(
    pack_key: &[u8; 32],
    token: &str,
    chunk_idx: u32,
) -> Zeroizing<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(Some(token.as_bytes()), pack_key);
    let mut okm = Zeroizing::new([0u8; 32]);
    let info = chunk_idx.to_be_bytes();
    hk.expand(&info, &mut *okm)
        .expect("32-byte HKDF output always valid");
    okm
}

/// Build AAD bytes for a chunk: `pack_id + ":" + chunk_idx`.
pub fn chunk_aad(pack_id: &str, chunk_idx: u32) -> Vec<u8> {
    format!("{pack_id}:{chunk_idx}").into_bytes()
}

/// AEAD encrypt with ChaCha20-Poly1305: random 96-bit nonce + ciphertext + 128-bit tag.
pub fn aead_encrypt(
    key: &[u8; 32],
    aad: &[u8],
    plaintext: &[u8],
    rng: &mut impl RngCore,
) -> Result<Vec<u8>, CryptoError> {
    let mut nonce_bytes = [0u8; 12];
    rng.fill_bytes(&mut nonce_bytes);
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, Payload { msg: plaintext, aad })
        .map_err(|_| CryptoError("aead encrypt failed"))?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// AEAD decrypt with ChaCha20-Poly1305: verifies 128-bit tag + AAD before returning plaintext.
pub fn aead_decrypt(
    key: &[u8; 32],
    aad: &[u8],
    blob: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if blob.len() < 12 + 16 {
        return Err(CryptoError("aead ciphertext too short"));
    }
    let nonce = Nonce::from_slice(&blob[..12]);
    let cipher = ChaCha20Poly1305::new(key.into());
    let pt = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &blob[12..],
                aad,
            },
        )
        .map_err(|_| CryptoError("aead authentication failed"))?;
    Ok(Zeroizing::new(pt))
}

/// Compute HMAC-SHA256(master_secret, hwid) so raw HWIDs are never stored or logged.
pub fn hmac_hwid(master_secret: &[u8], hwid: &str) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(master_secret)
        .expect("HMAC accepts any key length");
    mac.update(b"hwid-v1:");
    mac.update(hwid.as_bytes());
    let res = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&res);
    out
}

/// Constant-time byte slice equality.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// Generate a 32-byte random base64url token (no padding).
pub fn generate_token(rng: &mut impl RngCore) -> String {
    let mut buf = Zeroizing::new([0u8; 32]);
    rng.fill_bytes(&mut *buf);
    URL_SAFE_NO_PAD.encode(*buf)
}

/// Encode bytes as base64url (no padding).
pub fn b64url_encode(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// Decode base64url (no padding).
pub fn b64url_decode(s: &str) -> Result<Vec<u8>, CryptoError> {
    URL_SAFE_NO_PAD
        .decode(s)
        .map_err(|_| CryptoError("invalid base64url"))
}
