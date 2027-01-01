//! Deterministic property tests for the crypto core.
//!
//! These complement the per-module known-answer vectors with randomized
//! (but fully deterministic and reproducible) properties: streaming vs
//! one-shot equivalence on random splits, AEAD roundtrips with every-byte
//! tamper rejection and nonce sensitivity, X25519 commutativity, clamping
//! equivalence and low-order behavior, Ed25519 sign/verify across many
//! deterministic seeds with mutation rejection, BLAKE3 mode/XOF
//! consistency, and no-panic checks on empty and large inputs.
//!
//! All randomness comes from the fixed-seed splitmix64 generator below, so
//! every run exercises identical inputs with no dependencies. This is a
//! deterministic property suite, **not** a coverage-guided fuzzing
//! campaign; it cannot prove the absence of bugs, only that the tested
//! properties hold for these seeds.

use crate::aead::{self, AeadError};
use crate::blake3::{blake3, blake3_derive_key, blake3_keyed, blake3_xof, Blake3};
use crate::chacha20::{chacha20_block, chacha20_xor};
use crate::ed25519::{public_key, sign, verify};
use crate::hkdf::{hkdf_expand, hkdf_extract, hkdf_sha256, HkdfError, MAX_OKM_LEN};
use crate::hmac::{hmac_sha256, HmacSha256};
use crate::poly1305::{poly1305_mac, Poly1305};
use crate::sha256::{sha256, Sha256};
use crate::sha512::{sha512, Sha512};
use crate::x25519::{x25519, x25519_base};
use crate::xchacha20;

/// Deterministic splitmix64 PRNG (test-only; no dependencies).
struct Prng {
    state: u64,
}

impl Prng {
    /// All tests use fixed seeds so failures are reproducible bit-for-bit.
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn byte(&mut self) -> u8 {
        (self.next_u64() >> 24) as u8
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.byte()).collect()
    }

    fn u32(&mut self) -> u32 {
        self.next_u64() as u32
    }

    /// Random value in `0..n`. `n` must be at least 1.
    fn below(&mut self, n: usize) -> usize {
        debug_assert!(n >= 1);
        (self.next_u64() % (n.max(1) as u64)) as usize
    }
}

// ------------------------------------------------------------------
// SHA-256 / SHA-512: streaming vs one-shot on random splits
// ------------------------------------------------------------------

#[test]
fn sha256_streaming_random_splits() {
    let mut rng = Prng::new(0x0155_AA11_2233_4401);
    for trial in 0..24 {
        let len = rng.below(600);
        let data = rng.bytes(len);
        let expected = sha256(&data);

        let mut h = Sha256::new();
        let mut off = 0;
        while off < len {
            let take = 1 + rng.below(40);
            let end = (off + take).min(len);
            h.update(&data[off..end]);
            off = end;
        }
        assert_eq!(h.finalize(), expected, "trial {trial} len {len}");
    }
}

#[test]
fn sha512_streaming_random_splits() {
    let mut rng = Prng::new(0x0255_AA11_2233_4402);
    for trial in 0..24 {
        let len = rng.below(600);
        let data = rng.bytes(len);
        let expected = sha512(&data);

        let mut h = Sha512::new();
        let mut off = 0;
        while off < len {
            let take = 1 + rng.below(60);
            let end = (off + take).min(len);
            h.update(&data[off..end]);
            off = end;
        }
        assert_eq!(h.finalize(), expected, "trial {trial} len {len}");
    }
}

// ------------------------------------------------------------------
// HMAC / HKDF edge cases
// ------------------------------------------------------------------

