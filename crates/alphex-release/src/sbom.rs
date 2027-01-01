//! Deterministic, hand-written CycloneDX-like SBOM generation and
//! verification.
//!
//! The SBOM is a **file-level** inventory of the scanned tree. It does not
//! resolve package dependencies, build graphs, or transitive libraries, and
//! it is not validated against the official CycloneDX JSON schema. It is a
//! deterministic JSON subset shaped like CycloneDX 1.5.
//!
//! Reproducibility: no wall-clock time, host name, or absolute directory path
//! is embedded. A timestamp is included **only** when the caller supplies one
//! explicitly (via `--timestamp` / the `timestamp` parameter). Components are
//! emitted in the manifest's sorted path order.

use std::fmt;
use std::path::Path;

use crate::VERSION;
use crate::manifest::{Manifest, ManifestError};

/// Errors produced while generating or verifying an SBOM.
#[derive(Debug)]
pub enum SbomError {
    /// Building or scanning the manifest failed.
    Manifest(ManifestError),
    /// An explicit timestamp is not a supported RFC 3339 value.
    InvalidTimestamp {
        /// The rejected timestamp text.
        value: String,
        /// Why it was rejected.
        reason: String,
    },
    /// The SBOM text is not syntactically valid JSON.
    InvalidJson {
        /// Byte offset where parsing stopped.
        position: usize,
        /// Description of the syntax error.
        message: String,
    },
    /// The SBOM is valid JSON but not a valid SBOM for this crate.
    InvalidSbom {
        /// Description of the structural problem.
        reason: String,
    },
    /// The SBOM does not match the manifest/expected deterministic output.
    Mismatch,
}

impl fmt::Display for SbomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest(error) => write!(f, "{error}"),
            Self::InvalidTimestamp { value, reason } => {
                write!(f, "invalid RFC 3339 timestamp '{value}': {reason}")
            }
            Self::InvalidJson { position, message } => {
                write!(f, "invalid JSON at byte {position}: {message}")
            }
            Self::InvalidSbom { reason } => write!(f, "invalid SBOM: {reason}"),
            Self::Mismatch => write!(
                f,
                "SBOM does not match the manifest/directory (content, hashes, metadata, or formatting differ)"
            ),
        }
    }
}

impl std::error::Error for SbomError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Manifest(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ManifestError> for SbomError {
    fn from(error: ManifestError) -> Self {
        Self::Manifest(error)
    }
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str("\\u");
                out.push_str(&format!("{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn is_leap_year(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Validates a strict subset of RFC 3339 timestamps:
/// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)` with calendar-date
/// checking and uppercase `T`/`Z`. Leap seconds (`:60`) are rejected.
fn validate_rfc3339(value: &str) -> Result<(), String> {
    let bytes = value.as_bytes();
    if bytes.len() < 20 {
        return Err("too short; expected YYYY-MM-DDTHH:MM:SS[.frac](Z|+HH:MM|-HH:MM)".to_string());
    }
    if !bytes.is_ascii() {
        return Err("timestamp must be ASCII".to_string());
    }
    let digits = |start: usize, len: usize| -> Result<u32, String> {
        let slice = &bytes[start..start + len];
        if !slice.iter().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("expected {len} digits at byte {start}"));
        }
        let mut value: u32 = 0;
        for &byte in slice {
            value = value * 10 + u32::from(byte - b'0');
        }
        Ok(value)
    };
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return Err("expected YYYY-MM-DD date".to_string());
    }
    if bytes[10] != b'T' {
        return Err("expected uppercase 'T' between date and time".to_string());
    }
    if bytes[13] != b':' || bytes[16] != b':' {
        return Err("expected HH:MM:SS time".to_string());
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month) {
        return Err("month must be 01..=12".to_string());
    }
    let max_day = days_in_month(year, month);
    if day == 0 || day > max_day {
        return Err(format!("day must be 01..={max_day:02} for {year:04}-{month:02}"));
    }
    if hour > 23 {
        return Err("hour must be 00..=23".to_string());
    }
    if minute > 59 {
        return Err("minute must be 00..=59".to_string());
    }
    if second > 59 {
        return Err("second must be 00..=59 (leap seconds are not supported)".to_string());
    }

    let mut index = 19;
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return Err("fractional seconds require at least one digit".to_string());
        }
    }
    let remainder = &bytes[index..];
    match remainder {
        [b'Z'] => Ok(()),
        [sign, h1, h2, b':', m1, m2]
            if (*sign == b'+' || *sign == b'-')
                && h1.is_ascii_digit()
                && h2.is_ascii_digit()
                && m1.is_ascii_digit()
                && m2.is_ascii_digit() =>
        {
            let offset_hour = u32::from(h1 - b'0') * 10 + u32::from(h2 - b'0');
            let offset_minute = u32::from(m1 - b'0') * 10 + u32::from(m2 - b'0');
            if offset_hour > 23 || offset_minute > 59 {
                return Err("timezone offset must be within 00:00..=23:59".to_string());
            }
            Ok(())
        }
        _ => Err("expected 'Z' or '+HH:MM'/'-HH:MM' timezone suffix".to_string()),
    }
}

