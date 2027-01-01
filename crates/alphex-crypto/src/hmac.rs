//! HMAC-SHA-256 (RFC 2104) with streaming and one-shot APIs.
//!
//! Status: reference-style implementation for tests and scaffolding.
//!
//! Side-channel review (January 2027, internal): the only branch that
//! touches key material is `key.len() > BLOCK_SIZE` in [`HmacSha256::new`],
//! which depends on the key *length* only — treated as public information,
//! as is standard for HMAC. The padded key block and inner/outer hash
//! states are secret values processed by SHA-256's fixed-trip-count
//! rounds (no secret-dependent branches or table indexing). No formal
//! constant-time guarantee is claimed.

use crate::sha256::{sha256, Sha256};

/// SHA-256 block size in bytes (RFC 2104 `B`).
pub const BLOCK_SIZE: usize = 64;
/// HMAC-SHA-256 output size in bytes.
pub const MAC_SIZE: usize = 32;

const IPAD: u8 = 0x36;
const OPAD: u8 = 0x5c;

/// Streaming HMAC-SHA-256.
#[derive(Clone, Debug)]
pub struct HmacSha256 {
    inner: Sha256,
    outer: Sha256,
}

impl HmacSha256 {
    /// Initializes HMAC with `key`. Keys longer than the 64-byte block size
    /// are hashed first; shorter keys are zero-padded to the block size.
    pub fn new(key: &[u8]) -> Self {
        let mut block = [0u8; BLOCK_SIZE];

        if key.len() > BLOCK_SIZE {
            let digest = sha256(key);
            block[..digest.len()].copy_from_slice(&digest);
        } else {
            block[..key.len()].copy_from_slice(key);
        }

        let mut ipad_block = [0u8; BLOCK_SIZE];
        let mut opad_block = [0u8; BLOCK_SIZE];
        for i in 0..BLOCK_SIZE {
            ipad_block[i] = block[i] ^ IPAD;
            opad_block[i] = block[i] ^ OPAD;
        }

        let mut inner = Sha256::new();
        inner.update(&ipad_block);
        let mut outer = Sha256::new();
        outer.update(&opad_block);

        Self { inner, outer }
    }

    /// Absorbs message bytes. Can be called any number of times.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// Finalizes and returns the 32-byte MAC.
    pub fn finalize(self) -> [u8; MAC_SIZE] {
        let inner_digest = self.inner.finalize();
        let mut outer = self.outer;
        outer.update(&inner_digest);
        outer.finalize()
    }
}

/// Computes HMAC-SHA-256 over `msg` with `key` in one shot.
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; MAC_SIZE] {
    let mut mac = HmacSha256::new(key);
    mac.update(msg);
    mac.finalize()
}