#[test]
fn hmac_property_edge_cases() {
    let mut rng = Prng::new(0x03C0_FFEE_BEEF_0003);

    // Streaming matches one-shot for keys around every boundary length
    // (below, exactly, and above the 64-byte block size).
    for key_len in [0usize, 1, 31, 32, 63, 64, 65, 127, 128, 129, 200] {
        let key = rng.bytes(key_len);
        let len = rng.below(300);
        let msg = rng.bytes(len);
        let expected = hmac_sha256(&key, &msg);

        let mut mac = HmacSha256::new(&key);
        let mut off = 0;
        while off < msg.len() {
            let take = 1 + rng.below(17);
            let end = (off + take).min(msg.len());
            mac.update(&msg[off..end]);
            off = end;
        }
        assert_eq!(mac.finalize(), expected, "key_len {key_len}");
    }

    // Determinism, key sensitivity, message sensitivity.
    let key = rng.bytes(32);
    let msg = b"property-test-message";
    assert_eq!(hmac_sha256(&key, msg), hmac_sha256(&key, msg));
    let mut other_key = key.clone();
    other_key[0] ^= 1;
    assert_ne!(hmac_sha256(&key, msg), hmac_sha256(&other_key, msg));
    assert_ne!(hmac_sha256(&key, msg), hmac_sha256(&key, b"property-test-messagf"));

    // Empty key and empty message are accepted and stable.
    assert_eq!(hmac_sha256(&[], b""), hmac_sha256(&[], b""));
    assert_eq!(HmacSha256::new(&[]).finalize(), hmac_sha256(&[], b""));
}

#[test]
fn hkdf_property_edge_cases() {
    let mut rng = Prng::new(0x04C0_FFEE_BEEF_0004);
    let ikm = rng.bytes(80);
    let salt_len = 1 + rng.below(64);
    let salt = rng.bytes(salt_len); // non-empty
    let info_len = 1 + rng.below(32);
    let info = rng.bytes(info_len); // non-empty

    // None and Some(empty) salts are equivalent per RFC 5869.
    let prk_none = hkdf_extract(None, &ikm);
    let prk_empty = hkdf_extract(Some(&[]), &ikm);
    assert_eq!(prk_none, prk_empty);
    // A non-empty salt yields a different PRK (collision probability
    // 2^-256; deterministic seeds make this stable).
    let prk_salt = hkdf_extract(Some(&salt), &ikm);
    assert_ne!(prk_none, prk_salt);

    // Prefix property across output lengths, including the RFC maximum.
    let a = hkdf_expand(&prk_none, &info, 1).expect("len 1");
    let b = hkdf_expand(&prk_none, &info, 32).expect("len 32");
    let c = hkdf_expand(&prk_none, &info, 100).expect("len 100");
    let d = hkdf_expand(&prk_none, &info, MAX_OKM_LEN).expect("max");
    assert_eq!(d.len(), MAX_OKM_LEN);
    assert_eq!(&d[..1], &a[..]);
    assert_eq!(&d[..32], &b[..]);
    assert_eq!(&d[..100], &c[..]);

    // Zero-length output is empty; over-max is rejected everywhere.
    assert!(hkdf_expand(&prk_none, &info, 0).expect("len 0").is_empty());
    assert_eq!(
        hkdf_expand(&prk_none, &info, MAX_OKM_LEN + 1),
        Err(HkdfError::OutputTooLong)
    );
    assert_eq!(
        hkdf_sha256(None, &ikm, &info, usize::MAX),
        Err(HkdfError::OutputTooLong)
    );

    // Info sensitivity.
    let mut other_info = info.clone();
    other_info[0] ^= 1;
    let x = hkdf_expand(&prk_none, &info, 48).expect("expand x");
    let y = hkdf_expand(&prk_none, &other_info, 48).expect("expand y");
    assert_ne!(x, y);

    // One-shot equals extract-then-expand.
    let (prk2, okm2) = hkdf_sha256(Some(&salt), &ikm, &info, 48).expect("one-shot");
    assert_eq!(prk2, hkdf_extract(Some(&salt), &ikm));
    assert_eq!(okm2, hkdf_expand(&prk2, &info, 48).expect("expand z"));
}

// ------------------------------------------------------------------
// ChaCha20 / Poly1305
// ------------------------------------------------------------------

