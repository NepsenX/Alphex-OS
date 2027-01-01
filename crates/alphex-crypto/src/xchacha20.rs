//! XChaCha20 and XChaCha20-Poly1305 AEAD (draft-irtf-cfrg-xchacha).
//!
//! Status: reference-style, one-shot implementation for tests and
//! scaffolding. It has not been formally side-channel audited or production
//! hardened; prefer a reviewed crate for production use.
//!
//! Side-channel review (January 2027, internal): HChaCha20 is pure
//! add-rotate-XOR with fixed trip counts (no secret-dependent branches or
//! table indexing), and the AEAD layer inherits the review notes of
//! [`crate::aead`] and [`crate::chacha20`]. Not a formal audit.
//!
//! XChaCha20-Poly1305 uses a 24-byte (192-bit) nonce. The first 16 nonce
//! bytes are fed to HChaCha20 together with the key to derive a subkey;
//! the remaining 8 nonce bytes, prefixed with four zero bytes, form the
//! 96-bit IETF nonce used with the standard ChaCha20-Poly1305 AEAD
//! implemented in [`crate::aead`].

use crate::aead::{self, AeadError, TAG_LEN};
use crate::chacha20::{chacha20_xor, CONSTANTS};

/// XChaCha20-Poly1305 key length in bytes.
pub const KEY_LEN: usize = 32;
/// XChaCha20-Poly1305 nonce length in bytes (192-bit extended nonce).
pub const NONCE_LEN: usize = 24;
/// Poly1305 authentication tag length in bytes.
pub const TAG_LEN_X: usize = TAG_LEN;

#[inline]
fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);

    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}

fn double_round(state: &mut [u32; 16]) {
    quarter_round(state, 0, 4, 8, 12);
    quarter_round(state, 1, 5, 9, 13);
    quarter_round(state, 2, 6, 10, 14);
    quarter_round(state, 3, 7, 11, 15);

    quarter_round(state, 0, 5, 10, 15);
    quarter_round(state, 1, 6, 11, 12);
    quarter_round(state, 2, 7, 8, 13);
    quarter_round(state, 3, 4, 9, 14);
}

