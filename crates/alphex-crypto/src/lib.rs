//! `alphex-crypto` — dependency-free, host-testable initial crypto core.
//!
//! # Status (read this before using)
//!
//! This crate is a **scaffold**, not production-hardened cryptography.
//!
//! - SHA-256, SHA-512, HMAC-SHA-256, HKDF-SHA-256, ChaCha20, Poly1305,
//!   one-shot ChaCha20-Poly1305 AEAD (RFC 8439), XChaCha20-Poly1305 AEAD
//!   (draft-irtf-cfrg-xchacha), BLAKE3 (plain, keyed, key derivation, XOF),
//!   X25519 key agreement (RFC 7748), Ed25519 signatures (RFC 8032), and
//!   constant-time equality are implemented from the public specifications
//!   using safe Rust only.
//! - Known-answer tests cover the official FIPS 180-4, RFC 4231, RFC 5869,
//!   RFC 8439, draft-irtf-cfrg-xchacha, RFC 7748, RFC 8032, and BLAKE3
//!   reference vectors listed in the test modules.
//! - **Side channels:** an internal review (January 2027) inspected every
//!   module for secret-dependent branches, secret-dependent table
//!   indexing, early returns on secrets, and non-constant-time
//!   comparisons, and fixed the issues it found (see the module-level
//!   "Side-channel review" notes). This is an engineering review by the
//!   project, **not** a formal or independent side-channel audit, and no
//!   constant-time guarantee is claimed: the safe-Rust code relies on
//!   typical compiler codegen (masked selects, fixed-trip loops) that is
//!   not verified at the assembly level, and there is no defense against
//!   power, electromagnetic, or cache-probing attacks.
//! - **Fuzzing/properties:** deterministic property tests (in-crate PRNG,
//!   no dependencies) cover streaming/one-shot equivalence, AEAD
//!   roundtrips with every-byte tamper rejection, nonce uniqueness
//!   effects, X25519 commutativity/clamping/low-order behavior, Ed25519
//!   sign/verify over many seeds plus mutation rejection, and BLAKE3
//!   mode/XOF consistency. These are deterministic property tests, not a
//!   coverage-guided fuzzing campaign.
//! - **Performance:** an internal-only microbenchmark baseline exists in
//!   `benchmarks/CRYPTO-BASELINE.md` (single host, no comparison to other
//!   implementations, no superiority claims).
//! - `constant_time_eq` is best-effort and uses `core::hint::black_box`,
//!   not a formally verified technique. The AEADs are one-shot only and
//!   cap inputs at [`aead::MAX_PLAINTEXT_LEN`] (64 MiB).
//! - All six Blood domain suites (`sha256`, `ed25519`, `x25519`,
//!   `chacha20poly1305`, `xchacha20poly1305`, `blake3`) are reported as
//!   `Implemented` by [`blood_crypto_suites`].
//!
//! Production deployments must replace or independently verify these
//! primitives with reviewed, audited crates before relying on them for
//! confidentiality, integrity, or authentication. Prefer reviewed crates
//! such as those from the RustCrypto project for production cryptography.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod aead;
pub mod blake3;
pub mod chacha20;
pub mod ct;
pub mod ed25519;
pub mod hkdf;
pub mod hmac;
pub mod poly1305;
pub mod sha256;
pub mod sha512;
pub mod suite;
pub mod x25519;
pub mod xchacha20;

#[cfg(test)]
mod property_tests;