#[test]
fn chacha20_roundtrip_counter_and_stream_properties() {
    let mut rng = Prng::new(0x05D0_D000_1111_0005);
    for trial in 0..12 {
        let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let nonce: [u8; 12] = rng.bytes(12).try_into().unwrap();
        let counter = rng.u32();
        let len = rng.below(200);
        let data = rng.bytes(len);

        // The stream must match manually generated keystream blocks.
        let mut buf = data.clone();
        chacha20_xor(&key, counter, &nonce, &mut buf);
        let mut expected = data.clone();
        let mut off = 0;
        let mut ctr = counter;
        while off < len {
            let block = chacha20_block(&key, ctr, &nonce);
            let take = (len - off).min(64);
            for i in 0..take {
                expected[off + i] ^= block[i];
            }
            off += take;
            ctr = ctr.wrapping_add(1);
        }
        assert_eq!(buf, expected, "keystream trial {trial}");

        // Applying the same stream twice restores the input.
        chacha20_xor(&key, counter, &nonce, &mut buf);
        assert_eq!(buf, data, "roundtrip trial {trial}");
    }

    // Counter wraparound: starting at u32::MAX advances to 0 then 1.
    let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
    let nonce: [u8; 12] = rng.bytes(12).try_into().unwrap();
    let data = rng.bytes(192); // exactly three blocks
    let mut via_fn = data.clone();
    chacha20_xor(&key, u32::MAX, &nonce, &mut via_fn);
    let b0 = chacha20_block(&key, u32::MAX, &nonce);
    let b1 = chacha20_block(&key, 0, &nonce);
    let b2 = chacha20_block(&key, 1, &nonce);
    let mut expected = data;
    for i in 0..64 {
        expected[i] ^= b0[i];
        expected[64 + i] ^= b1[i];
        expected[128 + i] ^= b2[i];
    }
    assert_eq!(via_fn, expected);
}

#[test]
fn poly1305_streaming_random_splits() {
    let mut rng = Prng::new(0x06D0_D000_1111_0006);
    for trial in 0..16 {
        let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let len = rng.below(200);
        let data = rng.bytes(len);
        let expected = poly1305_mac(&key, &data);

        let mut mac = Poly1305::new(&key);
        let mut off = 0;
        while off < len {
            let take = 1 + rng.below(24);
            let end = (off + take).min(len);
            mac.update(&data[off..end]);
            off = end;
        }
        assert_eq!(mac.finalize(), expected, "trial {trial} len {len}");

        // Message sensitivity on a fixed message.
        let mut m = *b"poly1305 sensitivity check message";
        let base = poly1305_mac(&key, &m);
        m[0] ^= 1;
        assert_ne!(poly1305_mac(&key, &m), base, "trial {trial}");
    }
}

// ------------------------------------------------------------------
// AEADs: roundtrip + every-byte tamper rejection + nonce uniqueness
// ------------------------------------------------------------------

