//! Built-in 5x7 bitmap font and text rasterization.
//!
//! # Font format
//!
//! The font covers printable ASCII (`0x20..=0x7E`, 95 glyphs), Latin-1
//! Supplement (`0xA0..=0xFF`) letters and selected symbols, and a small set
//! of common typographic Unicode code points (euro sign, en/em dash, curly
//! quotes, ellipsis, bullet).
//!
//! Each glyph is five columns stored as `[u8; 5]`; each byte uses its low
//! seven bits, where bit 0 is the top row and bit 6 is the bottom row. A set
//! bit is foreground. Columns are ordered left to right. Glyphs are rendered
//! at [`FONT_WIDTH`] x [`FONT_HEIGHT`] logical pixels and separated
//! horizontally by [`FONT_SPACING`] logical pixels (there is no extra
//! spacing after the last glyph of a line).
//!
//! Latin-1 accented letters are composed at compile time by overlaying a
//! small accent (grave, acute, circumflex, tilde, diaeresis, ring, cedilla
//! or stroke) on the base ASCII letter glyph. This is a legible 5x7 bitmap
//! approximation, not a typographic typeface; some accents overlap the top
//! row of uppercase glyphs and symbols such as `£`, `¥`, `€`, `©` and `®`
//! are compact hand-drawn 5x7 shapes.
//!
//! Characters not covered by any table (including control characters and
//! unsupported scripts/emoji) map to a hollow replacement box glyph
//! ([`REPLACEMENT_CHAR`] = U+FFFD) so text width stays predictable and
//! every character occupies one cell. Space (`0x20`) has no set bits and
//! therefore draws no pixels.

use crate::{Color, Framebuffer};

/// Width of one glyph cell in logical pixels.
pub const FONT_WIDTH: i32 = 5;
/// Height of one glyph cell in logical pixels.
pub const FONT_HEIGHT: i32 = 7;
/// Horizontal gap between adjacent glyph cells in logical pixels.
pub const FONT_SPACING: i32 = 1;
/// First code point covered by the built-in font (`' '`).
pub const FONT_FIRST: u8 = 0x20;
/// Last code point covered by the built-in font (`'~'`).
pub const FONT_LAST: u8 = 0x7E;
/// Replacement character used for unsupported characters (`U+FFFD`).
///
/// Unsupported characters render as a hollow box glyph rather than the
/// printable `?` character.
pub const REPLACEMENT_CHAR: char = '\u{FFFD}';

