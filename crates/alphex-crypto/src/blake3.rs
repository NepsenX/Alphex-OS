//! BLAKE3 cryptographic hash function (256-bit default output, extendable
//! output, keyed hashing, and key derivation).
//!
//! Status: reference-style, safe-Rust implementation of the public BLAKE3
//! specification. It has not been formally side-channel audited or
//! performance audited beyond the internal baseline in
//! `benchmarks/CRYPTO-BASELINE.md`; prefer a reviewed crate for production
//! use.
//!
//! Side-channel review (January 2027, internal): the compression function
//! is add-rotate-XOR with fixed trip counts and a constant message
//! permutation, so it contains no secret-dependent branches or table
//! indexing. In the streaming tree, the `while total_chunks & 1 == 0`
//! merger loop and the block-boundary branches depend only on the
//! *message length* (public), never on key or data values. In keyed and
//! derive-key modes the secret key words pass only through the
//! compression function. No formal constant-time guarantee is claimed,
//! and no defense against power or cache-probing attacks is offered.
//!
//! Supported modes:
//! - Plain hashing via [`blake3`] / [`Blake3::new`]
//! - Keyed hashing (MAC/PRF) via [`blake3_keyed`] / [`Blake3::new_keyed`]
//! - Key derivation via [`blake3_derive_key`] / [`Blake3::new_derive_key`]
//! - Extendable output via [`Blake3::finalize_xof`] / [`blake3_xof`]

/// Default digest length in bytes.
pub const OUT_LEN: usize = 32;
/// Key length for keyed hashing and key derivation output in bytes.
pub const KEY_LEN: usize = 32;
/// Compression block length in bytes.
pub const BLOCK_LEN: usize = 64;
/// Chunk length in bytes (16 blocks).
pub const CHUNK_LEN: usize = 1024;

const IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

const CHUNK_START: u32 = 1 << 0;
const CHUNK_END: u32 = 1 << 1;
const PARENT: u32 = 1 << 2;
const ROOT: u32 = 1 << 3;
const KEYED_HASH: u32 = 1 << 4;
const DERIVE_KEY_CONTEXT: u32 = 1 << 5;
const DERIVE_KEY_MATERIAL: u32 = 1 << 6;

/// Maximum number of chaining values that can be stacked: one per bit of
/// the 64-bit chunk counter.
const MAX_DEPTH: usize = 54;