#[test]
fn aead_roundtrip_every_byte_tamper_and_nonce_uniqueness() {
    let mut rng = Prng::new(0x07E0_E000_2222_0007);
    let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
    let nonce: [u8; 12] = rng.bytes(12).try_into().unwrap();
    let aad = rng.bytes(5);
    // 9-byte plaintext => 25-byte ct||tag: short enough to tamper every
    // single byte position, including every tag byte.
    let pt = rng.bytes(9);

    let sealed = aead::encrypt(&key, &nonce, &aad, &pt).expect("encrypt");
    assert_eq!(sealed.len(), pt.len() + aead::TAG_LEN);
    assert_eq!(aead::decrypt(&key, &nonce, &aad, &sealed).expect("decrypt"), pt);

    // Encryption is deterministic for a fixed (key, nonce, aad, pt).
    assert_eq!(aead::encrypt(&key, &nonce, &aad, &pt).expect("encrypt"), sealed);

    // Tampering any byte of ciphertext or tag, with either bit mask,
    // must be rejected.
    for pos in 0..sealed.len() {
        for mask in [0x01u8, 0x80] {
            let mut bad = sealed.clone();
            bad[pos] ^= mask;
            assert_eq!(
                aead::decrypt(&key, &nonce, &aad, &bad),
                Err(AeadError::AuthenticationFailed),
                "tamper pos {pos} mask {mask:#x}"
            );
        }
    }

    // Tampering any AAD byte, or changing its length, must be rejected.
    for pos in 0..aad.len() {
        let mut bad_aad = aad.clone();
        bad_aad[pos] ^= 0x01;
        assert_eq!(
            aead::decrypt(&key, &nonce, &bad_aad, &sealed),
            Err(AeadError::AuthenticationFailed),
            "aad pos {pos}"
        );
    }
    assert_eq!(
        aead::decrypt(&key, &nonce, &aad[..aad.len() - 1], &sealed),
        Err(AeadError::AuthenticationFailed)
    );
    let mut longer = aad.clone();
    longer.push(0);
    assert_eq!(
        aead::decrypt(&key, &nonce, &longer, &sealed),
        Err(AeadError::AuthenticationFailed)
    );

    // Nonce uniqueness: flipping any single nonce byte must change the
    // sealed output, and distinct nonces never reproduce it.
    for i in 0..nonce.len() {
        let mut n2 = nonce;
        n2[i] ^= 0x01;
        let s2 = aead::encrypt(&key, &n2, &aad, &pt).expect("encrypt under n2");
        assert_ne!(s2, sealed, "nonce byte {i} must matter");
        assert_eq!(aead::decrypt(&key, &n2, &aad, &s2).expect("decrypt"), pt);
    }

    // A sample of longer plaintexts roundtrips, including block edges.
    for len in [0usize, 1, 15, 16, 17, 63, 64, 65, 127, 128, 129, 1000] {
        let msg = rng.bytes(len);
        let s = aead::encrypt(&key, &nonce, b"", &msg).expect("encrypt");
        let back = aead::decrypt(&key, &nonce, b"", &s).expect("decrypt");
        assert_eq!(back, msg, "len {len}");
    }
}

#[test]
fn xchacha20_roundtrip_every_byte_tamper_and_nonce_uniqueness() {
    let mut rng = Prng::new(0x08E0_E000_2222_0008);
    let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
    let nonce: [u8; 24] = rng.bytes(24).try_into().unwrap();
    let aad = rng.bytes(7);
    let pt = rng.bytes(9);

    let sealed = xchacha20::encrypt(&key, &nonce, &aad, &pt).expect("encrypt");
    assert_eq!(sealed.len(), pt.len() + xchacha20::TAG_LEN_X);
    assert_eq!(
        xchacha20::decrypt(&key, &nonce, &aad, &sealed).expect("decrypt"),
        pt
    );

    // Every-byte tamper rejection across ciphertext and tag.
    for pos in 0..sealed.len() {
        for mask in [0x01u8, 0x80] {
            let mut bad = sealed.clone();
            bad[pos] ^= mask;
            assert_eq!(
                xchacha20::decrypt(&key, &nonce, &aad, &bad),
                Err(AeadError::AuthenticationFailed),
                "tamper pos {pos} mask {mask:#x}"
            );
        }
    }

    // Every nonce byte matters (all 24 positions).
    for i in 0..nonce.len() {
        let mut n2 = nonce;
        n2[i] ^= 0x01;
        let s2 = xchacha20::encrypt(&key, &n2, &aad, &pt).expect("encrypt");
        assert_ne!(s2, sealed, "nonce byte {i} must matter");
        assert_eq!(xchacha20::decrypt(&key, &n2, &aad, &s2).expect("decrypt"), pt);
    }

    // Raw XChaCha20 stream roundtrip and subkey consistency: the stream
    // equals ChaCha20 under the HChaCha20-derived subkey.
    let data = rng.bytes(300);
    let mut buf = data.clone();
    xchacha20::xchacha20_xor(&key, 3, &nonce, &mut buf);
    let mut nonce16 = [0u8; 16];
    nonce16.copy_from_slice(&nonce[..16]);
    let subkey = xchacha20::hchacha20(&key, &nonce16);
    let mut nonce12 = [0u8; 12];
    nonce12[4..].copy_from_slice(&nonce[16..24]);
    let mut via_chacha = data.clone();
    chacha20_xor(&subkey, 3, &nonce12, &mut via_chacha);
    assert_eq!(buf, via_chacha);
    xchacha20::xchacha20_xor(&key, 3, &nonce, &mut buf);
    assert_eq!(buf, data);
}

