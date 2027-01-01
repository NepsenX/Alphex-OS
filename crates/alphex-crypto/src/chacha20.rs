//! ChaCha20 stream cipher (RFC 8439, IETF 96-bit nonce and 32-bit counter).
//!
//! Status: reference-style implementation for tests and scaffolding.
//! Side-channel review (January 2027, internal): ChaCha20 consists purely
//! of add-rotate-XOR rounds with fixed trip counts, so there are no
//! secret-dependent branches, no secret-dependent table indexing, and no
//! early exits on key or keystream values. This review is an engineering
//! pass, not a formal audit, and offers no defense against power or
//! cache-probing attacks. Not performance audited beyond the internal
//! baseline in `benchmarks/CRYPTO-BASELINE.md`.

/// ChaCha20 state constants: the ASCII string `"expand 32-byte k"`.
pub(crate) const CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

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
    // Column rounds.
    quarter_round(state, 0, 4, 8, 12);
    quarter_round(state, 1, 5, 9, 13);
    quarter_round(state, 2, 6, 10, 14);
    quarter_round(state, 3, 7, 11, 15);

    // Diagonal rounds.
    quarter_round(state, 0, 5, 10, 15);
    quarter_round(state, 1, 6, 11, 12);
    quarter_round(state, 2, 7, 8, 13);
    quarter_round(state, 3, 4, 9, 14);
}

fn initialize_state(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u32; 16] {
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&CONSTANTS);

    for (i, chunk) in key.chunks_exact(4).enumerate() {
        state[4 + i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }

    state[12] = counter;

    for (i, chunk) in nonce.chunks_exact(4).enumerate() {
        state[13 + i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }

    state
}

/// Computes one ChaCha20 keystream block (64 bytes) per RFC 8439 section 2.3.
///
/// `counter` is the 32-bit IETF block counter and `nonce` is the 96-bit
/// IETF nonce.
pub fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let initial = initialize_state(key, counter, nonce);
    let mut working = initial;

    for _ in 0..10 {
        double_round(&mut working);
    }

    for (w, orig) in working.iter_mut().zip(initial.iter()) {
        *w = w.wrapping_add(*orig);
    }

    let mut out = [0u8; 64];
    for (chunk, word) in out.chunks_exact_mut(4).zip(working.iter()) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// XORs `data` in place with the ChaCha20 keystream starting at `counter`.
///
/// The counter advances once per 64-byte block and wraps modulo 2^32.
/// This is suitable for arbitrary lengths (including zero and non-multiples
/// of 64) and is symmetric: applying it twice restores the input.
pub fn chacha20_xor(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    let mut block_counter = counter;

    for chunk in data.chunks_mut(64) {
        let keystream = chacha20_block(key, block_counter, nonce);
        for (byte, key_byte) in chunk.iter_mut().zip(keystream.iter()) {
            *byte ^= *key_byte;
        }
        block_counter = block_counter.wrapping_add(1);
    }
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

    fn key_00_to_1f() -> [u8; 32] {
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = i as u8;
        }
        key
    }

    #[test]
    fn rfc8439_section_2_3_2_block_vector() {
        let key = key_00_to_1f();
        let nonce = [0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x4a, 0x00, 0x00, 0x00, 0x00];
        let block = chacha20_block(&key, 1, &nonce);
        let expected = decode_hex(
            "10 f1 e7 e4 d1 3b 59 15 50 0f dd 1f a3 20 71 c4
             c7 d1 f4 c7 33 c0 68 03 04 22 aa 9a c3 d4 6c 4e
             d2 82 64 46 07 9f aa 09 14 c2 d7 05 d9 8b 02 a2
             b5 12 9c d1 de 16 4e b9 cb d0 83 e8 a2 50 3c 4e",
        );
        assert_eq!(&block[..], &expected[..]);
    }

    #[test]
    fn rfc8439_section_2_4_2_encryption_vector() {
        let key = key_00_to_1f();
        let nonce = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4a, 0x00, 0x00, 0x00, 0x00];
        let mut data = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".to_vec();
        assert_eq!(data.len(), 114);

        chacha20_xor(&key, 1, &nonce, &mut data);

        let expected = decode_hex(
            "6e 2e 35 9a 25 68 f9 80 41 ba 07 28 dd 0d 69 81
             e9 7e 7a ec 1d 43 60 c2 0a 27 af cc fd 9f ae 0b
             f9 1b 65 c5 52 47 33 ab 8f 59 3d ab cd 62 b3 57
             16 39 d6 24 e6 51 52 ab 8f 53 0c 35 9f 08 61 d8
             07 ca 0d bf 50 0d 6a 61 56 a3 8e 08 8a 22 b6 5e
             52 bc 51 4d 16 cc f8 06 81 8c e9 1a b7 79 37 36
             5a f9 0b bf 74 a3 5b e6 b4 0b 8e ed f2 78 5e 42
             87 4d",
        );
        assert_eq!(data, expected);

        // Applying the same stream again recovers the plaintext.
        chacha20_xor(&key, 1, &nonce, &mut data);
        assert_eq!(
            data,
            b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it."
                .to_vec()
        );
    }

    #[test]
    fn rfc8439_section_2_6_2_poly1305_key_generation_vector() {
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = 0x80 + i as u8;
        }
        let nonce = [0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07];
        let block = chacha20_block(&key, 0, &nonce);
        let expected = decode_hex(
            "8a d5 a0 8b 90 5f 81 cc 81 50 40 27 4a b2 94 71
             a8 33 b6 37 e3 fd 0d a5 08 db b8 e2 fd d1 a6 46",
        );
        assert_eq!(&block[..32], &expected[..]);
    }

    #[test]
    fn xor_streaming_matches_manual_block_xor_across_lengths() {
        let key = [0x42u8; 32];
        let nonce = [0x11u8; 12];
        let start_counter = 0xffff_fffe;

        let data: Vec<u8> = (0..500u32).map(|i| (i.wrapping_mul(73) ^ 0xa5) as u8).collect();

        for len in [0usize, 1, 15, 63, 64, 65, 127, 128, 129, 255, 256, 499, 500] {
            let mut actual = data[..len].to_vec();
            chacha20_xor(&key, start_counter, &nonce, &mut actual);

            let mut expected = data[..len].to_vec();
            let mut off = 0usize;
            let mut counter = start_counter;
            while off < len {
                let block = chacha20_block(&key, counter, &nonce);
                let take = (len - off).min(64);
                for i in 0..take {
                    expected[off + i] ^= block[i];
                }
                off += take;
                counter = counter.wrapping_add(1);
            }

            assert_eq!(actual, expected, "length {len}");
        }
    }
}