/// 5x7 glyph table for ASCII `0x20..=0x7E` in code-point order.
///
/// Each glyph is five columns; bit 0 is the top row and bit 6 the bottom row.
pub const GLYPHS: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], // 0x20 ' '
    [0x00, 0x00, 0x5F, 0x00, 0x00], // 0x21 '!'
    [0x00, 0x07, 0x00, 0x07, 0x00], // 0x22 '"'
    [0x14, 0x7F, 0x14, 0x7F, 0x14], // 0x23 '#'
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], // 0x24 '$'
    [0x23, 0x13, 0x08, 0x64, 0x62], // 0x25 '%'
    [0x36, 0x49, 0x55, 0x22, 0x50], // 0x26 '&'
    [0x00, 0x05, 0x03, 0x00, 0x00], // 0x27 '\''
    [0x00, 0x1C, 0x22, 0x41, 0x00], // 0x28 '('
    [0x00, 0x41, 0x22, 0x1C, 0x00], // 0x29 ')'
    [0x14, 0x08, 0x3E, 0x08, 0x14], // 0x2A '*'
    [0x08, 0x08, 0x3E, 0x08, 0x08], // 0x2B '+'
    [0x00, 0x50, 0x30, 0x00, 0x00], // 0x2C ','
    [0x08, 0x08, 0x08, 0x08, 0x08], // 0x2D '-'
    [0x00, 0x60, 0x60, 0x00, 0x00], // 0x2E '.'
    [0x20, 0x10, 0x08, 0x04, 0x02], // 0x2F '/'
    [0x3E, 0x51, 0x49, 0x45, 0x3E], // 0x30 '0'
    [0x00, 0x42, 0x7F, 0x40, 0x00], // 0x31 '1'
    [0x42, 0x61, 0x51, 0x49, 0x46], // 0x32 '2'
    [0x21, 0x41, 0x45, 0x4B, 0x31], // 0x33 '3'
    [0x18, 0x14, 0x12, 0x7F, 0x10], // 0x34 '4'
    [0x27, 0x45, 0x45, 0x45, 0x39], // 0x35 '5'
    [0x3C, 0x4A, 0x49, 0x49, 0x30], // 0x36 '6'
    [0x01, 0x71, 0x09, 0x05, 0x03], // 0x37 '7'
    [0x36, 0x49, 0x49, 0x49, 0x36], // 0x38 '8'
    [0x06, 0x49, 0x49, 0x29, 0x1E], // 0x39 '9'
    [0x00, 0x36, 0x36, 0x00, 0x00], // 0x3A ':'
    [0x00, 0x56, 0x36, 0x00, 0x00], // 0x3B ';'
    [0x00, 0x08, 0x14, 0x22, 0x41], // 0x3C '<'
    [0x14, 0x14, 0x14, 0x14, 0x14], // 0x3D '='
    [0x41, 0x22, 0x14, 0x08, 0x00], // 0x3E '>'
    [0x02, 0x01, 0x51, 0x09, 0x06], // 0x3F '?'
    [0x32, 0x49, 0x79, 0x41, 0x3E], // 0x40 '@'
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // 0x41 'A'
    [0x7F, 0x49, 0x49, 0x49, 0x36], // 0x42 'B'
    [0x3E, 0x41, 0x41, 0x41, 0x22], // 0x43 'C'
    [0x7F, 0x41, 0x41, 0x22, 0x1C], // 0x44 'D'
    [0x7F, 0x49, 0x49, 0x49, 0x41], // 0x45 'E'
    [0x7F, 0x09, 0x09, 0x09, 0x01], // 0x46 'F'
    [0x3E, 0x41, 0x49, 0x49, 0x7A], // 0x47 'G'
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // 0x48 'H'
    [0x00, 0x41, 0x7F, 0x41, 0x00], // 0x49 'I'
    [0x20, 0x40, 0x41, 0x3F, 0x01], // 0x4A 'J'
    [0x7F, 0x08, 0x14, 0x22, 0x41], // 0x4B 'K'
    [0x7F, 0x40, 0x40, 0x40, 0x40], // 0x4C 'L'
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // 0x4D 'M'
    [0x7F, 0x04, 0x08, 0x10, 0x7F], // 0x4E 'N'
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // 0x4F 'O'
    [0x7F, 0x09, 0x09, 0x09, 0x06], // 0x50 'P'
    [0x3E, 0x41, 0x51, 0x21, 0x5E], // 0x51 'Q'
    [0x7F, 0x09, 0x19, 0x29, 0x46], // 0x52 'R'
    [0x46, 0x49, 0x49, 0x49, 0x31], // 0x53 'S'
    [0x01, 0x01, 0x7F, 0x01, 0x01], // 0x54 'T'
    [0x3F, 0x40, 0x40, 0x40, 0x3F], // 0x55 'U'
    [0x1F, 0x20, 0x40, 0x20, 0x1F], // 0x56 'V'
    [0x3F, 0x40, 0x38, 0x40, 0x3F], // 0x57 'W'
    [0x63, 0x14, 0x08, 0x14, 0x63], // 0x58 'X'
    [0x07, 0x08, 0x70, 0x08, 0x07], // 0x59 'Y'
    [0x61, 0x51, 0x49, 0x45, 0x43], // 0x5A 'Z'
    [0x00, 0x7F, 0x41, 0x41, 0x00], // 0x5B '['
    [0x02, 0x04, 0x08, 0x10, 0x20], // 0x5C '\\'
    [0x00, 0x41, 0x41, 0x7F, 0x00], // 0x5D ']'
    [0x04, 0x02, 0x01, 0x02, 0x04], // 0x5E '^'
    [0x40, 0x40, 0x40, 0x40, 0x40], // 0x5F '_'
    [0x00, 0x01, 0x02, 0x04, 0x00], // 0x60 '`'
    [0x20, 0x54, 0x54, 0x54, 0x78], // 0x61 'a'
    [0x7F, 0x48, 0x44, 0x44, 0x38], // 0x62 'b'
    [0x38, 0x44, 0x44, 0x44, 0x20], // 0x63 'c'
    [0x38, 0x44, 0x44, 0x48, 0x7F], // 0x64 'd'
    [0x38, 0x54, 0x54, 0x54, 0x18], // 0x65 'e'
    [0x08, 0x7E, 0x09, 0x01, 0x02], // 0x66 'f'
    [0x0C, 0x52, 0x52, 0x52, 0x3E], // 0x67 'g'
    [0x7F, 0x08, 0x04, 0x04, 0x78], // 0x68 'h'
    [0x00, 0x44, 0x7D, 0x40, 0x00], // 0x69 'i'
    [0x20, 0x40, 0x44, 0x3D, 0x00], // 0x6A 'j'
    [0x7F, 0x10, 0x28, 0x44, 0x00], // 0x6B 'k'
    [0x00, 0x41, 0x7F, 0x40, 0x00], // 0x6C 'l'
    [0x7C, 0x04, 0x18, 0x04, 0x78], // 0x6D 'm'
    [0x7C, 0x08, 0x04, 0x04, 0x78], // 0x6E 'n'
    [0x38, 0x44, 0x44, 0x44, 0x38], // 0x6F 'o'
    [0x7C, 0x14, 0x14, 0x14, 0x08], // 0x70 'p'
    [0x08, 0x14, 0x14, 0x18, 0x7C], // 0x71 'q'
    [0x7C, 0x08, 0x04, 0x04, 0x08], // 0x72 'r'
    [0x48, 0x54, 0x54, 0x54, 0x20], // 0x73 's'
    [0x04, 0x3F, 0x44, 0x40, 0x20], // 0x74 't'
    [0x3C, 0x40, 0x40, 0x20, 0x7C], // 0x75 'u'
    [0x1C, 0x20, 0x40, 0x20, 0x1C], // 0x76 'v'
    [0x3C, 0x40, 0x30, 0x40, 0x3C], // 0x77 'w'
    [0x44, 0x28, 0x10, 0x28, 0x44], // 0x78 'x'
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // 0x79 'y'
    [0x44, 0x64, 0x54, 0x4C, 0x44], // 0x7A 'z'
    [0x00, 0x08, 0x36, 0x41, 0x00], // 0x7B '{'
    [0x00, 0x00, 0x7F, 0x00, 0x00], // 0x7C '|'
    [0x00, 0x41, 0x36, 0x08, 0x00], // 0x7D '}'
    [0x10, 0x08, 0x08, 0x10, 0x08], // 0x7E '~'
];