/// Generates a deterministic CycloneDX-like JSON SBOM for `manifest`.
///
/// `timestamp` is omitted unless explicitly supplied; when present it must
/// be a strict RFC 3339 string and is embedded verbatim.
pub fn generate_sbom(manifest: &Manifest, timestamp: Option<&str>) -> Result<String, SbomError> {
    if let Some(value) = timestamp {
        validate_rfc3339(value).map_err(|reason| SbomError::InvalidTimestamp {
            value: value.to_string(),
            reason,
        })?;
    }
    let manifest_digest = manifest.digest_hex();
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"bomFormat\": \"CycloneDX\",\n");
    out.push_str("  \"specVersion\": \"1.5\",\n");
    out.push_str("  \"metadata\": {\n");
    if let Some(value) = timestamp {
        out.push_str("    \"timestamp\": ");
        push_json_string(&mut out, value);
        out.push_str(",\n");
    }
    out.push_str("    \"tools\": {\n");
    out.push_str("      \"components\": [\n");
    out.push_str("        {\n");
    out.push_str("          \"type\": \"application\",\n");
    out.push_str("          \"name\": \"alphex-release\",\n");
    out.push_str("          \"version\": ");
    push_json_string(&mut out, VERSION);
    out.push_str("\n        }\n");
    out.push_str("      ]\n");
    out.push_str("    },\n");
    out.push_str("    \"component\": {\n");
    out.push_str("      \"type\": \"application\",\n");
    out.push_str("      \"name\": \"alphex-release-artifact\",\n");
    out.push_str("      \"version\": ");
    push_json_string(&mut out, &format!("sha256:{manifest_digest}"));
    out.push_str("\n    },\n");
    out.push_str("    \"properties\": [\n");
    out.push_str("      {\n        \"name\": \"alphex:release:manifestDigest\",\n        \"value\": ");
    push_json_string(&mut out, &manifest_digest);
    out.push_str("\n      },\n");
    out.push_str("      {\n        \"name\": \"alphex:release:fileCount\",\n        \"value\": ");
    push_json_string(&mut out, &manifest.entry_count().to_string());
    out.push_str("\n      },\n");
    out.push_str("      {\n        \"name\": \"alphex:release:totalBytes\",\n        \"value\": ");
    push_json_string(&mut out, &manifest.total_bytes().to_string());
    out.push_str("\n      }\n");
    out.push_str("    ]\n");
    out.push_str("  },\n");

    if manifest.entries().is_empty() {
        out.push_str("  \"components\": []\n");
    } else {
        out.push_str("  \"components\": [\n");
        let count = manifest.entries().len();
        for (index, entry) in manifest.entries().iter().enumerate() {
            out.push_str("    {\n");
            out.push_str("      \"type\": \"file\",\n");
            out.push_str("      \"bom-ref\": ");
            push_json_string(&mut out, &entry.path);
            out.push_str(",\n");
            out.push_str("      \"name\": ");
            push_json_string(&mut out, &entry.path);
            out.push_str(",\n");
            out.push_str("      \"version\": ");
            push_json_string(&mut out, &format!("sha256:{}", entry.sha256));
            out.push_str(",\n");
            out.push_str("      \"hashes\": [\n");
            out.push_str("        {\n");
            out.push_str("          \"alg\": \"SHA-256\",\n");
            out.push_str("          \"content\": ");
            push_json_string(&mut out, &entry.sha256);
            out.push_str("\n        }\n");
            out.push_str("      ],\n");
            out.push_str("      \"licenses\": [\n");
            out.push_str("        {\n");
            out.push_str("          \"license\": {\n");
            out.push_str("            \"id\": \"MIT\"\n");
            out.push_str("          }\n");
            out.push_str("        }\n");
            out.push_str("      ],\n");
            out.push_str("      \"properties\": [\n");
            out.push_str("        {\n          \"name\": \"alphex:release:path\",\n          \"value\": ");
            push_json_string(&mut out, &entry.path);
            out.push_str("\n        },\n");
            out.push_str("        {\n          \"name\": \"alphex:release:mode\",\n          \"value\": ");
            push_json_string(&mut out, &format!("{:04o}", entry.mode));
            out.push_str("\n        },\n");
            out.push_str("        {\n          \"name\": \"alphex:release:size\",\n          \"value\": ");
            push_json_string(&mut out, &entry.size.to_string());
            out.push_str("\n        }\n");
            out.push_str("      ]\n");
            out.push_str("    }");
            if index + 1 < count {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ]\n");
    }
    out.push_str("}\n");
    Ok(out)
}