pub use aead::{
    decrypt, encrypt, AeadError, ChaCha20Poly1305, KEY_LEN, MAX_PLAINTEXT_LEN, NONCE_LEN, TAG_LEN,
};
pub use blake3::{
    blake3, blake3_derive_key, blake3_keyed, blake3_xof, Blake3, BLOCK_LEN as BLAKE3_BLOCK_LEN,
    CHUNK_LEN as BLAKE3_CHUNK_LEN, KEY_LEN as BLAKE3_KEY_LEN, OUT_LEN as BLAKE3_OUT_LEN,
};
pub use chacha20::{chacha20_block, chacha20_xor};
pub use ct::constant_time_eq;
pub use ed25519::{public_key, sign, verify};
pub use hkdf::{hkdf_expand, hkdf_extract, hkdf_sha256, HkdfError, HASH_LEN, MAX_OKM_LEN};
pub use hmac::{hmac_sha256, HmacSha256, BLOCK_SIZE, MAC_SIZE};
pub use poly1305::{poly1305_mac, Poly1305};
pub use sha256::{sha256, Sha256};
pub use sha512::{sha512, Sha512};
pub use x25519::{x25519, x25519_base};
pub use xchacha20::{hchacha20, xchacha20_xor, XChaCha20Poly1305};
pub use suite::{
    all_suites_implemented, blood_crypto_suites, suite_status, unimplemented_suites,
    CryptoSuiteStatus, SuiteStatus,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_encode(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use core::fmt::Write as _;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    fn hex_decode(s: &str) -> Vec<u8> {
        let s = s.trim();
        assert!(s.len() % 2 == 0, "hex input must have even length");
        let mut out = Vec::with_capacity(s.len() / 2);
        let bytes = s.as_bytes();
        for i in (0..s.len()).step_by(2) {
            let hi = (bytes[i] as char).to_digit(16).expect("valid hex") as u8;
            let lo = (bytes[i + 1] as char).to_digit(16).expect("valid hex") as u8;
            out.push((hi << 4) | lo);
        }
        out
    }

    fn sha256_hex(data: &[u8]) -> String {
        hex_encode(&sha256(data))
    }

    // ------------------------------------------------------------------
    // SHA-256 (FIPS 180-4 known-answer vectors)
    // ------------------------------------------------------------------

    #[test]
    fn sha256_empty_vector() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn sha256_abc_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha256_448_bit_two_block_vector() {
        // NIST CAVS / FIPS 180-4 example: 448-bit (56-byte) message, two blocks.
        let msg = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(msg.len(), 56);
        assert_eq!(
            sha256_hex(msg),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sha256_896_bit_two_block_vector() {
        let msg = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
        assert_eq!(msg.len(), 112);
        assert_eq!(
            sha256_hex(msg),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
    }

    #[test]
    fn sha256_million_a_vector() {
        let data = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&data),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn sha256_streaming_matches_oneshot_across_boundaries() {
        // Exercise lengths around the 55/56/63/64/65-byte padding and block
        // boundaries, plus multi-block data, with several chunk sizes.
        let data: Vec<u8> = (0..300u32).map(|i| (i.wrapping_mul(37) ^ 0x5a) as u8).collect();
        for len in [0usize, 1, 3, 54, 55, 56, 57, 63, 64, 65, 119, 120, 127, 128, 129, 255, 256, 300] {
            let expected = sha256(&data[..len]);
            for chunk_size in [1usize, 2, 3, 7, 13, 31, 64, 100] {
                let mut h = Sha256::new();
                for chunk in data[..len].chunks(chunk_size) {
                    h.update(chunk);
                }
                assert_eq!(h.finalize(), expected, "len={len} chunk_size={chunk_size}");
            }
        }
    }

    #[test]
    fn sha256_empty_updates_do_not_change_digest() {
        let mut h = Sha256::new();
        h.update(&[]);
        h.update(b"a");
        h.update(&[]);
        h.update(b"bc");
        h.update(&[]);
        assert_eq!(
            hex_encode(&h.finalize()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha256_clone_matches_original() {
        let mut h = Sha256::new();
        h.update(b"prefix-");
        let mut clone = h.clone();
        h.update(b"one");
        clone.update(b"two");
        assert_eq!(h.finalize(), sha256(b"prefix-one"));
        assert_eq!(clone.finalize(), sha256(b"prefix-two"));
    }

    // ------------------------------------------------------------------
    // HMAC-SHA-256 (RFC 4231 test cases)
    // ------------------------------------------------------------------

    #[test]
    fn hmac_rfc4231_test_case_1() {
        let key = [0x0bu8; 20];
        let mac = hmac_sha256(&key, b"Hi There");
        assert_eq!(
            hex_encode(&mac),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn hmac_rfc4231_test_case_2() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex_encode(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn hmac_rfc4231_test_case_3() {
        let key = [0xaau8; 20];
        let data = [0xddu8; 50];
        let mac = hmac_sha256(&key, &data);
        assert_eq!(
            hex_encode(&mac),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );
    }

    #[test]
    fn hmac_rfc4231_test_case_4() {
        let key: Vec<u8> = (1u8..=25).collect();
        let data = [0xcdu8; 50];
        let mac = hmac_sha256(&key, &data);
        assert_eq!(
            hex_encode(&mac),
            "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b"
        );
    }

    #[test]
    fn hmac_rfc4231_test_case_6_long_key() {
        let key = [0xaau8; 131];
        let mac = hmac_sha256(&key, b"Test Using Larger Than Block-Size Key - Hash Key First");
        assert_eq!(
            hex_encode(&mac),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn hmac_rfc4231_test_case_7_long_key_and_data() {
        let key = [0xaau8; 131];
        let data = b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.";
        let mac = hmac_sha256(&key, data);
        assert_eq!(
            hex_encode(&mac),
            "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"
        );
    }

    #[test]
    fn hmac_streaming_matches_oneshot() {
        let key = b"streaming-key";
        let data: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
        let expected = hmac_sha256(key, &data);

        let mut mac = HmacSha256::new(key);
        mac.update(&[]);
        for chunk in data.chunks(7) {
            mac.update(chunk);
        }
        assert_eq!(mac.finalize(), expected);
    }

    #[test]
    fn hmac_key_exactly_block_size_is_not_hashed() {
        // A 64-byte key is used directly; behavior is still well-defined and
        // must match the one-shot implementation used to produce the vector.
        let key = [0x42u8; 64];
        let direct = hmac_sha256(&key, b"block-size-boundary");
        let mut manual_inner = Sha256::new();
        let ipad: Vec<u8> = key.iter().map(|b| b ^ 0x36).collect();
        manual_inner.update(&ipad);
        manual_inner.update(b"block-size-boundary");
        let inner = manual_inner.finalize();
        let mut manual_outer = Sha256::new();
        let opad: Vec<u8> = key.iter().map(|b| b ^ 0x5c).collect();
        manual_outer.update(&opad);
        manual_outer.update(&inner);
        assert_eq!(direct, manual_outer.finalize());
    }

    // ------------------------------------------------------------------
    // HKDF-SHA-256 (RFC 5869 test cases)
    // ------------------------------------------------------------------

    #[test]
    fn hkdf_rfc5869_test_case_1() {
        let ikm = [0x0bu8; 22];
        let salt = hex_decode("000102030405060708090a0b0c");
        let info = hex_decode("f0f1f2f3f4f5f6f7f8f9");

        let (prk, okm) = hkdf_sha256(Some(&salt), &ikm, &info, 42).expect("valid length");
        assert_eq!(
            hex_encode(&prk),
            "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5"
        );
        assert_eq!(
            hex_encode(&okm),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }

    #[test]
    fn hkdf_rfc5869_test_case_2() {
        let ikm = hex_decode(
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\
             202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f\
             404142434445464748494a4b4c4d4e4f",
        );
        let salt = hex_decode(
            "606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f\
             808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f\
             a0a1a2a3a4a5a6a7a8a9aaabacadaeaf",
        );
        let info = hex_decode(
            "b0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecf\
             d0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeef\
             f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff",
        );

        let (prk, okm) = hkdf_sha256(Some(&salt), &ikm, &info, 82).expect("valid length");
        assert_eq!(
            hex_encode(&prk),
            "06a6b88c5853361a06104c9ceb35b45cef760014904671014a193f40c15fc244"
        );
        assert_eq!(
            hex_encode(&okm),
            "b11e398dc80327a1c8e7f78c596a49344f012eda2d4efad8a050cc4c19afa97c\
             59045a99cac7827271cb41c65e590e09da3275600c2f09b8367793a9aca3db71\
             cc30c58179ec3e87c14c01d5c1f3434f1d87"
        );
    }

    #[test]
    fn hkdf_rfc5869_test_case_3_empty_salt_and_info() {
        let ikm = [0x0bu8; 22];

        let (prk_none, okm_none) = hkdf_sha256(None, &ikm, &[], 42).expect("valid length");
        let (prk_empty, okm_empty) = hkdf_sha256(Some(&[]), &ikm, &[], 42).expect("valid length");

        assert_eq!(prk_none, prk_empty);
        assert_eq!(okm_none, okm_empty);
        assert_eq!(
            hex_encode(&prk_none),
            "19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04"
        );
        assert_eq!(
            hex_encode(&okm_none),
            "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"
        );
    }

    #[test]
    fn hkdf_zero_length_and_max_length_ok() {
        let prk = hkdf_extract(Some(b"salt"), b"ikm");
        assert!(hkdf_expand(&prk, b"info", 0).expect("zero ok").is_empty());

        let max_okm = hkdf_expand(&prk, b"info", MAX_OKM_LEN).expect("max ok");
        assert_eq!(max_okm.len(), MAX_OKM_LEN);

        // Deterministic prefix property: shorter output is a prefix of longer.
        let short = hkdf_expand(&prk, b"info", 100).expect("short ok");
        assert_eq!(&max_okm[..100], &short[..]);
    }

    #[test]
    fn hkdf_rejects_too_long_output() {
        let prk = hkdf_extract(None, b"ikm");
        assert_eq!(
            hkdf_expand(&prk, b"info", MAX_OKM_LEN + 1),
            Err(HkdfError::OutputTooLong)
        );
        assert_eq!(
            hkdf_sha256(None, b"ikm", b"info", usize::MAX),
            Err(HkdfError::OutputTooLong)
        );
    }

    // ------------------------------------------------------------------
    // Constant-time equality
    // ------------------------------------------------------------------

    #[test]
    fn constant_time_eq_basic_cases() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"identical", b"identical"));
        assert!(!constant_time_eq(b"identical", b"identicaX"));
        assert!(!constant_time_eq(b"short", b"longer"));
        assert!(!constant_time_eq(b"", b"x"));
    }

    #[test]
    fn constant_time_eq_detects_single_bit_flips() {
        let base = [0x5au8; 64];
        assert!(constant_time_eq(&base, &base));
        for i in 0..base.len() {
            for bit in 0..8u8 {
                let mut other = base;
                other[i] ^= 1 << bit;
                assert!(!constant_time_eq(&base, &other), "byte {i} bit {bit}");
            }
        }
    }

    #[test]
    fn constant_time_eq_handles_different_lengths_with_shared_prefix() {
        let a = vec![0x11u8; 100];
        let mut b = a.clone();
        b.push(0x22);
        assert!(!constant_time_eq(&a, &b));
        assert!(!constant_time_eq(&b, &a));
    }

    // ------------------------------------------------------------------
    // Crypto suite status table
    // ------------------------------------------------------------------

    #[test]
    fn suite_table_reports_all_six_suites_implemented() {
        for name in [
            "sha256",
            "ed25519",
            "x25519",
            "chacha20poly1305",
            "xchacha20poly1305",
            "blake3",
        ] {
            assert_eq!(
                suite_status(name),
                Some(SuiteStatus::Implemented),
                "suite {name} must be Implemented"
            );
        }
        assert_eq!(suite_status("unknown-suite"), None);
    }

    #[test]
    fn suite_table_has_no_unimplemented_entries_and_helpers_work() {
        let table = blood_crypto_suites();
        assert_eq!(table.len(), 6);
        for entry in table {
            assert!(!entry.suite.is_empty());
            assert!(!entry.note.is_empty());
        }
        assert!(unimplemented_suites().is_empty());
        assert!(all_suites_implemented());
        assert_eq!(SuiteStatus::Implemented.as_str(), "implemented");
        assert_eq!(SuiteStatus::NotImplemented.as_str(), "not_implemented");
        assert!(SuiteStatus::Implemented.is_implemented());
        assert!(!SuiteStatus::NotImplemented.is_implemented());
    }

    #[test]
    fn root_re_exports_work_for_new_suites() {
        // XChaCha20-Poly1305 re-export smoke test.
        let key = [7u8; 32];
        let nonce = [9u8; 24];
        let ct = XChaCha20Poly1305::encrypt(&key, &nonce, b"aad", b"hello").expect("encrypt");
        let pt = XChaCha20Poly1305::decrypt(&key, &nonce, b"aad", &ct).expect("decrypt");
        assert_eq!(pt, b"hello");
        let mut stream = *b"hello";
        xchacha20_xor(&key, 0, &nonce, &mut stream);
        assert_ne!(&stream, b"hello");
        let _subkey = hchacha20(&key, &[0u8; 16]);

        // BLAKE3 re-export smoke test.
        assert_eq!(
            hex_encode(&blake3(b"abc")),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        let mut hasher = Blake3::new_keyed(&[3u8; 32]);
        hasher.update(b"message");
        assert_eq!(hasher.finalize(), blake3_keyed(&[3u8; 32], b"message"));
        assert_eq!(
            blake3_derive_key("ctx", b"material"),
            Blake3::new_derive_key("ctx").update(b"material").finalize()
        );
        let mut out = [0u8; 48];
        blake3_xof(b"x", &mut out);
        assert_eq!(&out[..32], &blake3(b"x"));
    }

    // ------------------------------------------------------------------
    // Robustness
    // ------------------------------------------------------------------

    #[test]
    fn large_inputs_do_not_panic_and_are_consistent() {
        // Deterministic non-trivial data across many blocks, hashed both ways.
        let data: Vec<u8> = (0..10_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        let one_shot = sha256(&data);
        let mut streaming = Sha256::new();
        for chunk in data.chunks(17) {
            streaming.update(chunk);
        }
        assert_eq!(one_shot, streaming.finalize());
    }
}