#[inline]
fn g(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

fn round(state: &mut [u32; 16], m: &[u32; 16]) {
    // Columns.
    g(state, 0, 4, 8, 12, m[0], m[1]);
    g(state, 1, 5, 9, 13, m[2], m[3]);
    g(state, 2, 6, 10, 14, m[4], m[5]);
    g(state, 3, 7, 11, 15, m[6], m[7]);
    // Diagonals.
    g(state, 0, 5, 10, 15, m[8], m[9]);
    g(state, 1, 6, 11, 12, m[10], m[11]);
    g(state, 2, 7, 8, 13, m[12], m[13]);
    g(state, 3, 4, 9, 14, m[14], m[15]);
}

fn compress(
    cv: &[u32; 8],
    block_words: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [0u32; 16];
    state[..8].copy_from_slice(cv);
    state[8..12].copy_from_slice(&IV[..4]);
    state[12] = counter as u32;
    state[13] = (counter >> 32) as u32;
    state[14] = block_len;
    state[15] = flags;

    let mut m = *block_words;
    for r in 0..7 {
        round(&mut state, &m);
        if r != 6 {
            let mut permuted = [0u32; 16];
            for i in 0..16 {
                permuted[i] = m[MSG_PERMUTATION[i]];
            }
            m = permuted;
        }
    }

    for i in 0..8 {
        state[i] ^= state[i + 8];
        state[i + 8] ^= cv[i];
    }
    state
}

fn first_8(words: &[u32; 16]) -> [u32; 8] {
    let mut out = [0u32; 8];
    out.copy_from_slice(&words[..8]);
    out
}

fn words_from_block(block: &[u8; 64]) -> [u32; 16] {
    let mut words = [0u32; 16];
    for (i, chunk) in block.chunks_exact(4).enumerate() {
        words[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    words
}

fn words_from_key(key: &[u8; 32]) -> [u32; 8] {
    let mut words = [0u32; 8];
    for (i, chunk) in key.chunks_exact(4).enumerate() {
        words[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    words
}

#[derive(Clone, Copy)]
struct Output {
    input_cv: [u32; 8],
    block_words: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    fn chaining_value(&self) -> [u32; 8] {
        first_8(&compress(
            &self.input_cv,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags,
        ))
    }

    fn root_output_bytes(&self, out: &mut [u8]) {
        let mut counter = 0u64;
        for chunk in out.chunks_mut(64) {
            let words = compress(
                &self.input_cv,
                &self.block_words,
                counter,
                self.block_len,
                self.flags | ROOT,
            );
            let mut block = [0u8; 64];
            for (i, word) in words.iter().enumerate() {
                block[4 * i..4 * i + 4].copy_from_slice(&word.to_le_bytes());
            }
            chunk.copy_from_slice(&block[..chunk.len()]);
            counter += 1;
        }
    }
}

fn parent_output(
    left_cv: [u32; 8],
    right_cv: [u32; 8],
    key: &[u32; 8],
    flags: u32,
) -> Output {
    let mut block_words = [0u32; 16];
    block_words[..8].copy_from_slice(&left_cv);
    block_words[8..].copy_from_slice(&right_cv);
    Output {
        input_cv: *key,
        block_words,
        counter: 0,
        block_len: BLOCK_LEN as u32,
        flags: flags | PARENT,
    }
}

/// Streaming BLAKE3 hasher.
///
/// Supports the three standard modes (plain, keyed, key derivation) and
/// extendable output. Input may be supplied in arbitrary chunk sizes;
/// results are identical to the one-shot functions.
#[derive(Clone, Debug)]
pub struct Blake3 {
    key: [u32; 8],
    flags: u32,
    cv_stack: [[u32; 8]; MAX_DEPTH],
    cv_stack_len: usize,
    // Current chunk state.
    chunk_cv: [u32; 8],
    chunk_counter: u64,
    block: [u8; BLOCK_LEN],
    block_len: usize,
    blocks_compressed: u8,
}

impl Blake3 {
    fn with_key(key: [u32; 8], flags: u32) -> Self {
        Blake3 {
            key,
            flags,
            cv_stack: [[0u32; 8]; MAX_DEPTH],
            cv_stack_len: 0,
            chunk_cv: key,
            chunk_counter: 0,
            block: [0u8; BLOCK_LEN],
            block_len: 0,
            blocks_compressed: 0,
        }
    }

    /// Creates a new hasher for regular (unkeyed) hashing.
    pub fn new() -> Self {
        Self::with_key(IV, 0)
    }

    /// Creates a new hasher for keyed hashing (MAC/PRF), using a
    /// 32-byte key.
    pub fn new_keyed(key: &[u8; KEY_LEN]) -> Self {
        Self::with_key(words_from_key(key), KEYED_HASH)
    }

    /// Creates a new hasher for key derivation. The context string must
    /// be hardcoded and application-specific; the derived key material
    /// is supplied later via [`Blake3::update`].
    pub fn new_derive_key(context: &str) -> Self {
        let mut context_hasher = Self::with_key(IV, DERIVE_KEY_CONTEXT);
        context_hasher.update(context.as_bytes());
        let context_key = context_hasher.finalize();
        Self::with_key(words_from_key(&context_key), DERIVE_KEY_MATERIAL)
    }

    fn chunk_len(&self) -> usize {
        BLOCK_LEN * self.blocks_compressed as usize + self.block_len
    }

    fn chunk_output(&self) -> Output {
        let flags = self.flags
            | CHUNK_END
            | if self.blocks_compressed == 0 {
                CHUNK_START
            } else {
                0
            };
        Output {
            input_cv: self.chunk_cv,
            block_words: words_from_block(&self.block),
            counter: self.chunk_counter,
            block_len: self.block_len as u32,
            flags,
        }
    }

    fn push_chunk_cv(&mut self, mut new_cv: [u32; 8], mut total_chunks: u64) {
        while total_chunks & 1 == 0 {
            let left = self.cv_stack[self.cv_stack_len - 1];
            self.cv_stack_len -= 1;
            new_cv = parent_output(left, new_cv, &self.key, self.flags).chaining_value();
            total_chunks >>= 1;
        }
        self.cv_stack[self.cv_stack_len] = new_cv;
        self.cv_stack_len += 1;
    }

    fn update_chunk(&mut self, mut input: &[u8]) {
        while !input.is_empty() {
            if self.block_len == BLOCK_LEN {
                // More input follows, so this block cannot carry CHUNK_END.
                let flags = self.flags
                    | if self.blocks_compressed == 0 {
                        CHUNK_START
                    } else {
                        0
                    };
                let words = words_from_block(&self.block);
                let out = compress(
                    &self.chunk_cv,
                    &words,
                    self.chunk_counter,
                    BLOCK_LEN as u32,
                    flags,
                );
                self.chunk_cv = first_8(&out);
                self.blocks_compressed += 1;
                self.block_len = 0;
                self.block = [0u8; BLOCK_LEN];
            }
            let space = BLOCK_LEN - self.block_len;
            let take = space.min(input.len());
            self.block[self.block_len..self.block_len + take].copy_from_slice(&input[..take]);
            self.block_len += take;
            input = &input[take..];
        }
    }

    /// Feeds more input into the hasher.
    ///
    /// This method is incremental: any sequence of `update` calls yields
    /// the same digest as hashing the concatenated input at once.
    pub fn update(&mut self, mut input: &[u8]) -> &mut Self {
        while !input.is_empty() {
            if self.chunk_len() == CHUNK_LEN {
                let cv = self.chunk_output().chaining_value();
                self.push_chunk_cv(cv, self.chunk_counter + 1);
                self.chunk_counter += 1;
                self.chunk_cv = self.key;
                self.block = [0u8; BLOCK_LEN];
                self.block_len = 0;
                self.blocks_compressed = 0;
            }
            let space = CHUNK_LEN - self.chunk_len();
            let take = space.min(input.len());
            self.update_chunk(&input[..take]);
            input = &input[take..];
        }
        self
    }

    fn final_output(&self) -> Output {
        let mut output = self.chunk_output();
        let mut remaining = self.cv_stack_len;
        while remaining > 0 {
            remaining -= 1;
            output = parent_output(
                self.cv_stack[remaining],
                output.chaining_value(),
                &self.key,
                self.flags,
            );
        }
        output.flags |= ROOT;
        output
    }

    /// Finalizes the hash and returns the default 32-byte digest.
    ///
    /// This does not consume the hasher; calling it repeatedly yields the
    /// same digest.
    pub fn finalize(&self) -> [u8; OUT_LEN] {
        let mut out = [0u8; OUT_LEN];
        self.final_output().root_output_bytes(&mut out);
        out
    }

    /// Finalizes the hash and fills `out` with extendable output (XOF).
    ///
    /// Any length is accepted; the first 32 bytes equal [`Blake3::finalize`].
    pub fn finalize_xof(&self, out: &mut [u8]) {
        self.final_output().root_output_bytes(out);
    }

    /// Finalizes the hash and returns `len` bytes of extendable output.
    pub fn finalize_xof_vec(&self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        self.finalize_xof(&mut out);
        out
    }
}

impl Default for Blake3 {
    fn default() -> Self {
        Self::new()
    }
}

/// Computes the 32-byte BLAKE3 hash of `data`.
pub fn blake3(data: &[u8]) -> [u8; OUT_LEN] {
    let mut hasher = Blake3::new();
    hasher.update(data);
    hasher.finalize()
}

/// Computes the 32-byte keyed BLAKE3 hash (MAC/PRF) of `data`.
pub fn blake3_keyed(key: &[u8; KEY_LEN], data: &[u8]) -> [u8; OUT_LEN] {
    let mut hasher = Blake3::new_keyed(key);
    hasher.update(data);
    hasher.finalize()
}

/// Derives a 32-byte key from `context` and `material` using BLAKE3's
/// key-derivation mode.
pub fn blake3_derive_key(context: &str, material: &[u8]) -> [u8; OUT_LEN] {
    let mut hasher = Blake3::new_derive_key(context);
    hasher.update(material);
    hasher.finalize()
}

/// Fills `out` with extendable output of the BLAKE3 hash of `data`.
pub fn blake3_xof(data: &[u8], out: &mut [u8]) {
    let mut hasher = Blake3::new();
    hasher.update(data);
    hasher.finalize_xof(out);
}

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

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    const KEYED_KEY: &[u8; 32] = b"whats the Elvish word for friend";
    const DERIVE_CONTEXT: &str = "BLAKE3 2019-12-27 16:29:52 test vectors context";

    #[test]
    fn known_vectors_empty_and_abc() {
        assert_eq!(
            hex_encode(&blake3(b"")),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(
            hex_encode(&blake3(b"abc")),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
    }

    #[test]
    fn pattern_input_vectors_across_chunk_boundaries() {
        // Input pattern is bytes[i] = i mod 251. Expected digests were
        // generated independently from a Python BLAKE3 reference that
        // reproduces the published empty/"abc" vectors.
        const VECTORS: &[(usize, &str)] = &[
            (0, "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"),
            (1, "2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213"),
            (2, "7b7015bb92cf0b318037702a6cdd81dee41224f734684c2c122cd6359cb1ee63"),
            (3, "e1be4d7a8ab5560aa4199eea339849ba8e293d55ca0a81006726d184519e647f"),
            (4, "f30f5ab28fe047904037f77b6da4fea1e27241c5d132638d8bedce9d40494f32"),
            (63, "e9bc37a594daad83be9470df7f7b3798297c3d834ce80ba85d6e207627b7db7b"),
            (64, "4eed7141ea4a5cd4b788606bd23f46e212af9cacebacdc7d1f4c6dc7f2511b98"),
            (65, "de1e5fa0be70df6d2be8fffd0e99ceaa8eb6e8c93a63f2d8d1c30ecb6b263dee"),
            (1023, "10108970eeda3eb932baac1428c7a2163b0e924c9a9e25b35bba72b28f70bd11"),
            (1024, "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7"),
            (1025, "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444"),
            (2048, "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"),
            (2049, "5f4d72f40d7a5f82b15ca2b2e44b1de3c2ef86c426c95c1af0b6879522563030"),
            (3072, "b98cb0ff3623be03326b373de6b9095218513e64f1ee2edd2525c7ad1e5cffd2"),
            (4096, "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969"),
            (8192, "aae792484c8efe4f19e2ca7d371d8c467ffb10748d8a5a1ae579948f718a2a63"),
        ];
        for &(len, expected) in VECTORS {
            let input = pattern(len);
            assert_eq!(hex_encode(&blake3(&input)), expected, "len={len}");
        }
    }

    #[test]
    fn streaming_matches_one_shot_for_arbitrary_splits() {
        let data = pattern(5000);
        let expected = blake3(&data);
        for step in [1usize, 7, 63, 64, 65, 127, 128, 1023, 1024, 1025, 2048, 4999, 5000] {
            let mut hasher = Blake3::new();
            for chunk in data.chunks(step) {
                hasher.update(chunk);
            }
            assert_eq!(hasher.finalize(), expected, "step={step}");
            // Finalize is non-consuming and repeatable.
            assert_eq!(hasher.finalize(), expected);
        }
        // Empty updates must not change state.
        let mut hasher = Blake3::new();
        hasher.update(&[]);
        for chunk in data.chunks(100) {
            hasher.update(&[]);
            hasher.update(chunk);
        }
        assert_eq!(hasher.finalize(), expected);
    }

    #[test]
    fn xof_matches_reference_vectors() {
        let mut out = [0u8; 131];
        blake3_xof(b"", &mut out);
        assert_eq!(
            hex_encode(&out),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262\
             e00f03e7b69af26b7faaf09fcd333050338ddfe085b8cc869ca98b206c08243a\
             26f5487789e8f660afe6c99ef9e0c52b92e7393024a80459cf91f476f9ffdbda\
             7001c22e159b402631f277ca96f2defdf1078282314e763699a31c5363165421cce14d"
        );

        let data = pattern(1024);
        let mut out = [0u8; 131];
        blake3_xof(&data, &mut out);
        assert_eq!(
            hex_encode(&out),
            "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7\
             1cf8107265ecdaf8505b95d8fcec83a98a6a96ea5109d2c179c47a387ffbb404\
             756f6eeae7883b446b70ebb144527c2075ab8ab204c0086bb22b7c93d465efc5\
             7f8d917f0b385c6df265e77003b85102967486ed57db5c5ca170ba441427ed9a\
             fa684e"
        );
    }

    #[test]
    fn xof_prefix_consistency_and_streaming() {
        let data = pattern(2050);
        let mut long = [0u8; 300];
        let mut hasher = Blake3::new();
        for chunk in data.chunks(33) {
            hasher.update(chunk);
        }
        hasher.finalize_xof(&mut long);
        assert_eq!(&long[..32], &blake3(&data));

        // Output produced via finalize_xof_vec matches finalize_xof.
        assert_eq!(hasher.finalize_xof_vec(300), long);
        // Shorter requests are prefixes of longer ones.
        let mut short = [0u8; 64];
        hasher.finalize_xof(&mut short);
        assert_eq!(&short[..], &long[..64]);
        assert!(hasher.finalize_xof_vec(0).is_empty());
    }

    #[test]
    fn keyed_hash_matches_reference_vectors() {
        assert_eq!(
            hex_encode(&blake3_keyed(KEYED_KEY, b"")),
            "92b2b75604ed3c761f9d6f62392c8a9227ad0ea3f09573e783f1498a4ed60d26"
        );
        assert_eq!(
            hex_encode(&blake3_keyed(KEYED_KEY, &pattern(64))),
            "ba8ced36f327700d213f120b1a207a3b8c04330528586f414d09f2f7d9ccb7e6"
        );
        assert_eq!(
            hex_encode(&blake3_keyed(KEYED_KEY, &pattern(1024))),
            "75c46f6f3d9eb4f55ecaaee480db732e6c2105546f1e675003687c31719c7ba4"
        );
        assert_eq!(
            hex_encode(&blake3_keyed(KEYED_KEY, &pattern(2049))),
            "9f29700902f7c86e514ddc4df1e3049f258b2472b6dd5267f61bf13983b78dd5"
        );
    }

    #[test]
    fn derive_key_matches_reference_vectors() {
        assert_eq!(
            hex_encode(&blake3_derive_key(DERIVE_CONTEXT, &pattern(0))),
            "2cc39783c223154fea8dfb7c1b1660f2ac2dcbd1c1de8277b0b0dd39b7e50d7d"
        );
        assert_eq!(
            hex_encode(&blake3_derive_key(DERIVE_CONTEXT, &pattern(64))),
            "a5c4a7053fa86b64746d4bb688d06ad1f02a18fce9afd3e818fefaa7126bf73e"
        );
        assert_eq!(
            hex_encode(&blake3_derive_key(DERIVE_CONTEXT, &pattern(1024))),
            "7356cd7720d5b66b6d0697eb3177d9f8d73a4a5c5e968896eb6a689684302706"
        );
    }

    #[test]
    fn modes_are_domain_separated() {
        let data = pattern(300);
        let plain = blake3(&data);
        let keyed = blake3_keyed(KEYED_KEY, &data);
        let derived_a = blake3_derive_key(DERIVE_CONTEXT, &data);
        let derived_b = blake3_derive_key("another application context", &data);
        assert_ne!(plain, keyed);
        assert_ne!(plain, derived_a);
        assert_ne!(keyed, derived_a);
        assert_ne!(derived_a, derived_b);

        // Keyed hashing must be sensitive to every key byte position
        // sample and to the input.
        let other_key = {
            let mut k = *KEYED_KEY;
            k[0] ^= 1;
            k
        };
        assert_ne!(blake3_keyed(&other_key, &data), keyed);
        assert_ne!(blake3_keyed(KEYED_KEY, b"different"), keyed);
    }

    #[test]
    fn hasher_clone_and_default() {
        let mut a = Blake3::default();
        a.update(&pattern(1500));
        let mut b = a.clone();
        a.update(b"tail-a");
        b.update(b"tail-b");
        assert_ne!(a.finalize(), b.finalize());

        let mut direct_a = Blake3::new();
        direct_a.update(&pattern(1500));
        direct_a.update(b"tail-a");
        assert_eq!(a.finalize(), direct_a.finalize());
    }
}