/// Hollow replacement box drawn for unsupported characters.
static REPLACEMENT_GLYPH: [u8; 5] = [0x7F, 0x41, 0x41, 0x41, 0x7F];

// Accent overlays: only the top rows (bits 0..1) except cedilla, which sits
// on the bottom rows. Overlaying on uppercase glyphs may touch their top row.
const ACCENT_GRAVE: [u8; 5] = [0x00, 0x02, 0x01, 0x00, 0x00];
const ACCENT_ACUTE: [u8; 5] = [0x00, 0x01, 0x02, 0x00, 0x00];
const ACCENT_CIRCUMFLEX: [u8; 5] = [0x00, 0x02, 0x01, 0x02, 0x00];
const ACCENT_TILDE: [u8; 5] = [0x02, 0x01, 0x02, 0x01, 0x00];
const ACCENT_DIAERESIS: [u8; 5] = [0x00, 0x01, 0x00, 0x01, 0x00];
const ACCENT_RING: [u8; 5] = [0x00, 0x03, 0x03, 0x00, 0x00];
const ACCENT_CEDILLA: [u8; 5] = [0x00, 0x00, 0x40, 0x60, 0x00];
const ACCENT_STROKE: [u8; 5] = [0x20, 0x10, 0x08, 0x04, 0x02];

const fn ascii_glyph(byte: u8) -> [u8; 5] {
    GLYPHS[(byte - FONT_FIRST) as usize]
}

const fn overlay(base: [u8; 5], accent: [u8; 5]) -> [u8; 5] {
    [
        base[0] | accent[0],
        base[1] | accent[1],
        base[2] | accent[2],
        base[3] | accent[3],
        base[4] | accent[4],
    ]
}

