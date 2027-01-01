//! HKDF-SHA-256 (RFC 5869).
//!
//! Status: reference-style implementation for tests and scaffolding.
//!
//! Side-channel review (January 2027, internal): all control flow depends
//! only on public lengths (`okm_len`, `prk` and `info` sizes); the secret
//! PRK is processed exclusively by HMAC-SHA-256 (see [`crate::hmac`]).
//! No secret-dependent branches or table indexing found. No formal
//! constant-time guarantee is claimed.

use crate::hmac::hmac_sha256;

/// SHA-256 output length in bytes (`HashLen`).
pub const HASH_LEN: usize = 32;
/// Maximum OKM length allowed by RFC 5869: 255 * HashLen.
pub const MAX_OKM_LEN: usize = 255 * HASH_LEN;

/// Error returned by HKDF expand operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HkdfError {
    /// Requested output length exceeds 255 * HashLen (8160 bytes).
    OutputTooLong,
}

/// HKDF-Extract: `PRK = HMAC-Hash(salt, IKM)`.
///
/// A `None` or empty salt is treated as `HashLen` zero bytes, matching
/// RFC 5869 section 2.2.
pub fn hkdf_extract(salt: Option<&[u8]>, ikm: &[u8]) -> [u8; HASH_LEN] {
    let zero_salt = [0u8; HASH_LEN];
    let effective_salt = match salt {
        Some(s) if !s.is_empty() => s,
        _ => &zero_salt,
    };
    hmac_sha256(effective_salt, ikm)
}

/// HKDF-Expand: derives `okm_len` bytes from `prk` and `info`.
///
/// Returns `Err(HkdfError::OutputTooLong)` when `okm_len > 255 * 32`.
/// An `okm_len` of zero returns an empty vector.
pub fn hkdf_expand(prk: &[u8], info: &[u8], okm_len: usize) -> Result<Vec<u8>, HkdfError> {
    if okm_len > MAX_OKM_LEN {
        return Err(HkdfError::OutputTooLong);
    }

    let mut okm = Vec::with_capacity(okm_len);
    let mut t: [u8; HASH_LEN] = [0u8; HASH_LEN];
    let mut t_len = 0usize;
    let mut counter: u8 = 1;

    while okm.len() < okm_len {
        // `counter` ranges 1..=255; the loop runs at most 255 times because
        // okm_len <= 255 * HASH_LEN.
        let mut hmac = crate::hmac::HmacSha256::new(prk);
        if t_len > 0 {
            hmac.update(&t[..t_len]);
        }
        hmac.update(info);
        hmac.update(&[counter]);
        t = hmac.finalize();
        t_len = HASH_LEN;

        let remaining = okm_len - okm.len();
        let take = remaining.min(HASH_LEN);
        okm.extend_from_slice(&t[..take]);

        counter = counter.wrapping_add(1);
    }

    debug_assert_eq!(okm.len(), okm_len);
    Ok(okm)
}

/// Convenience one-shot HKDF-Extract + HKDF-Expand.
///
/// Returns `(prk, okm)`.
pub fn hkdf_sha256(
    salt: Option<&[u8]>,
    ikm: &[u8],
    info: &[u8],
    okm_len: usize,
) -> Result<([u8; HASH_LEN], Vec<u8>), HkdfError> {
    let prk = hkdf_extract(salt, ikm);
    let okm = hkdf_expand(&prk, info, okm_len)?;
    Ok((prk, okm))
}