// ------------------------------------------------------------------
// X25519: commutativity, clamping, low-order inputs
// ------------------------------------------------------------------

#[test]
fn x25519_commutativity_and_clamping_equivalence() {
    let mut rng = Prng::new(0x0917_1793_0333_0009);

    // Diffie-Hellman commutativity for random key pairs.
    for pair in 0..4 {
        let a: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let b: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let pk_a = x25519_base(&a);
        let pk_b = x25519_base(&b);
        let shared_a = x25519(&a, &pk_b);
        let shared_b = x25519(&b, &pk_a);
        assert_eq!(shared_a, shared_b, "pair {pair}");
        // Random distinct scalars give distinct public keys (probability
        // of collision ~2^-255; deterministic seeds keep this stable).
        assert_ne!(pk_a, pk_b, "pair {pair}");
    }

    // Clamping equivalence: a scalar with forced low/high bit noise must
    // behave exactly like its clamped form, for arbitrary u.
    for i in 0..6 {
        let mut raw: [u8; 32] = rng.bytes(32).try_into().unwrap();
        raw[0] |= 0x07; // low three bits set
        raw[31] |= 0x80; // top bit set
        let mut clamped = raw;
        clamped[0] &= 248;
        clamped[31] &= 127;
        clamped[31] |= 64;
        // Clamping must actually have changed the scalar.
        assert_ne!(raw, clamped, "scalar {i}");

        let u: [u8; 32] = rng.bytes(32).try_into().unwrap();
        assert_eq!(x25519(&raw, &u), x25519(&clamped, &u), "scalar {i}");
        assert_eq!(x25519_base(&raw), x25519_base(&clamped), "scalar {i}");
    }
}

#[test]
fn x25519_low_order_inputs_and_never_zero_outputs() {
    let mut rng = Prng::new(0x0A17_1793_0333_000A);
    // RFC 7748 section 6.1 names u = 0 and u = 1 as small-order inputs.
    // Clamped scalars are multiples of 8 and these points have order
    // dividing 8, so the result must be the all-zero output for any
    // scalar. (RFC 7748 leaves detecting the all-zero output to callers;
    // this crate computes the function only. The full published list of
    // small-order encodings is deliberately not hard-coded here: these
    // two RFC-named examples are the scope of this property.)
    let mut one = [0u8; 32];
    one[0] = 1;
    for i in 0..4 {
        let scalar: [u8; 32] = rng.bytes(32).try_into().unwrap();
        assert_eq!(x25519(&scalar, &[0u8; 32]), [0u8; 32], "u=0 scalar {i}");
        assert_eq!(x25519(&scalar, &one), [0u8; 32], "u=1 scalar {i}");
    }

    // Random full-size inputs essentially never produce the all-zero
    // output (probability ~2^-255 per sample); a zero here would indicate
    // a broken ladder rather than a legitimate small-order input.
    for i in 0..4 {
        let scalar: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let u: [u8; 32] = rng.bytes(32).try_into().unwrap();
        assert_ne!(x25519(&scalar, &u), [0u8; 32], "random pair {i}");
    }
}

// ------------------------------------------------------------------
// Ed25519: many seeds, sign/verify, mutation rejection
// ------------------------------------------------------------------