const fn accented(base: u8, accent: [u8; 5]) -> [u8; 5] {
    overlay(ascii_glyph(base), accent)
}

/// Returns the 5x7 glyph for one Latin-1 Supplement code point (`0xA0..=0xFF`).
const fn latin1_glyph(code: u8) -> [u8; 5] {
    match code {
        // No-break space and soft hyphen draw nothing.
        0xA0 | 0xAD => [0, 0, 0, 0, 0],
        0xA3 => [0x3C, 0x4A, 0x7F, 0x42, 0x3C], // £
        0xA5 => [0x03, 0x0A, 0x7C, 0x0A, 0x03], // ¥
        0xA9 => [0x3E, 0x41, 0x5D, 0x41, 0x3E], // ©
        0xAE => [0x3E, 0x41, 0x5D, 0x49, 0x36], // ®
        0xB0 => [0x00, 0x07, 0x05, 0x07, 0x00], // °
        0xB1 => [0x44, 0x44, 0x5F, 0x44, 0x44], // ±
        0xD7 => [0x22, 0x14, 0x08, 0x14, 0x22], // ×
        0xF7 => [0x10, 0x10, 0x14, 0x10, 0x10], // ÷
        // Uppercase accented letters.
        0xC0 => accented(b'A', ACCENT_GRAVE),
        0xC1 => accented(b'A', ACCENT_ACUTE),
        0xC2 => accented(b'A', ACCENT_CIRCUMFLEX),
        0xC3 => accented(b'A', ACCENT_TILDE),
        0xC4 => accented(b'A', ACCENT_DIAERESIS),
        0xC5 => accented(b'A', ACCENT_RING),
        0xC6 => [0x7E, 0x11, 0x7D, 0x12, 0x7C], // Æ
        0xC7 => accented(b'C', ACCENT_CEDILLA),
        0xC8 => accented(b'E', ACCENT_GRAVE),
        0xC9 => accented(b'E', ACCENT_ACUTE),
        0xCA => accented(b'E', ACCENT_CIRCUMFLEX),
        0xCB => accented(b'E', ACCENT_DIAERESIS),
        0xCC => accented(b'I', ACCENT_GRAVE),
        0xCD => accented(b'I', ACCENT_ACUTE),
        0xCE => accented(b'I', ACCENT_CIRCUMFLEX),
        0xCF => accented(b'I', ACCENT_DIAERESIS),
        0xD0 => overlay(ascii_glyph(b'D'), [0x08, 0x08, 0x08, 0x08, 0x08]), // Ð
        0xD1 => accented(b'N', ACCENT_TILDE),
        0xD2 => accented(b'O', ACCENT_GRAVE),
        0xD3 => accented(b'O', ACCENT_ACUTE),
        0xD4 => accented(b'O', ACCENT_CIRCUMFLEX),
        0xD5 => accented(b'O', ACCENT_TILDE),
        0xD6 => accented(b'O', ACCENT_DIAERESIS),
        0xD8 => accented(b'O', ACCENT_STROKE),
        0xD9 => accented(b'U', ACCENT_GRAVE),
        0xDA => accented(b'U', ACCENT_ACUTE),
        0xDB => accented(b'U', ACCENT_CIRCUMFLEX),
        0xDC => accented(b'U', ACCENT_DIAERESIS),
        0xDD => accented(b'Y', ACCENT_ACUTE),
        0xDE => [0x7F, 0x14, 0x14, 0x14, 0x08], // Þ
        0xDF => [0x7E, 0x09, 0x15, 0x0A, 0x00], // ß
        // Lowercase accented letters.
        0xE0 => accented(b'a', ACCENT_GRAVE),
        0xE1 => accented(b'a', ACCENT_ACUTE),
        0xE2 => accented(b'a', ACCENT_CIRCUMFLEX),
        0xE3 => accented(b'a', ACCENT_TILDE),
        0xE4 => accented(b'a', ACCENT_DIAERESIS),
        0xE5 => accented(b'a', ACCENT_RING),
        0xE6 => [0x38, 0x54, 0x7C, 0x54, 0x78], // æ
        0xE7 => accented(b'c', ACCENT_CEDILLA),
        0xE8 => accented(b'e', ACCENT_GRAVE),
        0xE9 => accented(b'e', ACCENT_ACUTE),
        0xEA => accented(b'e', ACCENT_CIRCUMFLEX),
        0xEB => accented(b'e', ACCENT_DIAERESIS),
        0xEC => accented(b'i', ACCENT_GRAVE),
        0xED => accented(b'i', ACCENT_ACUTE),
        0xEE => accented(b'i', ACCENT_CIRCUMFLEX),
        0xEF => accented(b'i', ACCENT_DIAERESIS),
        0xF0 => overlay(ascii_glyph(b'd'), [0x08, 0x08, 0x08, 0x08, 0x08]), // ð
        0xF1 => accented(b'n', ACCENT_TILDE),
        0xF2 => accented(b'o', ACCENT_GRAVE),
        0xF3 => accented(b'o', ACCENT_ACUTE),
        0xF4 => accented(b'o', ACCENT_CIRCUMFLEX),
        0xF5 => accented(b'o', ACCENT_TILDE),
        0xF6 => accented(b'o', ACCENT_DIAERESIS),
        0xF8 => accented(b'o', ACCENT_STROKE),
        0xF9 => accented(b'u', ACCENT_GRAVE),
        0xFA => accented(b'u', ACCENT_ACUTE),
        0xFB => accented(b'u', ACCENT_CIRCUMFLEX),
        0xFC => accented(b'u', ACCENT_DIAERESIS),
        0xFD => accented(b'y', ACCENT_ACUTE),
        0xFE => [0x7F, 0x0A, 0x15, 0x15, 0x0A], // þ
        0xFF => accented(b'y', ACCENT_DIAERESIS),
        _ => REPLACEMENT_GLYPH,
    }
}

