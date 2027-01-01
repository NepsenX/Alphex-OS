//! Small internal hexadecimal helpers (no external dependencies).

const LOWER: &[u8; 16] = b"0123456789abcdef";

/// Encodes bytes as lowercase hexadecimal.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(LOWER[(byte >> 4) as usize] as char);
        out.push(LOWER[(byte & 0x0f) as usize] as char);
    }
    out
}

fn nibble(byte: u8, allow_upper: bool) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' if allow_upper => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_exact(s: &str, len: usize, allow_upper: bool) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() != len || !len.is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(len / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = nibble(pair[0], allow_upper)?;
        let lo = nibble(pair[1], allow_upper)?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

/// Decodes a lowercase-only hexadecimal string of exactly `len` characters.
/// Returns `None` for uppercase input, wrong length, or non-hex characters.
pub(crate) fn decode_lower_exact(s: &str, len: usize) -> Option<Vec<u8>> {
    decode_exact(s, len, false)
}

/// Decodes a case-insensitive hexadecimal string of exactly `len` characters.
pub(crate) fn decode_ci_exact(s: &str, len: usize) -> Option<Vec<u8>> {
    decode_exact(s, len, true)
}

/// Copies `bytes` into a fixed-size array, returning `None` on length mismatch.
pub(crate) fn to_array<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
    <[u8; N]>::try_from(bytes).ok()
}
