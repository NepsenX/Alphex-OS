//! ChaCha20-Poly1305 AEAD (RFC 8439).
//!
//! Status: reference-style, one-shot implementation for tests and
//! scaffolding. It has not been formally side-channel audited or production
//! hardened; prefer a reviewed crate for production use.
//!
//! Side-channel review (January 2027, internal): all error paths branch
//! only on public data (input and AAD lengths); the tag comparison in
//! [`decrypt`] uses [`crate::ct::constant_time_eq`], which scans the full
//! tag without short-circuiting; and plaintext is only produced after the
//! tag check passes. Remaining, documented risks: the one-time Poly1305
//! key and keystream material live in stack/heap buffers that are zeroed
//! only best-effort (Rust gives no guarantee the compiler will not elide
//! those writes, and copies may persist in registers or stale stack), and
//! no defense against power, electromagnetic, or cache-probing attacks is
//! provided.
//!
//! The API uses fixed-size key and nonce arrays (`[u8; 32]` and
//! `[u8; 12]`), so key/nonce length errors are prevented at compile time and
//! have no runtime error variants.

use crate::chacha20::{chacha20_block, chacha20_xor};
use crate::ct::constant_time_eq;
use crate::poly1305::Poly1305;

/// ChaCha20-Poly1305 key length in bytes.
pub const KEY_LEN: usize = 32;
/// ChaCha20-Poly1305 nonce length in bytes (IETF 96-bit nonce).
pub const NONCE_LEN: usize = 12;
/// Poly1305 authentication tag length in bytes.
pub const TAG_LEN: usize = 16;

/// Maximum plaintext/ciphertext length accepted by the scaffold AEAD API:
/// 64 MiB.
///
/// RFC 8439 allows up to `(2^32 - 1) * 64` bytes (about 256 GiB), but this
/// scaffold caps inputs at 64 MiB to bound allocation and counter use.
pub const MAX_PLAINTEXT_LEN: usize = 64 * 1024 * 1024;

/// Errors returned by the one-shot AEAD operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AeadError {
    /// The input passed to [`decrypt`] is shorter than the 16-byte tag.
    CiphertextTooShort,
    /// The authentication tag did not match; no plaintext is returned.
    AuthenticationFailed,
    /// The plaintext or ciphertext exceeds [`MAX_PLAINTEXT_LEN`].
    MessageTooLarge,
}