const LATIN1_FIRST: u32 = 0xA0;
const LATIN1_COUNT: usize = 96;

const fn build_latin1_glyphs() -> [[u8; 5]; LATIN1_COUNT] {
    let mut table = [[0u8; 5]; LATIN1_COUNT];
    let mut i = 0;
    while i < LATIN1_COUNT {
        table[i] = latin1_glyph(LATIN1_FIRST as u8 + i as u8);
        i += 1;
    }
    table
}

static LATIN1_GLYPHS: [[u8; 5]; LATIN1_COUNT] = build_latin1_glyphs();

/// Additional common Unicode punctuation/symbols outside Latin-1.
static UNICODE_EXTRAS: &[(u32, [u8; 5])] = &[
    (0x20AC, [0x3E, 0x49, 0x7F, 0x49, 0x3E]), // €
    (0x2013, [0x08, 0x08, 0x08, 0x00, 0x00]), // –
    (0x2014, [0x08, 0x08, 0x08, 0x08, 0x08]), // —
    (0x2018, [0x00, 0x03, 0x00, 0x00, 0x00]), // ‘
    (0x2019, [0x00, 0x03, 0x00, 0x00, 0x00]), // ’
    (0x201C, [0x00, 0x06, 0x05, 0x00, 0x00]), // “
    (0x201D, [0x00, 0x05, 0x06, 0x00, 0x00]), // ”
    (0x2022, [0x00, 0x1C, 0x1C, 0x1C, 0x00]), // •
    (0x2026, [0x40, 0x00, 0x40, 0x00, 0x40]), // …
];

/// Returns the glyph columns for `ch`.
///
/// Printable ASCII maps to its built-in glyph; Latin-1 Supplement letters
/// and selected symbols map to the extended table (accented letters are
/// composed from the base ASCII glyph plus an accent overlay); selected
/// Unicode punctuation maps to [`UNICODE_EXTRAS`]. Every other character,
/// including unsupported scripts and control characters, maps to the hollow
/// replacement box glyph ([`REPLACEMENT_CHAR`], U+FFFD).
pub fn glyph_for(ch: char) -> &'static [u8; 5] {
    let code = ch as u32;
    if (FONT_FIRST as u32..=FONT_LAST as u32).contains(&code) {
        return &GLYPHS[(code - FONT_FIRST as u32) as usize];
    }
    if (LATIN1_FIRST..LATIN1_FIRST + LATIN1_COUNT as u32).contains(&code) {
        return &LATIN1_GLYPHS[(code - LATIN1_FIRST) as usize];
    }
    for (codepoint, glyph) in UNICODE_EXTRAS {
        if *codepoint == code {
            return glyph;
        }
    }
    &REPLACEMENT_GLYPH
}