#[test]
fn ed25519_many_seeds_sign_verify_and_rejections() {
    let mut rng = Prng::new(0x0B31_3355_0444_000B);
    for seed_i in 0..6 {
        let seed: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let pk = public_key(&seed);
        let wrong_seed: [u8; 32] = rng.bytes(32).try_into().unwrap();
        let wrong_pk = public_key(&wrong_seed);
        assert_ne!(wrong_pk, pk, "seed {seed_i}");

        for (m_i, len) in [0usize, 1, 64, 300].iter().enumerate() {
            let msg = rng.bytes(*len);
            let sig = sign(&seed, &msg);
            assert_eq!(sig.len(), 64);
            assert!(verify(&pk, &msg, &sig), "seed {seed_i} msg {m_i}");

            // Message mutation: flipping sampled bytes must invalidate.
            if !msg.is_empty() {
                for pos in [0, msg.len() / 2, msg.len() - 1] {
                    let mut m2 = msg.clone();
                    m2[pos] ^= 0x01;
                    assert!(
                        !verify(&pk, &m2, &sig),
                        "msg mutation seed {seed_i} msg {m_i} pos {pos}"
                    );
                }
            }

            // Signature mutation: both halves, first/last bytes.
            for pos in [0usize, 31, 32, 63] {
                let mut s2 = sig;
                s2[pos] ^= 0x01;
                assert!(
                    !verify(&pk, &msg, &s2),
                    "sig mutation seed {seed_i} msg {m_i} pos {pos}"
                );
            }

            // Wrong public key must fail.
            assert!(!verify(&wrong_pk, &msg, &sig), "wrong pk seed {seed_i} msg {m_i}");
        }
    }
}

// ------------------------------------------------------------------
// BLAKE3: streaming vs one-shot, XOF, mode distinctness
// ------------------------------------------------------------------

#[test]
fn blake3_streaming_xof_and_mode_properties() {
    let mut rng = Prng::new(0x0C41_5577_0555_000C);
    let key: [u8; 32] = rng.bytes(32).try_into().unwrap();
    const CONTEXT: &str = "alphex-crypto property-test context";

    for trial in 0..8 {
        let len = 1 + rng.below(3000);
        let data = rng.bytes(len);

        let plain = blake3(&data);
        let keyed = blake3_keyed(&key, &data);
        let derived = blake3_derive_key(CONTEXT, &data);

        // Feed the same data through all three streaming modes with the
        // same random chunk boundaries.
        let mut h = Blake3::new();
        let mut hk = Blake3::new_keyed(&key);
        let mut hd = Blake3::new_derive_key(CONTEXT);
        let mut off = 0;
        while off < len {
            let take = 1 + rng.below(200);
            let end = (off + take).min(len);
            let chunk = &data[off..end];
            h.update(chunk);
            hk.update(chunk);
            hd.update(chunk);
            off = end;
        }
        assert_eq!(h.finalize(), plain, "plain trial {trial} len {len}");
        assert_eq!(hk.finalize(), keyed, "keyed trial {trial} len {len}");
        assert_eq!(hd.finalize(), derived, "derived trial {trial} len {len}");

        // Domain separation between modes.
        assert_ne!(plain, keyed, "trial {trial}");
        assert_ne!(plain, derived, "trial {trial}");
        assert_ne!(keyed, derived, "trial {trial}");
        assert_ne!(derived, blake3_derive_key("other context", &data), "trial {trial}");

        // Keyed mode is sensitive to every sampled key byte.
        let mut key2 = key;
        key2[(trial % 32) as usize] ^= 1;
        assert_ne!(keyed, blake3_keyed(&key2, &data), "trial {trial}");

        // XOF prefix consistency: the default digest is the first 32
        // XOF bytes, and shorter XOF reads are prefixes of longer ones.
        let mut out48 = [0u8; 48];
        let mut out96 = [0u8; 96];
        blake3_xof(&data, &mut out48);
        blake3_xof(&data, &mut out96);
        assert_eq!(&out48[..], &out96[..48], "trial {trial}");
        assert_eq!(&out48[..32], &plain[..], "trial {trial}");
    }
}

// ------------------------------------------------------------------
// Empty and large inputs across the whole API: no panics
// ------------------------------------------------------------------