impl core::fmt::Display for AeadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let msg = match self {
            AeadError::CiphertextTooShort => "ciphertext shorter than authentication tag",
            AeadError::AuthenticationFailed => "authentication failed",
            AeadError::MessageTooLarge => "message exceeds maximum supported length",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for AeadError {}

/// One-shot ChaCha20-Poly1305 AEAD (RFC 8439 section 2.8).
#[derive(Clone, Copy, Debug)]
pub struct ChaCha20Poly1305;

impl ChaCha20Poly1305 {
    /// Encrypts `plaintext` and returns `ciphertext || tag`.
    ///
    /// Allocates a fresh `Vec` of length `plaintext.len() + 16`.
    pub fn encrypt(
        key: &[u8; 32],
        nonce: &[u8; 12],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, AeadError> {
        encrypt(key, nonce, aad, plaintext)
    }

    /// Verifies the tag and decrypts `ciphertext_and_tag`.
    ///
    /// The tag is checked in constant time before the ciphertext is
    /// decrypted or returned.
    pub fn decrypt(
        key: &[u8; 32],
        nonce: &[u8; 12],
        aad: &[u8],
        ciphertext_and_tag: &[u8],
    ) -> Result<Vec<u8>, AeadError> {
        decrypt(key, nonce, aad, ciphertext_and_tag)
    }
}

fn compute_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; TAG_LEN] {
    // One-time Poly1305 key is the first 32 bytes of ChaCha20 block 0.
    let mut block0 = chacha20_block(key, 0, nonce);
    let mut poly_key = [0u8; 32];
    poly_key.copy_from_slice(&block0[..32]);

    let mut mac = Poly1305::new(&poly_key);
    mac.update(aad);
    let aad_pad = (16 - (aad.len() % 16)) % 16;
    if aad_pad > 0 {
        mac.update(&[0u8; 16][..aad_pad]);
    }
    mac.update(ciphertext);
    let ct_pad = (16 - (ciphertext.len() % 16)) % 16;
    if ct_pad > 0 {
        mac.update(&[0u8; 16][..ct_pad]);
    }

    let aad_len = (aad.len() as u64).to_le_bytes();
    let ct_len = (ciphertext.len() as u64).to_le_bytes();
    mac.update(&aad_len);
    mac.update(&ct_len);

    let tag = mac.finalize();

    // Best-effort scrubbing of the one-time key material and of the
    // keystream block it was taken from. `black_box` discourages the
    // optimizer from eliding the writes; this is still not a guarantee
    // (copies may persist in registers or stale stack), see the module
    // documentation.
    poly_key.fill(0);
    block0.fill(0);
    core::hint::black_box((&poly_key, &block0));
    tag
}

/// Encrypts `plaintext` with ChaCha20-Poly1305 and returns
/// `ciphertext || tag`.
///
/// Returns [`AeadError::MessageTooLarge`] when `plaintext` is longer than
/// [`MAX_PLAINTEXT_LEN`].
pub fn encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, AeadError> {
    if plaintext.len() > MAX_PLAINTEXT_LEN {
        return Err(AeadError::MessageTooLarge);
    }
    if u64::try_from(aad.len()).is_err() {
        return Err(AeadError::MessageTooLarge);
    }

    let out_len = plaintext
        .len()
        .checked_add(TAG_LEN)
        .ok_or(AeadError::MessageTooLarge)?;
    let mut out = Vec::with_capacity(out_len);
    out.extend_from_slice(plaintext);

    // ChaCha20 encryption starts at block counter 1.
    chacha20_xor(key, 1, nonce, &mut out);

    let tag = compute_tag(key, nonce, aad, &out);
    out.extend_from_slice(&tag);

    debug_assert_eq!(out.len(), out_len);
    Ok(out)
}

/// Verifies and decrypts `ciphertext_and_tag` (`ciphertext || tag`).
///
/// Returns [`AeadError::CiphertextTooShort`] if the input is shorter than
/// the 16-byte tag, [`AeadError::MessageTooLarge`] if the ciphertext exceeds
/// [`MAX_PLAINTEXT_LEN`], and [`AeadError::AuthenticationFailed`] if the tag
/// does not match. Plaintext is only produced after successful, constant-time
/// tag verification.
pub fn decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Result<Vec<u8>, AeadError> {
    if ciphertext_and_tag.len() < TAG_LEN {
        return Err(AeadError::CiphertextTooShort);
    }
    if u64::try_from(aad.len()).is_err() {
        return Err(AeadError::MessageTooLarge);
    }

    let ct_len = ciphertext_and_tag.len() - TAG_LEN;
    if ct_len > MAX_PLAINTEXT_LEN {
        return Err(AeadError::MessageTooLarge);
    }

    let (ciphertext, provided_tag) = ciphertext_and_tag.split_at(ct_len);
    let expected_tag = compute_tag(key, nonce, aad, ciphertext);

    if !constant_time_eq(provided_tag, &expected_tag) {
        return Err(AeadError::AuthenticationFailed);
    }

    let mut plaintext = ciphertext.to_vec();
    chacha20_xor(key, 1, nonce, &mut plaintext);
    Ok(plaintext)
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

    fn array32(hex: &str) -> [u8; 32] {
        let bytes = decode_hex(hex);
        assert_eq!(bytes.len(), 32);
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        out
    }

    fn array12(hex: &str) -> [u8; 12] {
        let bytes = decode_hex(hex);
        assert_eq!(bytes.len(), 12);
        let mut out = [0u8; 12];
        out.copy_from_slice(&bytes);
        out
    }

    const SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

    #[test]
    fn rfc8439_section_2_8_2_aead_vector() {
        let key = array32(
            "80 81 82 83 84 85 86 87 88 89 8a 8b 8c 8d 8e 8f
             90 91 92 93 94 95 96 97 98 99 9a 9b 9c 9d 9e 9f",
        );
        let nonce = array12("07 00 00 00 40 41 42 43 44 45 46 47");
        let aad = decode_hex("50 51 52 53 c0 c1 c2 c3 c4 c5 c6 c7");

        let ciphertext = decode_hex(
            "d3 1a 8d 34 64 8e 60 db 7b 86 af bc 53 ef 7e c2
             a4 ad ed 51 29 6e 08 fe a9 e2 b5 a7 36 ee 62 d6
             3d be a4 5e 8c a9 67 12 82 fa fb 69 da 92 72 8b
             1a 71 de 0a 9e 06 0b 29 05 d6 a5 b6 7e cd 3b 36
             92 dd bd 7f 2d 77 8b 8c 98 03 ae e3 28 09 1b 58
             fa b3 24 e4 fa d6 75 94 55 85 80 8b 48 31 d7 bc
             3f f4 de f0 8e 4b 7a 9d e5 76 d2 65 86 ce c6 4b
             61 16",
        );
        let tag = decode_hex("1a e1 0b 59 4f 09 e2 6a 7e 90 2e cb d0 60 06 91");

        let mut expected = ciphertext.clone();
        expected.extend_from_slice(&tag);

        let produced = ChaCha20Poly1305::encrypt(&key, &nonce, &aad, SUNSCREEN).expect("encrypt");
        assert_eq!(produced.len(), SUNSCREEN.len() + TAG_LEN);
        assert_eq!(produced, expected);

        let plaintext = ChaCha20Poly1305::decrypt(&key, &nonce, &aad, &produced).expect("decrypt");
        assert_eq!(plaintext, SUNSCREEN);
    }

    #[test]
    fn rfc8439_appendix_a_5_aead_decrypt_vector() {
        let key = array32(
            "1c 92 40 a5 eb 55 d3 8a f3 33 88 86 04 f6 b5 f0
             47 39 17 c1 40 2b 80 09 9d ca 5c bc 20 70 75 c0",
        );
        let nonce = array12("00 00 00 00 01 02 03 04 05 06 07 08");
        let aad = decode_hex("f3 33 88 86 00 00 00 00 00 00 4e 91");
        let mut input = decode_hex(
            "64 a0 86 15 75 86 1a f4 60 f0 62 c7 9b e6 43 bd
             5e 80 5c fd 34 5c f3 89 f1 08 67 0a c7 6c 8c b2
             4c 6c fc 18 75 5d 43 ee a0 9e e9 4e 38 2d 26 b0
             bd b7 b7 3c 32 1b 01 00 d4 f0 3b 7f 35 58 94 cf
             33 2f 83 0e 71 0b 97 ce 98 c8 a8 4a bd 0b 94 81
             14 ad 17 6e 00 8d 33 bd 60 f9 82 b1 ff 37 c8 55
             97 97 a0 6e f4 f0 ef 61 c1 86 32 4e 2b 35 06 38
             36 06 90 7b 6a 7c 02 b0 f9 f6 15 7b 53 c8 67 e4
             b9 16 6c 76 7b 80 4d 46 a5 9b 52 16 cd e7 a4 e9
             90 40 c5 a4 04 33 22 5e e2 82 a1 b0 a0 6c 52 3e
             af 45 34 d7 f8 3f a1 15 5b 00 47 71 8c bc 54 6a
             0d 07 2b 04 b3 56 4e ea 1b 42 22 73 f5 48 27 1a
             0b b2 31 60 53 fa 76 99 19 55 eb d6 31 59 43 4e
             ce bb 4e 46 6d ae 5a 10 73 a6 72 76 27 09 7a 10
             49 e6 17 d9 1d 36 10 94 fa 68 f0 ff 77 98 71 30
             30 5b ea ba 2e da 04 df 99 7b 71 4d 6c 6f 2c 29
             a6 ad 5c b4 02 2b 02 70 9b",
        );
        assert_eq!(input.len(), 265);
        let tag = decode_hex("ee ad 9d 67 89 0c bb 22 39 23 36 fe a1 85 1f 38");
        input.extend_from_slice(&tag);

        let plaintext = ChaCha20Poly1305::decrypt(&key, &nonce, &aad, &input).expect("decrypt");
        assert_eq!(plaintext.len(), 265);

        // Re-encrypting the recovered plaintext must reproduce the input.
        let roundtrip = ChaCha20Poly1305::encrypt(&key, &nonce, &aad, &plaintext).expect("encrypt");
        assert_eq!(roundtrip, input);
    }

    #[test]
    fn empty_plaintext_aad_and_combinations_roundtrip() {
        let key = [0x24u8; 32];
        let nonce = [0x09u8; 12];

        for (aad, plaintext) in [
            (&b""[..], &b""[..]),
            (&b""[..], &b"plaintext only"[..]),
            (&b"aad only"[..], &b""[..]),
            (&b"both present"[..], &b"some plaintext data"[..]),
        ] {
            let sealed = encrypt(&key, &nonce, aad, plaintext).expect("encrypt");
            assert_eq!(sealed.len(), plaintext.len() + TAG_LEN);
            let opened = decrypt(&key, &nonce, aad, &sealed).expect("decrypt");
            assert_eq!(opened, plaintext);
        }
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let key = [0x37u8; 32];
        let nonce = [0x15u8; 12];
        let aad = b"header";
        let plaintext = b"authenticated payload that must not be modified";
        let sealed = encrypt(&key, &nonce, aad, plaintext).expect("encrypt");

        for pos in [0usize, 1, 7, 15, 16, plaintext.len() - 1] {
            let mut tampered = sealed.clone();
            tampered[pos] ^= 0x80;
            assert_eq!(
                decrypt(&key, &nonce, aad, &tampered),
                Err(AeadError::AuthenticationFailed),
                "position {pos}"
            );
        }
    }

    #[test]
    fn tampered_tag_is_rejected() {
        let key = [0x37u8; 32];
        let nonce = [0x15u8; 12];
        let aad = b"header";
        let plaintext = b"authenticated payload";
        let sealed = encrypt(&key, &nonce, aad, plaintext).expect("encrypt");

        for tag_index in 0..TAG_LEN {
            for bit in 0..8u8 {
                let mut tampered = sealed.clone();
                let pos = tampered.len() - TAG_LEN + tag_index;
                tampered[pos] ^= 1 << bit;
                assert_eq!(
                    decrypt(&key, &nonce, aad, &tampered),
                    Err(AeadError::AuthenticationFailed),
                    "tag byte {tag_index} bit {bit}"
                );
            }
        }
    }

    #[test]
    fn tampered_aad_is_rejected() {
        let key = [0x37u8; 32];
        let nonce = [0x15u8; 12];
        let aad = b"associated data block";
        let plaintext = b"payload";
        let sealed = encrypt(&key, &nonce, aad, plaintext).expect("encrypt");

        let mut modified = aad.to_vec();
        modified[0] ^= 1;
        assert_eq!(
            decrypt(&key, &nonce, &modified, &sealed),
            Err(AeadError::AuthenticationFailed)
        );

        let mut extended = aad.to_vec();
        extended.push(0);
        assert_eq!(
            decrypt(&key, &nonce, &extended, &sealed),
            Err(AeadError::AuthenticationFailed)
        );

        assert_eq!(
            decrypt(&key, &nonce, &aad[..aad.len() - 1], &sealed),
            Err(AeadError::AuthenticationFailed)
        );
        assert_eq!(
            decrypt(&key, &nonce, b"", &sealed),
            Err(AeadError::AuthenticationFailed)
        );
    }

    #[test]
    fn wrong_key_and_wrong_nonce_are_rejected() {
        let key = [0x11u8; 32];
        let nonce = [0x22u8; 12];
        let aad = b"aad";
        let plaintext = b"secret message";
        let sealed = encrypt(&key, &nonce, aad, plaintext).expect("encrypt");

        let mut wrong_key = key;
        wrong_key[0] ^= 1;
        assert_eq!(
            decrypt(&wrong_key, &nonce, aad, &sealed),
            Err(AeadError::AuthenticationFailed)
        );

        let mut wrong_nonce = nonce;
        wrong_nonce[11] ^= 1;
        assert_eq!(
            decrypt(&key, &wrong_nonce, aad, &sealed),
            Err(AeadError::AuthenticationFailed)
        );
    }

    #[test]
    fn truncated_and_malformed_inputs_are_rejected() {
        let key = [0x11u8; 32];
        let nonce = [0x22u8; 12];
        let aad = b"aad";
        let plaintext = b"secret message";
        let sealed = encrypt(&key, &nonce, aad, plaintext).expect("encrypt");

        assert_eq!(
            decrypt(&key, &nonce, aad, &[]),
            Err(AeadError::CiphertextTooShort)
        );
        assert_eq!(
            decrypt(&key, &nonce, aad, &sealed[..TAG_LEN - 1]),
            Err(AeadError::CiphertextTooShort)
        );

        // Exactly a tag length but wrong tag bytes.
        assert_eq!(
            decrypt(&key, &nonce, aad, &sealed[..TAG_LEN]),
            Err(AeadError::AuthenticationFailed)
        );

        // Dropping bytes shifts the tag and truncates the ciphertext.
        assert_eq!(
            decrypt(&key, &nonce, aad, &sealed[..sealed.len() - 1]),
            Err(AeadError::AuthenticationFailed)
        );
    }

    #[test]
    fn message_too_large_is_rejected() {
        let key = [0x11u8; 32];
        let nonce = [0x22u8; 12];

        let oversized = vec![0u8; MAX_PLAINTEXT_LEN + 1];
        assert_eq!(
            encrypt(&key, &nonce, b"", &oversized),
            Err(AeadError::MessageTooLarge)
        );
        drop(oversized);

        let oversized_input = vec![0u8; MAX_PLAINTEXT_LEN + TAG_LEN + 1];
        assert_eq!(
            decrypt(&key, &nonce, b"", &oversized_input),
            Err(AeadError::MessageTooLarge)
        );
    }

    #[test]
    fn layout_matches_rfc8439_padding_and_counter_split() {
        // Verify ciphertext equals raw ChaCha20(counter=1) and tag equals a
        // manually padded Poly1305 MAC over aad || pad || ct || pad || lens.
        let key = [0x5au8; 32];
        let nonce = [0xa5u8; 12];

        for (aad_len, pt_len) in [(0usize, 0usize), (1, 0), (15, 16), (16, 17), (17, 31), (32, 32), (33, 100)] {
            let aad: Vec<u8> = (0..aad_len).map(|i| (i * 3 + 1) as u8).collect();
            let plaintext: Vec<u8> = (0..pt_len).map(|i| (i * 7 + 5) as u8).collect();

            let sealed = encrypt(&key, &nonce, &aad, &plaintext).expect("encrypt");
            let (ciphertext, tag) = sealed.split_at(pt_len);

            let mut expected_ct = plaintext.clone();
            chacha20_xor(&key, 1, &nonce, &mut expected_ct);
            assert_eq!(ciphertext, &expected_ct[..], "aad={aad_len} pt={pt_len}");

            let block0 = chacha20_block(&key, 0, &nonce);
            let mut poly_key = [0u8; 32];
            poly_key.copy_from_slice(&block0[..32]);

            let mut mac_input = Vec::new();
            mac_input.extend_from_slice(&aad);
            mac_input.resize(mac_input.len() + (16 - aad.len() % 16) % 16, 0);
            mac_input.extend_from_slice(ciphertext);
            mac_input.resize(mac_input.len() + (16 - ciphertext.len() % 16) % 16, 0);
            mac_input.extend_from_slice(&(aad.len() as u64).to_le_bytes());
            mac_input.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());

            let expected_tag = crate::poly1305::poly1305_mac(&poly_key, &mac_input);
            assert_eq!(tag, &expected_tag[..], "aad={aad_len} pt={pt_len}");
        }
    }
}
