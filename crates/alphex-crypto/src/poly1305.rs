//! Poly1305 one-time authenticator (RFC 8439).
//!
//! Status: reference-style implementation for tests and scaffolding.
//! Uses 26-bit limb arithmetic.
//!
//! Side-channel review (January 2027, internal): the limb arithmetic in
//! `process_block` and the final `h >= 2^130 - 5` reduction are value-
//! independent (fixed trip counts, masked select for the final
//! subtraction); the branches in `update`/`finalize` depend only on the
//! message *length*, which is public. No secret-dependent branches or
//! table indexing were found. This is an engineering review, not a
//! formal audit. Not performance audited beyond the internal baseline.

const MASK26: u64 = 0x03ff_ffff;

/// Streaming Poly1305 authenticator.
///
/// Poly1305 requires a unique 32-byte one-time key per message; reusing a key
/// with different messages breaks authenticity completely. Use the AEAD
/// construction in [`crate::aead`] unless you have a specific reason to use
/// the raw authenticator.
#[derive(Clone)]
pub struct Poly1305 {
    r: [u64; 5],
    s: [u8; 16],
    h: [u64; 5],
    buffer: [u8; 16],
    buffer_len: usize,
}

impl Poly1305 {
    /// Creates a new authenticator from a 32-byte one-time key.
    ///
    /// The first 16 bytes are clamped to form `r`; the last 16 bytes are the
    /// additive pad `s`.
    pub fn new(key: &[u8; 32]) -> Self {
        let mut clamped = [0u8; 16];
        clamped.copy_from_slice(&key[..16]);
        // Clamp r per RFC 8439 section 2.5.
        clamped[3] &= 15;
        clamped[7] &= 15;
        clamped[11] &= 15;
        clamped[15] &= 15;
        clamped[4] &= 252;
        clamped[8] &= 252;
        clamped[12] &= 252;

        let t0 = u32::from_le_bytes([clamped[0], clamped[1], clamped[2], clamped[3]]) as u64;
        let t1 = u32::from_le_bytes([clamped[4], clamped[5], clamped[6], clamped[7]]) as u64;
        let t2 = u32::from_le_bytes([clamped[8], clamped[9], clamped[10], clamped[11]]) as u64;
        let t3 = u32::from_le_bytes([clamped[12], clamped[13], clamped[14], clamped[15]]) as u64;

        let r = [
            t0 & MASK26,
            ((t0 >> 26) | (t1 << 6)) & MASK26,
            ((t1 >> 20) | (t2 << 12)) & MASK26,
            ((t2 >> 14) | (t3 << 18)) & MASK26,
            (t3 >> 8) & MASK26,
        ];

        let mut s = [0u8; 16];
        s.copy_from_slice(&key[16..32]);

        Self {
            r,
            s,
            h: [0u64; 5],
            buffer: [0u8; 16],
            buffer_len: 0,
        }
    }

    /// Absorbs message bytes. Can be called any number of times.
    pub fn update(&mut self, mut data: &[u8]) {
        if self.buffer_len > 0 {
            let need = 16 - self.buffer_len;
            if data.len() < need {
                self.buffer[self.buffer_len..self.buffer_len + data.len()]
                    .copy_from_slice(data);
                self.buffer_len += data.len();
                return;
            }
            self.buffer[self.buffer_len..16].copy_from_slice(&data[..need]);
            let block = self.buffer;
            self.process_block(&block, 1 << 24);
            self.buffer_len = 0;
            data = &data[need..];
        }

        while data.len() >= 16 {
            let mut block = [0u8; 16];
            block.copy_from_slice(&data[..16]);
            self.process_block(&block, 1 << 24);
            data = &data[16..];
        }

        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    fn process_block(&mut self, block: &[u8; 16], hibit: u64) {
        let t0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]) as u64;
        let t1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]) as u64;
        let t2 = u32::from_le_bytes([block[8], block[9], block[10], block[11]]) as u64;
        let t3 = u32::from_le_bytes([block[12], block[13], block[14], block[15]]) as u64;

        let h0 = self.h[0] + (t0 & MASK26);
        let h1 = self.h[1] + (((t0 >> 26) | (t1 << 6)) & MASK26);
        let h2 = self.h[2] + (((t1 >> 20) | (t2 << 12)) & MASK26);
        let h3 = self.h[3] + (((t2 >> 14) | (t3 << 18)) & MASK26);
        let h4 = self.h[4] + ((t3 >> 8) | hibit);

        let r0 = self.r[0];
        let r1 = self.r[1];
        let r2 = self.r[2];
        let r3 = self.r[3];
        let r4 = self.r[4];

        let s1 = r1 * 5;
        let s2 = r2 * 5;
        let s3 = r3 * 5;
        let s4 = r4 * 5;

        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;

        let mut c = d0 >> 26;
        let h0 = d0 & MASK26;
        let d1 = d1 + c;
        c = d1 >> 26;
        let h1 = d1 & MASK26;
        let d2 = d2 + c;
        c = d2 >> 26;
        let h2 = d2 & MASK26;
        let d3 = d3 + c;
        c = d3 >> 26;
        let h3 = d3 & MASK26;
        let d4 = d4 + c;
        c = d4 >> 26;
        let h4 = d4 & MASK26;
        let h0 = h0 + c * 5;
        c = h0 >> 26;
        let h0 = h0 & MASK26;
        let h1 = h1 + c;

        self.h = [h0, h1, h2, h3, h4];
    }

    /// Finalizes the MAC and returns the 16-byte tag.
    pub fn finalize(mut self) -> [u8; 16] {
        if self.buffer_len > 0 {
            let mut block = [0u8; 16];
            block[..self.buffer_len].copy_from_slice(&self.buffer[..self.buffer_len]);
            // Append the 0x01 byte; for a partial block this encodes the
            // implicit high bit without adding 2^128 separately.
            block[self.buffer_len] = 1;
            self.process_block(&block, 0);
        }

        let mut h = self.h;

        // Two fixed carry passes ensure every limb is strictly below 2^26.
        for _ in 0..2 {
            let mut c = h[1] >> 26;
            h[1] &= MASK26;
            h[2] += c;
            c = h[2] >> 26;
            h[2] &= MASK26;
            h[3] += c;
            c = h[3] >> 26;
            h[3] &= MASK26;
            h[4] += c;
            c = h[4] >> 26;
            h[4] &= MASK26;
            h[0] += c * 5;
            c = h[0] >> 26;
            h[0] &= MASK26;
            h[1] += c;
        }

        // Compute h + 5 in 2^130 - 5 reduction form. If adding 5 overflows
        // 2^130, then h >= p and the reduced value is (h + 5) mod 2^130.
        let mut g = [0u64; 5];
        let mut c = 5u64;
        for i in 0..5 {
            let v = h[i] + c;
            g[i] = v & MASK26;
            c = v >> 26;
        }

        // Constant-time select: c is 0 or 1.
        let select_g = 0u64.wrapping_sub(c);
        let select_h = !select_g;
        for i in 0..5 {
            h[i] = (h[i] & select_h) | (g[i] & select_g);
        }

        // Serialize h to four 32-bit little-endian words.
        let f0 = (h[0] | (h[1] << 26)) & 0xffff_ffff;
        let f1 = ((h[1] >> 6) | (h[2] << 20)) & 0xffff_ffff;
        let f2 = ((h[2] >> 12) | (h[3] << 14)) & 0xffff_ffff;
        let f3 = ((h[3] >> 18) | (h[4] << 8)) & 0xffff_ffff;
        let f = [f0, f1, f2, f3];

        // Add the pad s modulo 2^128.
        let mut out = [0u8; 16];
        let mut carry = 0u64;
        for i in 0..4 {
            let p = u32::from_le_bytes([
                self.s[4 * i],
                self.s[4 * i + 1],
                self.s[4 * i + 2],
                self.s[4 * i + 3],
            ]) as u64;
            let sum = f[i] + p + carry;
            let word = sum as u32;
            carry = sum >> 32;
            out[4 * i..4 * i + 4].copy_from_slice(&word.to_le_bytes());
        }
        out
    }
}