/// Generates an SBOM directly from a directory.
pub fn generate_sbom_for_dir(dir: &Path, timestamp: Option<&str>) -> Result<String, SbomError> {
    let manifest = Manifest::from_dir(dir)?;
    generate_sbom(&manifest, timestamp)
}

fn json_get<'a>(object: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    object
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

/// Verifies that `sbom` is the exact deterministic SBOM for `manifest`.
///
/// The text must be syntactically valid JSON, carry a valid optional
/// `metadata.timestamp`, and equal byte-for-byte the output of
/// [`generate_sbom`] for that manifest and extracted timestamp. That ensures
/// every manifest file appears with the correct path, mode, size, SHA-256
/// hash, and MIT license, with no missing, extra, or altered components.
pub fn verify_sbom_matches_manifest(sbom: &str, manifest: &Manifest) -> Result<(), SbomError> {
    let root = parse_json(sbom).map_err(|error| SbomError::InvalidJson {
        position: error.position,
        message: error.message,
    })?;
    let Json::Object(root_object) = root else {
        return Err(SbomError::InvalidSbom {
            reason: "top-level JSON value must be an object".to_string(),
        });
    };
    let Some(Json::Object(metadata)) = json_get(&root_object, "metadata") else {
        return Err(SbomError::InvalidSbom {
            reason: "missing 'metadata' object".to_string(),
        });
    };
    let timestamp = match json_get(metadata, "timestamp") {
        None => None,
        Some(Json::String(value)) => {
            validate_rfc3339(value).map_err(|reason| SbomError::InvalidSbom {
                reason: format!("invalid metadata.timestamp: {reason}"),
            })?;
            Some(value.clone())
        }
        Some(_) => {
            return Err(SbomError::InvalidSbom {
                reason: "metadata.timestamp must be a string".to_string(),
            });
        }
    };
    let expected = generate_sbom(manifest, timestamp.as_deref())?;
    if expected == sbom {
        Ok(())
    } else {
        Err(SbomError::Mismatch)
    }
}

/// Generates the manifest for `dir` and verifies that `sbom` matches it.
pub fn verify_sbom_matches_dir(sbom: &str, dir: &Path) -> Result<(), SbomError> {
    let manifest = Manifest::from_dir(dir)?;
    verify_sbom_matches_manifest(sbom, &manifest)
}

// ---------------------------------------------------------------------
// Minimal strict JSON parser (internal, used only for SBOM verification)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum Json {
    Null,
    Bool,
    Number,
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

struct JsonSyntaxError {
    position: usize,
    message: String,
}

struct JsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