/// Returns the horizontal advance of a single character at `scale`.
///
/// Every character occupies one 5-pixel-wide glyph cell, including the
/// replacement box glyph, so the advance is `5 * scale` (saturating at
/// [`i32::MAX`]); `scale == 0` yields 0.
pub fn char_width(_ch: char, scale: u32) -> i32 {
    if scale == 0 {
        return 0;
    }
    let width = (FONT_WIDTH as u64).saturating_mul(scale as u64);
    if width > i32::MAX as u64 {
        i32::MAX
    } else {
        width as i32
    }
}

/// Returns the horizontal advance of `text` at `scale` in pixels.
///
/// The width is `(6 * n - 1) * scale` for `n > 0` characters, where each
/// character contributes 5 columns plus 1 spacing (the trailing spacing is
/// omitted). Empty text or `scale == 0` yields 0. Results saturate at
/// [`i32::MAX`]. Characters are counted as Unicode scalar values; unsupported
/// characters are replaced by `?` but still occupy one cell.
pub fn text_width(text: &str, scale: u32) -> i32 {
    if scale == 0 || text.is_empty() {
        return 0;
    }
    let cells = text.chars().count() as u64;
    let width = cells
        .saturating_mul((FONT_WIDTH as u64) + (FONT_SPACING as u64))
        .saturating_sub(FONT_SPACING as u64)
        .saturating_mul(scale as u64);
    if width > i32::MAX as u64 {
        i32::MAX
    } else {
        width as i32
    }
}

/// Draws `text` into `fb` at `(x, y)` with nearest-neighbor scaling.
///
/// `(x, y)` is the top-left corner of the first glyph cell. Each logical glyph
/// pixel becomes a `scale` by `scale` block. Drawing is clipped to the
/// framebuffer bounds and blended source-over using [`Color::blend_over`].
/// `scale == 0`, empty text, and fully transparent colors are no-ops. Large or
/// negative coordinates and very large scales are handled with saturating
/// 64-bit cursor arithmetic and never panic.
pub fn draw_text(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
    scale: u32,
) {
    let clip = (0i64, 0i64, fb.width as i64, fb.height as i64);
    draw_text_clipped(fb, x, y, text, color, scale, clip);
}

/// Internal text renderer with an explicit clip rectangle `(x0, y0, x1, y1)`
/// in pixels, where the right and bottom edges are exclusive.
pub(crate) fn draw_text_clipped(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
    scale: u32,
    clip: (i64, i64, i64, i64),
) {
    if scale == 0 || text.is_empty() || color.a == 0 {
        return;
    }
    if clip.0 >= clip.2 || clip.1 >= clip.3 {
        return;
    }

    let scale_i = scale as i64;
    let cell_w = FONT_WIDTH as i64 * scale_i;
    let glyph_h = FONT_HEIGHT as i64 * scale_i;
    let step_x = (FONT_WIDTH as i64 + FONT_SPACING as i64) * scale_i;
    let base_y = y as i64;
    let mut cursor_x = x as i64;

    for ch in text.chars() {
        // The cursor only moves right; once the cell starts at or past the
        // clip's right edge no later glyph can be visible.
        if cursor_x >= clip.2 {
            break;
        }
        let glyph_x1 = cursor_x + cell_w;
        let glyph_y1 = base_y + glyph_h;
        if glyph_x1 > clip.0 && glyph_y1 > clip.1 && base_y < clip.3 {
            let glyph = glyph_for(ch);
            let sx0 = cursor_x.max(clip.0);
            let sx1 = glyph_x1.min(clip.2);
            let sy0 = base_y.max(clip.1);
            let sy1 = glyph_y1.min(clip.3);
            let mut py = sy0;
            while py < sy1 {
                let row = ((py - base_y) / scale_i) as usize;
                let mut px = sx0;
                while px < sx1 {
                    let col = ((px - cursor_x) / scale_i) as usize;
                    if col < 5 && row < 7 && (glyph[col] >> row) & 1 != 0 {
                        fb.blend_pixel(px, py, color);
                    }
                    px += 1;
                }
                py += 1;
            }
        }
        match cursor_x.checked_add(step_x) {
            Some(next) => cursor_x = next,
            None => break,
        }
    }
}