/// Computes the 16-byte Poly1305 tag of `msg` under `key` in one shot.
pub fn poly1305_mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let mut mac = Poly1305::new(key);
    mac.update(msg);
    mac.finalize()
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

    fn key_array(hex: &str) -> [u8; 32] {
        let bytes = decode_hex(hex);
        assert_eq!(bytes.len(), 32);
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        key
    }

    #[test]
    fn rfc8439_section_2_5_2_vector() {
        let key = key_array(
            "85 d6 be 78 57 55 6d 33 7f 44 52 fe 42 d5 06 a8
             01 03 80 8a fb 0d b2 fd 4a bf f6 af 41 49 f5 1b",
        );
        let tag = poly1305_mac(&key, b"Cryptographic Forum Research Group");
        let expected = decode_hex("a8 06 1d c1 30 51 36 c6 c2 2b 8b af 0c 01 27 a9");
        assert_eq!(&tag[..], &expected[..]);
    }

    #[test]
    fn empty_message_tag_is_pad_s() {
        let key = key_array(
            "00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f
             10 11 12 13 14 15 16 17 18 19 1a 1b 1c 1d 1e 1f",
        );
        let tag = poly1305_mac(&key, &[]);
        assert_eq!(&tag[..], &key[16..]);
    }

    #[test]
    fn streaming_matches_oneshot_across_boundaries() {
        let key = key_array(
            "85 d6 be 78 57 55 6d 33 7f 44 52 fe 42 d5 06 a8
             01 03 80 8a fb 0d b2 fd 4a bf f6 af 41 49 f5 1b",
        );
        let data: Vec<u8> = (0..300u32).map(|i| (i.wrapping_mul(29) ^ 0x3c) as u8).collect();

        for len in [0usize, 1, 15, 16, 17, 31, 32, 33, 34, 47, 48, 49, 100, 255, 256, 300] {
            let expected = poly1305_mac(&key, &data[..len]);
            for chunk_size in [1usize, 2, 3, 7, 15, 16, 17, 64] {
                let mut mac = Poly1305::new(&key);
                for chunk in data[..len].chunks(chunk_size) {
                    mac.update(chunk);
                }
                assert_eq!(mac.finalize(), expected, "len={len} chunk_size={chunk_size}");
            }
        }
    }

    #[test]
    fn clamped_key_bits_do_not_affect_tag() {
        let base = key_array(
            "85 d6 be 78 57 55 6d 33 7f 44 52 fe 42 d5 06 a8
             01 03 80 8a fb 0d b2 fd 4a bf f6 af 41 49 f5 1b",
        );
        let mut modified = base;
        // Bits masked off by clamping: high nibbles of bytes 3, 7, 11, 15
        // and low two bits of bytes 4, 8, 12.
        modified[3] ^= 0xf0;
        modified[7] ^= 0xf0;
        modified[11] ^= 0xf0;
        modified[15] ^= 0xf0;
        modified[4] ^= 0x03;
        modified[8] ^= 0x03;
        modified[12] ^= 0x03;

        let msg = b"clamping must ignore these key bits";
        assert_eq!(poly1305_mac(&base, msg), poly1305_mac(&modified, msg));
    }
}