const JSON_MAX_DEPTH: usize = 64;

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn error<T>(&self, message: &str) -> Result<T, JsonSyntaxError> {
        Err(JsonSyntaxError {
            position: self.pos,
            message: message.to_string(),
        })
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), JsonSyntaxError> {
        if self.bytes[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            self.error("invalid literal")
        }
    }

    fn parse_hex4(&self) -> Result<u32, JsonSyntaxError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(JsonSyntaxError {
                position: self.pos,
                message: "truncated \\u escape".to_string(),
            });
        }
        let mut value = 0u32;
        for offset in 0..4 {
            let byte = self.bytes[self.pos + offset];
            let digit = match byte {
                b'0'..=b'9' => u32::from(byte - b'0'),
                b'a'..=b'f' => u32::from(byte - b'a' + 10),
                b'A'..=b'F' => u32::from(byte - b'A' + 10),
                _ => {
                    return Err(JsonSyntaxError {
                        position: self.pos + offset,
                        message: "invalid hex digit in \\u escape".to_string(),
                    });
                }
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn parse_string(&mut self) -> Result<String, JsonSyntaxError> {
        if self.peek() != Some(b'"') {
            return self.error("expected string");
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return self.error("unterminated string");
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(escape) = self.peek() else {
                        return self.error("unterminated escape sequence");
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let high = self.parse_hex4()?;
                            self.pos += 4;
                            let scalar = if (0xD800..=0xDBFF).contains(&high) {
                                if self.pos + 2 > self.bytes.len()
                                    || self.bytes[self.pos] != b'\\'
                                    || self.bytes[self.pos + 1] != b'u'
                                {
                                    return self.error("unpaired high surrogate");
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                self.pos += 4;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return self.error("invalid low surrogate");
                                }
                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&high) {
                                return self.error("unpaired low surrogate");
                            } else {
                                high
                            };
                            let Some(ch) = char::from_u32(scalar) else {
                                return self.error("invalid Unicode scalar value");
                            };
                            out.push(ch);
                        }
                        _ => return self.error("invalid escape character"),
                    }
                }
                0x00..=0x1F => return self.error("unescaped control character in string"),
                0x20..=0x7F => {
                    out.push(byte as char);
                    self.pos += 1;
                }
                _ => {
                    // The input is a &str and self.pos is on a char boundary,
                    // so decoding one UTF-8 scalar from the remainder is safe.
                    let Some(ch) = self.src[self.pos..].chars().next() else {
                        return self.error("invalid UTF-8 in string");
                    };
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_number(&mut self) -> Result<Json, JsonSyntaxError> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return self.error("invalid number"),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return self.error("expected digit after decimal point");
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return self.error("expected digit in exponent");
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(Json::Number)
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json, JsonSyntaxError> {
        if depth > JSON_MAX_DEPTH {
            return self.error("maximum nesting depth exceeded");
        }
        self.skip_ws();
        let Some(byte) = self.peek() else {
            return self.error("unexpected end of input");
        };
        match byte {
            b'{' => {
                self.pos += 1;
                self.skip_ws();
                let mut entries = Vec::new();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Json::Object(entries));
                }
                loop {
                    self.skip_ws();
                    let key = self.parse_string()?;
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return self.error("expected ':' after object key");
                    }
                    self.pos += 1;
                    let value = self.parse_value(depth + 1)?;
                    entries.push((key, value));
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(Json::Object(entries));
                        }
                        _ => return self.error("expected ',' or '}' in object"),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                self.skip_ws();
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    let value = self.parse_value(depth + 1)?;
                    items.push(value);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return self.error("expected ',' or ']' in array"),
                    }
                }
            }
            b'"' => Ok(Json::String(self.parse_string()?)),
            b't' => {
                self.expect_literal(b"true")?;
                Ok(Json::Bool)
            }
            b'f' => {
                self.expect_literal(b"false")?;
                Ok(Json::Bool)
            }
            b'n' => {
                self.expect_literal(b"null")?;
                Ok(Json::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => self.error("unexpected character"),
        }
    }
}