#[test]
fn empty_and_large_inputs_do_not_panic() {
    let mut rng = Prng::new(0x0D51_7799_0666_000D);
    let key32: [u8; 32] = rng.bytes(32).try_into().unwrap();
    let nonce12: [u8; 12] = rng.bytes(12).try_into().unwrap();
    let nonce24: [u8; 24] = rng.bytes(24).try_into().unwrap();

    // --- Empty inputs everywhere ---
    let _ = sha256(&[]);
    let _ = sha512(&[]);
    let _ = hmac_sha256(&[], &[]);
    let _ = hmac_sha256(&key32, &[]);
    let _ = hkdf_extract(None, &[]);
    assert!(hkdf_expand(&key32, &[], 0).expect("empty expand").is_empty());
    let _ = poly1305_mac(&key32, &[]);
    let mut empty = [0u8; 0];
    chacha20_xor(&key32, 0, &nonce12, &mut empty);
    xchacha20::xchacha20_xor(&key32, 0, &nonce24, &mut empty);
    let _ = blake3(&[]);
    let _ = blake3_keyed(&key32, &[]);
    let _ = blake3_derive_key("ctx", &[]);
    let mut xof0 = [0u8; 0];
    blake3_xof(&[], &mut xof0);

    let sealed = aead::encrypt(&key32, &nonce12, &[], &[]).expect("empty aead encrypt");
    assert_eq!(sealed.len(), aead::TAG_LEN);
    assert!(aead::decrypt(&key32, &nonce12, &[], &sealed)
        .expect("empty aead decrypt")
        .is_empty());
    let sealed_x = xchacha20::encrypt(&key32, &nonce24, &[], &[]).expect("empty x encrypt");
    assert_eq!(sealed_x.len(), xchacha20::TAG_LEN_X);
    assert!(xchacha20::decrypt(&key32, &nonce24, &[], &sealed_x)
        .expect("empty x decrypt")
        .is_empty());

    let pk = public_key(&key32);
    let sig = sign(&key32, &[]);
    assert!(verify(&pk, &[], &sig));
    let _ = x25519(&key32, &key32);

    // --- Large-ish inputs (64 KiB): roundtrips and streaming ---
    const BIG: usize = 64 * 1024;
    let big = rng.bytes(BIG);

    let mut buf = big.clone();
    chacha20_xor(&key32, 7, &nonce12, &mut buf);
    chacha20_xor(&key32, 7, &nonce12, &mut buf);
    assert_eq!(buf, big);
    xchacha20::xchacha20_xor(&key32, 7, &nonce24, &mut buf);
    xchacha20::xchacha20_xor(&key32, 7, &nonce24, &mut buf);
    assert_eq!(buf, big);

    let sealed = aead::encrypt(&key32, &nonce12, &[], &big).expect("big aead encrypt");
    assert_eq!(
        aead::decrypt(&key32, &nonce12, &[], &sealed).expect("big aead decrypt"),
        big
    );
    let sealed_x = xchacha20::encrypt(&key32, &nonce24, b"aad", &big).expect("big x encrypt");
    assert_eq!(
        xchacha20::decrypt(&key32, &nonce24, b"aad", &sealed_x).expect("big x decrypt"),
        big
    );

    // One-shot vs streaming over a large input, fed in uneven chunks.
    for (name, one_shot, streaming) in [
        ("sha256", None::<fn() -> [u8; 32]>, None::<fn() -> [u8; 32]>),
        ("sha512", None, None),
        ("blake3", None, None),
        ("hmac", None, None),
    ] {
        let _ = (name, one_shot, streaming);
    }
    let mut h = Sha256::new();
    let mut g = Sha512::new();
    let mut b3 = Blake3::new();
    let mut m = HmacSha256::new(&key32);
    let mut off = 0;
    while off < BIG {
        let take = 1000 + rng.below(500);
        let end = (off + take).min(BIG);
        let chunk = &big[off..end];
        h.update(chunk);
        g.update(chunk);
        b3.update(chunk);
        m.update(chunk);
        off = end;
    }
    assert_eq!(h.finalize(), sha256(&big));
    assert_eq!(g.finalize(), sha512(&big));
    assert_eq!(b3.finalize(), blake3(&big));
    assert_eq!(m.finalize(), hmac_sha256(&key32, &big));
}