/// HChaCha20: derives a 32-byte subkey from a 32-byte key and a 16-byte
/// nonce (draft-irtf-cfrg-xchacha section 2.2).
///
/// The state is initialized with the ChaCha20 constants, the key, and the
/// 16-byte nonce occupying all four remaining words. After 20 rounds the
/// output is the first four and last four state words (little-endian),
/// without the usual feed-forward addition.
pub fn hchacha20(key: &[u8; 32], nonce: &[u8; 16]) -> [u8; 32] {
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&CONSTANTS);

    for (i, chunk) in key.chunks_exact(4).enumerate() {
        state[4 + i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for (i, chunk) in nonce.chunks_exact(4).enumerate() {
        state[12 + i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }

    for _ in 0..10 {
        double_round(&mut state);
    }

    let mut out = [0u8; 32];
    for (i, word) in state[..4].iter().chain(state[12..].iter()).enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// Derives the subkey and IETF 96-bit nonce used by XChaCha20.
fn derive_subkey_and_nonce(key: &[u8; 32], nonce: &[u8; 24]) -> ([u8; 32], [u8; 12]) {
    let mut nonce16 = [0u8; 16];
    nonce16.copy_from_slice(&nonce[..16]);
    let subkey = hchacha20(key, &nonce16);

    let mut nonce12 = [0u8; 12];
    nonce12[4..].copy_from_slice(&nonce[16..24]);
    (subkey, nonce12)
}

/// XORs `data` in place with the XChaCha20 keystream starting at `counter`.
///
/// Equivalent to ChaCha20 under the HChaCha20-derived subkey with the
/// 96-bit nonce `0x00000000 || nonce[16..24]`. Counter handling and length
/// behavior match [`chacha20_xor`].
pub fn xchacha20_xor(key: &[u8; 32], counter: u32, nonce: &[u8; 24], data: &mut [u8]) {
    let (subkey, nonce12) = derive_subkey_and_nonce(key, nonce);
    chacha20_xor(&subkey, counter, &nonce12, data);
}

/// One-shot XChaCha20-Poly1305 AEAD (draft-irtf-cfrg-xchacha).
#[derive(Clone, Copy, Debug)]
pub struct XChaCha20Poly1305;

impl XChaCha20Poly1305 {
    /// Encrypts `plaintext` and returns `ciphertext || tag`.
    pub fn encrypt(
        key: &[u8; 32],
        nonce: &[u8; 24],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, AeadError> {
        encrypt(key, nonce, aad, plaintext)
    }

    /// Verifies the tag in constant time and decrypts `ciphertext || tag`.
    pub fn decrypt(
        key: &[u8; 32],
        nonce: &[u8; 24],
        aad: &[u8],
        ciphertext_and_tag: &[u8],
    ) -> Result<Vec<u8>, AeadError> {
        decrypt(key, nonce, aad, ciphertext_and_tag)
    }
}

/// Encrypts `plaintext` with XChaCha20-Poly1305 and returns
/// `ciphertext || tag`.
///
/// Errors are the same as [`crate::aead::encrypt`].
pub fn encrypt(
    key: &[u8; 32],
    nonce: &[u8; 24],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, AeadError> {
    let (subkey, nonce12) = derive_subkey_and_nonce(key, nonce);
    aead::encrypt(&subkey, &nonce12, aad, plaintext)
}

/// Verifies and decrypts `ciphertext_and_tag` (`ciphertext || tag`) with
/// XChaCha20-Poly1305.
///
/// Errors are the same as [`crate::aead::decrypt`].
pub fn decrypt(
    key: &[u8; 32],
    nonce: &[u8; 24],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Result<Vec<u8>, AeadError> {
    let (subkey, nonce12) = derive_subkey_and_nonce(key, nonce);
    aead::decrypt(&subkey, &nonce12, aad, ciphertext_and_tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_hex(s: &str) -> Vec<u8> {
        let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(compact.len() % 2 == 0);
        let bytes = compact.as_bytes();
        let mut out = Vec::with_capacity(compact.len() / 2);
        for i in (0..compact.len()).step_by(2) {
            let hi = (bytes[i] as char).to_digit(16).expect("hex") as u8;
            let lo = (bytes[i + 1] as char).to_digit(16).expect("hex") as u8;
            out.push((hi << 4) | lo);
        }
        out
    }

    fn hex_encode(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use core::fmt::Write as _;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    fn array32(hex: &str) -> [u8; 32] {
        let bytes = decode_hex(hex);
        assert_eq!(bytes.len(), 32);
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        out
    }

    fn array24(hex: &str) -> [u8; 24] {
        let bytes = decode_hex(hex);
        assert_eq!(bytes.len(), 24);
        let mut out = [0u8; 24];
        out.copy_from_slice(&bytes);
        out
    }

    const SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

    #[test]
    fn hchacha20_draft_section_2_2_1_vector() {
        let key = array32("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let nonce = decode_hex("000000090000004a0000000031415927");
        let nonce16: [u8; 16] = nonce.try_into().expect("16-byte nonce");
        assert_eq!(
            hex_encode(&hchacha20(&key, &nonce16)),
            "82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc"
        );
    }

    #[test]
    fn xchacha20_poly1305_draft_appendix_a_3_1_vector() {
        let key = array32(
            "80 81 82 83 84 85 86 87 88 89 8a 8b 8c 8d 8e 8f
             90 91 92 93 94 95 96 97 98 99 9a 9b 9c 9d 9e 9f",
        );
        let nonce = array24("40 41 42 43 44 45 46 47 48 49 4a 4b 4c 4d 4e 4f 50 51 52 53 54 55 56 57");
        let aad = decode_hex("50 51 52 53 c0 c1 c2 c3 c4 c5 c6 c7");
        let expected_ct = decode_hex(
            "bd 6d 17 9d 3e 83 d4 3b 95 76 57 94 93 c0 e9 39
             57 2a 17 00 25 2b fa cc be d2 90 2c 21 39 6c bb
             73 1c 7f 1b 0b 4a a6 44 0b f3 a8 2f 4e da 7e 39
             ae 64 c6 70 8c 54 c2 16 cb 96 b7 2e 12 13 b4 52
             2f 8c 9b a4 0d b5 d9 45 b1 1b 69 b9 82 c1 bb 9e
             3f 3f ac 2b c3 69 48 8f 76 b2 38 35 65 d3 ff f9
             21 f9 66 4c 97 63 7d a9 76 88 12 f6 15 c6 8b 13
             b5 2e",
        );
        let expected_tag = decode_hex("c0 87 59 24 c1 c7 98 79 47 de af d8 78 0a cf 49");

        let mut expected = expected_ct.clone();
        expected.extend_from_slice(&expected_tag);

        let produced =
            XChaCha20Poly1305::encrypt(&key, &nonce, &aad, SUNSCREEN).expect("encrypt");
        assert_eq!(produced.len(), SUNSCREEN.len() + TAG_LEN_X);
        assert_eq!(produced, expected);

        let plaintext = XChaCha20Poly1305::decrypt(&key, &nonce, &aad, &produced).expect("decrypt");
        assert_eq!(plaintext, SUNSCREEN);
    }

    #[test]
    fn xchacha20_poly1305_roundtrip_various_lengths() {
        let key = array32("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let nonce = array24("000102030405060708090a0b0c0d0e0f1011121314151617");
        for pt_len in [0usize, 1, 15, 16, 17, 63, 64, 65, 127, 128, 129, 1000] {
            for aad_len in [0usize, 1, 15, 16, 17, 31] {
                let pt: Vec<u8> = (0..pt_len).map(|i| (i as u8).wrapping_mul(31)).collect();
                let aad: Vec<u8> = (0..aad_len).map(|i| (i as u8) ^ 0x5a).collect();
                let ct = encrypt(&key, &nonce, &aad, &pt).expect("encrypt");
                assert_eq!(ct.len(), pt.len() + TAG_LEN_X);
                let back = decrypt(&key, &nonce, &aad, &ct).expect("decrypt");
                assert_eq!(back, pt, "pt_len={pt_len} aad_len={aad_len}");
                // Ciphertext must differ from plaintext whenever non-empty.
                if pt_len > 0 {
                    assert_ne!(&ct[..pt_len], &pt[..]);
                }
            }
        }
    }

    #[test]
    fn xchacha20_poly1305_rejects_tampering() {
        let key = array32("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let nonce = array24("000102030405060708090a0b0c0d0e0f1011121314151617");
        let aad = b"header";
        let pt = b"attack at dawn, bring sunscreen";
        let ct = encrypt(&key, &nonce, aad, pt).expect("encrypt");

        // Flip a ciphertext byte.
        let mut bad_ct = ct.clone();
        bad_ct[0] ^= 0x01;
        assert_eq!(
            decrypt(&key, &nonce, aad, &bad_ct),
            Err(AeadError::AuthenticationFailed)
        );

        // Flip a tag byte.
        let mut bad_tag = ct.clone();
        let last = bad_tag.len() - 1;
        bad_tag[last] ^= 0x80;
        assert_eq!(
            decrypt(&key, &nonce, aad, &bad_tag),
            Err(AeadError::AuthenticationFailed)
        );

        // Wrong AAD.
        assert_eq!(
            decrypt(&key, &nonce, b"other", &ct),
            Err(AeadError::AuthenticationFailed)
        );

        // Wrong nonce.
        let mut other_nonce = nonce;
        other_nonce[23] ^= 0x01;
        assert_eq!(
            decrypt(&key, &other_nonce, aad, &ct),
            Err(AeadError::AuthenticationFailed)
        );

        // Wrong key.
        let mut other_key = key;
        other_key[0] ^= 0x01;
        assert_eq!(
            decrypt(&other_key, &nonce, aad, &ct),
            Err(AeadError::AuthenticationFailed)
        );

        // Truncated ciphertext (shorter than tag).
        assert_eq!(
            decrypt(&key, &nonce, aad, &ct[..TAG_LEN_X - 1]),
            Err(AeadError::CiphertextTooShort)
        );
        assert_eq!(
            decrypt(&key, &nonce, aad, &[]),
            Err(AeadError::CiphertextTooShort)
        );
    }

    #[test]
    fn xchacha20_poly1305_every_nonce_byte_matters() {
        let key = array32("101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f");
        let nonce = array24("202122232425262728292a2b2c2d2e2f3031323334353637");
        let aad = b"";
        let pt = b"nonce sensitivity check";
        let base = encrypt(&key, &nonce, aad, pt).expect("encrypt");
        for i in 0..NONCE_LEN {
            let mut n = nonce;
            n[i] ^= 0x01;
            let ct = encrypt(&key, &n, aad, pt).expect("encrypt");
            assert_ne!(ct, base, "nonce byte {i} must affect ciphertext/tag");
        }
    }

    #[test]
    fn xchacha20_stream_matches_chacha20_under_derived_subkey() {
        let key = array32("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
        let nonce = array24("404142434445464748494a4b4c4d4e4f5051525354555657");
        let mut nonce16 = [0u8; 16];
        nonce16.copy_from_slice(&nonce[..16]);
        let subkey = hchacha20(&key, &nonce16);
        let mut nonce12 = [0u8; 12];
        nonce12[4..].copy_from_slice(&nonce[16..24]);

        let mut data: Vec<u8> = (0..200u8).collect();
        let mut via_x = data.clone();
        let mut via_c = data.clone();
        xchacha20_xor(&key, 7, &nonce, &mut via_x);
        chacha20_xor(&subkey, 7, &nonce12, &mut via_c);
        assert_eq!(via_x, via_c);

        // Applying the same stream twice restores the input.
        xchacha20_xor(&key, 7, &nonce, &mut via_x);
        assert_eq!(via_x, data);
        data.truncate(0);
    }
}