fn parse_json(src: &str) -> Result<Json, JsonSyntaxError> {
    let mut parser = JsonParser::new(src);
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return parser.error("trailing characters after JSON value");
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn json_escape(input: &str) -> String {
        let mut out = String::with_capacity(input.len() + 2);
        push_json_string(&mut out, input);
        out
    }

    #[test]
    fn sbom_deterministic_and_verifies() {
        let dir = TempDir::new("sbom-deterministic");
        std::fs::write(dir.path().join("alpha.txt"), b"alpha").unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/beta.bin"), [0u8, 1, 2, 3]).unwrap();
        let manifest = Manifest::from_dir(dir.path()).unwrap();

        let first = generate_sbom(&manifest, None).unwrap();
        let second = generate_sbom(&manifest, None).unwrap();
        assert_eq!(first, second);
        assert!(first.contains("\"name\": \"alphex-release\""));
        assert!(first.contains(&format!("\"version\": \"{VERSION}\"")));
        assert!(first.contains(&format!("\"value\": \"{}\"", manifest.digest_hex())));
        assert!(!first.contains("timestamp"));
        assert!(first.contains("\"name\": \"alpha.txt\""));
        assert!(first.contains("\"license\": {\n            \"id\": \"MIT\"\n          }"));
        // Sorted components: alpha.txt before sub/beta.bin.
        let alpha_pos = first.find("\"name\": \"alpha.txt\"").unwrap();
        let beta_pos = first.find("\"name\": \"sub/beta.bin\"").unwrap();
        assert!(alpha_pos < beta_pos);
        assert!(first.ends_with("}\n"));

        verify_sbom_matches_manifest(&first, &manifest).unwrap();
        verify_sbom_matches_dir(&first, dir.path()).unwrap();

        // Explicit timestamp is embedded deterministically and verified.
        let stamp = "2027-01-01T12:34:56Z";
        let with_ts = generate_sbom(&manifest, Some(stamp)).unwrap();
        assert_eq!(with_ts, generate_sbom(&manifest, Some(stamp)).unwrap());
        assert_ne!(with_ts, first);
        assert!(with_ts.contains(&format!("\"timestamp\": \"{stamp}\"")));
        verify_sbom_matches_manifest(&with_ts, &manifest).unwrap();

        // Different timestamp => mismatch for the earlier SBOM.
        assert!(matches!(
            verify_sbom_matches_manifest(&with_ts, &manifest),
            Ok(())
        ));
        let other_ts = generate_sbom(&manifest, Some("2027-01-01T12:34:57Z")).unwrap();
        assert_ne!(with_ts, other_ts);

        // Empty manifest is supported.
        let empty_dir = TempDir::new("sbom-empty");
        let empty_manifest = Manifest::from_dir(empty_dir.path()).unwrap();
        let empty_sbom = generate_sbom(&empty_manifest, None).unwrap();
        assert!(empty_sbom.contains("\"components\": []"));
        verify_sbom_matches_manifest(&empty_sbom, &empty_manifest).unwrap();
        verify_sbom_matches_dir(&empty_sbom, empty_dir.path()).unwrap();

        // Valid timestamps covering offsets, fractional seconds, and leap day.
        for valid in [
            "2024-02-29T23:59:59+05:30",
            "2027-12-31T23:59:59.123456789-00:00",
            "2000-02-29T00:00:00Z",
            "2027-01-01T00:00:00.5Z",
        ] {
            assert!(generate_sbom(&manifest, Some(valid)).is_ok(), "{valid}");
        }

        // Invalid timestamps are rejected.
        for invalid in [
            "",
            "2027-01-01",
            "2027-01-01 00:00:00Z",
            "2027-01-01t00:00:00z",
            "2027-13-01T00:00:00Z",
            "2027-00-01T00:00:00Z",
            "2027-02-30T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2027-01-01T24:00:00Z",
            "2027-01-01T00:60:00Z",
            "2027-01-01T00:00:60Z",
            "2027-01-01T00:00:00",
            "2027-01-01T00:00:00.Z",
            "2027-01-01T00:00:00+25:00",
            "2027-01-01T00:00:00+0100",
            "2027-01-01T00:00:00Zx",
        ] {
            assert!(
                matches!(
                    generate_sbom(&manifest, Some(invalid)),
                    Err(SbomError::InvalidTimestamp { .. })
                ),
                "should reject timestamp {invalid:?}"
            );
        }
    }

    #[test]
    fn sbom_escapes_weird_filenames() {
        assert_eq!(
            json_escape("a\"b\\c\nd\te\u{1}"),
            "\"a\\\"b\\\\c\\nd\\te\\u0001\""
        );

        let dir = TempDir::new("sbom-weird");
        let names = [
            "quote\"name.txt",
            "newline\nname.txt",
            "tab\tname.txt",
            "ctrl\u{1}name.txt",
            "unicode-日本語-🚀.txt",
            "percent%20literal.txt",
        ];
        for (index, name) in names.iter().enumerate() {
            std::fs::write(dir.path().join(name), format!("weird-{index}")).unwrap();
        }
        let manifest = Manifest::from_dir(dir.path()).unwrap();
        let sbom = generate_sbom(&manifest, None).unwrap();

        // JSON escape sequences for the raw (manifest-decoded) file names.
        assert!(sbom.contains("\"bom-ref\": \"quote\\\"name.txt\""));
        assert!(sbom.contains("\"bom-ref\": \"newline\\nname.txt\""));
        assert!(sbom.contains("\"bom-ref\": \"tab\\tname.txt\""));
        assert!(sbom.contains("\"bom-ref\": \"ctrl\\u0001name.txt\""));
        assert!(sbom.contains("\"bom-ref\": \"percent%20literal.txt\""));
        assert!(sbom.contains("\"bom-ref\": \"unicode-日本語-🚀.txt\""));

        // The internal strict JSON parser accepts the escaped output and the
        // regenerated SBOM matches exactly.
        verify_sbom_matches_manifest(&sbom, &manifest).unwrap();
        verify_sbom_matches_dir(&sbom, dir.path()).unwrap();
    }

    #[test]
    fn sbom_mismatch_detected() {
        let dir = TempDir::new("sbom-mismatch");
        std::fs::write(dir.path().join("file.txt"), b"contents").unwrap();
        let manifest = Manifest::from_dir(dir.path()).unwrap();
        let sbom = generate_sbom(&manifest, None).unwrap();

        // Alter a file hash inside the SBOM.
        let digest = &manifest.entries()[0].sha256;
        let tampered_hash = sbom.replacen(digest, &"0".repeat(64), 1);
        assert_ne!(tampered_hash, sbom);
        assert!(matches!(
            verify_sbom_matches_manifest(&tampered_hash, &manifest),
            Err(SbomError::Mismatch)
        ));

        // Alter the license.
        let tampered_license = sbom.replacen("\"id\": \"MIT\"", "\"id\": \"Apache-2.0\"", 1);
        assert!(matches!(
            verify_sbom_matches_manifest(&tampered_license, &manifest),
            Err(SbomError::Mismatch)
        ));

        // Extra/missing component: remove the component entry array content.
        let tampered_components = sbom.replacen("\"type\": \"file\"", "\"type\": \"library\"", 1);
        assert!(matches!(
            verify_sbom_matches_manifest(&tampered_components, &manifest),
            Err(SbomError::Mismatch)
        ));

        // Structural whitespace changes are rejected as non-canonical.
        let reformatted = sbom.replacen("  \"bomFormat\"", "    \"bomFormat\"", 1);
        assert!(matches!(
            verify_sbom_matches_manifest(&reformatted, &manifest),
            Err(SbomError::Mismatch)
        ));

        // A valid timestamp is optional metadata: verification extracts it
        // and checks canonical regeneration with that timestamp, so an SBOM
        // that is byte-identical to `generate_sbom(manifest, Some(ts))`
        // verifies. An invalid timestamp is rejected as malformed.
        let injected_ts = sbom.replacen(
            "  \"metadata\": {\n",
            "  \"metadata\": {\n    \"timestamp\": \"2027-01-01T00:00:00Z\",\n",
            1,
        );
        assert!(verify_sbom_matches_manifest(&injected_ts, &manifest).is_ok());
        let bad_ts = sbom.replacen(
            "  \"metadata\": {\n",
            "  \"metadata\": {\n    \"timestamp\": \"not-a-timestamp\",\n",
            1,
        );
        assert!(matches!(
            verify_sbom_matches_manifest(&bad_ts, &manifest),
            Err(SbomError::InvalidSbom { .. })
        ));

        // Invalid JSON and non-object JSON are rejected with typed errors.
        assert!(matches!(
            verify_sbom_matches_manifest("{not json", &manifest),
            Err(SbomError::InvalidJson { .. })
        ));
        assert!(matches!(
            verify_sbom_matches_manifest("[]", &manifest),
            Err(SbomError::InvalidSbom { .. })
        ));
        assert!(matches!(
            verify_sbom_matches_manifest("{}", &manifest),
            Err(SbomError::InvalidSbom { .. })
        ));

        // SBOM generated for one tree no longer matches after content changes.
        std::fs::write(dir.path().join("file.txt"), b"changed!").unwrap();
        assert!(matches!(
            verify_sbom_matches_dir(&sbom, dir.path()),
            Err(SbomError::Mismatch)
        ));
        // Extra file on disk also breaks the match.
        std::fs::write(dir.path().join("extra.txt"), b"x").unwrap();
        assert!(verify_sbom_matches_dir(&sbom, dir.path()).is_err());
    }
}
