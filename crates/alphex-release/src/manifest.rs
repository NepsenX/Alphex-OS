//! Deterministic release manifest model, canonical text format, and
//! directory verification.
//!
//! # Canonical format (`ALPHEX-MANIFEST-V1`)
//!
//! A manifest is a UTF-8 text file. Every line ends with `\n` (LF):
//!
//! ```text
//! ALPHEX-MANIFEST-V1
//! files <count>
//! bytes <total-size>
//! digest <aggregate-sha256>
//! <mode> <size> <sha256> <escaped-path>
//! ... (exactly <count> entry lines, strictly sorted by path)
//! ```
//!
//! - `<mode>` is exactly four octal digits recording `mode & 0o7777`
//!   (`0000` on non-Unix platforms).
//! - `<size>` and `<count>` are canonical decimal integers (no leading zeros).
//! - `<sha256>` is 64 lowercase hexadecimal characters of the file contents.
//! - `<aggregate-sha256>` is the lowercase hex SHA-256 of the entry lines
//!   (the bytes from the first entry line through the final `\n`), i.e. the
//!   manifest body after the header. For an empty manifest this is the
//!   SHA-256 of the empty byte string.
//! - `<escaped-path>` is the relative path with `/` separators. Bytes outside
//!   `A-Z a-z 0-9 - _ . / ~` are percent-encoded as `%XX` with uppercase hex.
//!   Non-UTF-8 paths, absolute paths, `.`/`..` components, empty components,
//!   backslashes, and NUL are rejected.
//!
//! The parser is strict: any deviation (wrong header, missing trailing
//! newline, count/total/digest mismatch, duplicate or unsorted paths,
//! non-canonical escapes, uppercase hex) is rejected with a typed error.
//!
//! # Directory scanning policy
//!
//! - No ignore rules are applied: hidden files, `.git`, build outputs, etc.
//!   are all included. Stage the tree you actually want to ship.
//! - Symbolic links are rejected, never followed. Other non-regular files
//!   (FIFOs, sockets, devices) are rejected. Non-UTF-8 file names are
//!   rejected.
//! - Scanning is not an atomic filesystem snapshot; a file changing while it
//!   is being scanned can produce a manifest that matches neither state.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use alphex_crypto::sha256::sha256;

use crate::hash::{HashError, hash_file_with_mode};
use crate::hex;

/// Header line of the canonical manifest format.
pub const MANIFEST_HEADER: &str = "ALPHEX-MANIFEST-V1";

const UPPER_HEX: &[u8; 16] = b"0123456789ABCDEF";

/// One file entry recorded in a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Relative path using `/` separators.
    pub path: String,
    /// File size in bytes.
    pub size: u64,
    /// Unix permission bits (`mode & 0o7777`), or `0` on non-Unix platforms.
    pub mode: u32,
    /// Lowercase hexadecimal SHA-256 digest of the file contents.
    pub sha256: String,
}

/// Errors produced while building, scanning, encoding, or parsing a manifest.
#[derive(Debug)]
pub enum ManifestError {
    /// An I/O error occurred while scanning the directory.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// A symbolic link was encountered during scanning; symlinks are rejected.
    Symlink {
        /// Path of the symlink.
        path: PathBuf,
    },
    /// A path with an unsupported file type was encountered (not a file or
    /// directory, or not a directory where one was expected).
    UnsupportedFileType {
        /// Path with the unsupported type.
        path: PathBuf,
    },
    /// A file name or path is not valid UTF-8.
    NonUtf8Path {
        /// Path containing the non-UTF-8 component.
        path: PathBuf,
    },
    /// The scan root exists but is not a directory.
    NotDirectory {
        /// Path that was expected to be a directory.
        path: PathBuf,
    },
    /// A manifest entry supplied to [`Manifest::from_entries`] is invalid.
    InvalidEntry {
        /// Human-readable description of the problem.
        reason: String,
    },
    /// A path failed validation (absolute, traversal, malformed escape, ...).
    InvalidPath {
        /// Offending path text.
        path: String,
        /// Why the path was rejected.
        reason: String,
    },
    /// A manifest contains the same path more than once.
    DuplicatePath {
        /// The duplicated path.
        path: String,
    },
    /// Manifest entry lines are not in strict ascending path order.
    Unsorted {
        /// Previous path in the input order.
        previous: String,
        /// Path that sorts before `previous`.
        next: String,
    },
    /// A manifest line is malformed.
    Malformed {
        /// One-based line number.
        line: usize,
        /// Description of the problem.
        message: String,
    },
    /// The manifest ended before the expected data was complete.
    Truncated {
        /// Description of what was missing.
        message: String,
    },
    /// The entry line count does not match the declared `files` header.
    CountMismatch {
        /// Count declared in the header.
        expected: usize,
        /// Count actually present.
        actual: usize,
    },
    /// The sum of entry sizes does not match the declared `bytes` header.
    TotalMismatch {
        /// Total declared in the header.
        expected: u64,
        /// Sum computed from the entries.
        actual: u64,
    },
    /// The aggregate digest does not match the declared `digest` header.
    DigestMismatch {
        /// Digest declared in the header (lowercase hex).
        expected: String,
        /// Digest computed from the entry lines (lowercase hex).
        actual: String,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "I/O error for '{}': {source}", path.display())
            }
            Self::Symlink { path } => {
                write!(f, "symlink rejected: '{}'", path.display())
            }
            Self::UnsupportedFileType { path } => {
                write!(f, "unsupported file type: '{}'", path.display())
            }
            Self::NonUtf8Path { path } => {
                write!(f, "non-UTF-8 path rejected: '{}'", path.display())
            }
            Self::NotDirectory { path } => {
                write!(f, "not a directory: '{}'", path.display())
            }
            Self::InvalidEntry { reason } => write!(f, "invalid manifest entry: {reason}"),
            Self::InvalidPath { path, reason } => {
                write!(f, "invalid path '{path}': {reason}")
            }
            Self::DuplicatePath { path } => write!(f, "duplicate manifest path: '{path}'"),
            Self::Unsorted { previous, next } => {
                write!(f, "manifest entries are not sorted: '{next}' after '{previous}'")
            }
            Self::Malformed { line, message } => {
                write!(f, "malformed manifest at line {line}: {message}")
            }
            Self::Truncated { message } => write!(f, "truncated manifest: {message}"),
            Self::CountMismatch { expected, actual } => {
                write!(f, "declared {expected} files but found {actual} entry lines")
            }
            Self::TotalMismatch { expected, actual } => {
                write!(f, "declared total size {expected} but entries sum to {actual}")
            }
            Self::DigestMismatch { expected, actual } => {
                write!(f, "declared digest {expected} but computed {actual}")
            }
        }
    }
}

impl std::error::Error for ManifestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<HashError> for ManifestError {
    fn from(error: HashError) -> Self {
        match error {
            HashError::Io { path, source } => Self::Io { path, source },
            HashError::Symlink { path } => Self::Symlink { path },
            HashError::NotRegularFile { path } => Self::UnsupportedFileType { path },
        }
    }
}

/// A parsed, validated manifest with its aggregate digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    entries: Vec<ManifestEntry>,
    total_bytes: u64,
    digest: [u8; 32],
}

impl Manifest {
    /// Scans `dir` recursively and builds a manifest.
    ///
    /// Entries are sorted deterministically by relative path. No ignore rules
    /// are applied; see the module documentation for the full policy.
    pub fn from_dir(dir: &Path) -> Result<Self, ManifestError> {
        let entries = scan_dir(dir)?;
        Self::from_entries(entries)
    }

    /// Builds a manifest from entries, validating and sorting them by path.
    ///
    /// Duplicate paths are rejected. Entries are sorted before the aggregate
    /// digest is computed, so the result is canonical regardless of input
    /// order. Every path must be a valid relative UTF-8 path using `/`
    /// separators, every mode must fit in `0o7777`, and every SHA-256 value
    /// must be 64 lowercase hex characters.
    pub fn from_entries(mut entries: Vec<ManifestEntry>) -> Result<Self, ManifestError> {
        for entry in &entries {
            validate_relative_path(&entry.path)?;
            if entry.mode > 0o7777 {
                return Err(ManifestError::InvalidEntry {
                    reason: format!(
                        "mode {:#o} for '{}' exceeds 0o7777",
                        entry.mode, entry.path
                    ),
                });
            }
            if hex::decode_lower_exact(&entry.sha256, 64).is_none() {
                return Err(ManifestError::InvalidEntry {
                    reason: format!(
                        "sha256 for '{}' must be 64 lowercase hex characters",
                        entry.path
                    ),
                });
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for entry in &entries {
            if !seen.insert(entry.path.as_str()) {
                return Err(ManifestError::DuplicatePath {
                    path: entry.path.clone(),
                });
            }
        }
        let total_bytes = entries.iter().try_fold(0u64, |acc, entry| {
            acc.checked_add(entry.size)
                .ok_or_else(|| ManifestError::InvalidEntry {
                    reason: "total size overflows u64".to_string(),
                })
        })?;
        let body = entry_lines(&entries);
        let digest = sha256(body.as_bytes());
        Ok(Self {
            entries,
            total_bytes,
            digest,
        })
    }

    /// Parses a canonical manifest, validating every field and the aggregate
    /// digest strictly.
    pub fn parse(input: &str) -> Result<Self, ManifestError> {
        let Some(body_without_final_newline) = input.strip_suffix('\n') else {
            return Err(ManifestError::Truncated {
                message: "manifest must end with a newline".to_string(),
            });
        };
        if body_without_final_newline.is_empty() {
            return Err(ManifestError::Truncated {
                message: "manifest is empty".to_string(),
            });
        }
        let lines: Vec<&str> = body_without_final_newline.split('\n').collect();
        if lines.len() < 4 {
            return Err(ManifestError::Truncated {
                message: format!("expected 4 header lines, found {}", lines.len()),
            });
        }
        if lines[0] != MANIFEST_HEADER {
            return Err(ManifestError::Malformed {
                line: 1,
                message: format!("expected '{MANIFEST_HEADER}'"),
            });
        }

        let files_text =
            lines[1]
                .strip_prefix("files ")
                .ok_or_else(|| ManifestError::Malformed {
                    line: 2,
                    message: "expected 'files <count>'".to_string(),
                })?;
        let count_u64 =
            parse_canonical_u64(files_text).ok_or_else(|| ManifestError::Malformed {
                line: 2,
                message: "file count must be a canonical decimal integer".to_string(),
            })?;
        let expected_count =
            usize::try_from(count_u64).map_err(|_| ManifestError::Malformed {
                line: 2,
                message: "file count does not fit in usize".to_string(),
            })?;

        let bytes_text =
            lines[2]
                .strip_prefix("bytes ")
                .ok_or_else(|| ManifestError::Malformed {
                    line: 3,
                    message: "expected 'bytes <total-size>'".to_string(),
                })?;
        let expected_total =
            parse_canonical_u64(bytes_text).ok_or_else(|| ManifestError::Malformed {
                line: 3,
                message: "total size must be a canonical decimal integer".to_string(),
            })?;

        let digest_text =
            lines[3]
                .strip_prefix("digest ")
                .ok_or_else(|| ManifestError::Malformed {
                    line: 4,
                    message: "expected 'digest <sha256>'".to_string(),
                })?;
        let expected_digest = parse_lower_hex_32(digest_text).ok_or_else(|| {
            ManifestError::Malformed {
                line: 4,
                message: "digest must be 64 lowercase hex characters".to_string(),
            }
        })?;

        let actual_count = lines.len() - 4;
        if actual_count < expected_count {
            return Err(ManifestError::Truncated {
                message: format!(
                    "declared {expected_count} entries but only {actual_count} line(s) present"
                ),
            });
        }
        if actual_count > expected_count {
            return Err(ManifestError::CountMismatch {
                expected: expected_count,
                actual: actual_count,
            });
        }

        let mut entries = Vec::with_capacity(expected_count);
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut previous: Option<String> = None;
        let mut total: u64 = 0;

        for (index, line) in lines[4..].iter().enumerate() {
            let line_number = index + 5;
            let mut fields = line.split(' ');
            let mode_text = fields.next();
            let size_text = fields.next();
            let digest_part = fields.next();
            let path_token = fields.next();
            let extra = fields.next();
            let (Some(mode_text), Some(size_text), Some(digest_part), Some(path_token), None) =
                (mode_text, size_text, digest_part, path_token, extra)
            else {
                return Err(ManifestError::Malformed {
                    line: line_number,
                    message: "expected exactly 4 space-separated fields".to_string(),
                });
            };

            let mode = parse_mode(mode_text).ok_or_else(|| ManifestError::Malformed {
                line: line_number,
                message: "mode must be exactly 4 octal digits".to_string(),
            })?;
            let size = parse_canonical_u64(size_text).ok_or_else(|| ManifestError::Malformed {
                line: line_number,
                message: "size must be a canonical decimal integer".to_string(),
            })?;
            parse_lower_hex_32(digest_part).ok_or_else(|| ManifestError::Malformed {
                line: line_number,
                message: "file digest must be 64 lowercase hex characters".to_string(),
            })?;
            let path = unescape_path(path_token)?;
            validate_relative_path(&path)?;

            if !seen.insert(path.clone()) {
                return Err(ManifestError::DuplicatePath { path });
            }
            if let Some(prev) = &previous
                && path.as_str() < prev.as_str()
            {
                return Err(ManifestError::Unsorted {
                    previous: prev.clone(),
                    next: path,
                });
            }
            previous = Some(path.clone());
            total = total
                .checked_add(size)
                .ok_or_else(|| ManifestError::InvalidEntry {
                    reason: "total size overflows u64".to_string(),
                })?;
            entries.push(ManifestEntry {
                path,
                size,
                mode,
                sha256: digest_part.to_string(),
            });
        }

        let mut body = String::new();
        for line in &lines[4..] {
            body.push_str(line);
            body.push('\n');
        }
        let actual_digest = sha256(body.as_bytes());
        if actual_digest != expected_digest {
            return Err(ManifestError::DigestMismatch {
                expected: digest_text.to_string(),
                actual: hex::encode(&actual_digest),
            });
        }
        if total != expected_total {
            return Err(ManifestError::TotalMismatch {
                expected: expected_total,
                actual: total,
            });
        }

        Ok(Self {
            entries,
            total_bytes: total,
            digest: actual_digest,
        })
    }

    /// Returns the sorted file entries.
    pub fn entries(&self) -> &[ManifestEntry] {
        &self.entries
    }

    /// Returns the number of files in the manifest.
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Returns the sum of all file sizes in bytes.
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// Returns the raw 32-byte aggregate manifest digest.
    pub fn digest_bytes(&self) -> &[u8; 32] {
        &self.digest
    }

    /// Returns the aggregate manifest digest as lowercase hexadecimal.
    pub fn digest_hex(&self) -> String {
        hex::encode(&self.digest)
    }

    /// Encodes the manifest in the canonical `ALPHEX-MANIFEST-V1` format.
    pub fn encode(&self) -> String {
        let mut out = String::new();
        out.push_str(MANIFEST_HEADER);
        out.push('\n');
        out.push_str(&format!("files {}\n", self.entries.len()));
        out.push_str(&format!("bytes {}\n", self.total_bytes));
        out.push_str(&format!("digest {}\n", self.digest_hex()));
        out.push_str(&entry_lines(&self.entries));
        out
    }

    /// Verifies that `dir` matches this manifest exactly.
    ///
    /// Scans `dir` (applying the same policy as [`Manifest::from_dir`]) and
    /// then compares entries via [`Manifest::verify_files`]. Any missing,
    /// extra, or changed file is reported as a typed mismatch.
    pub fn verify_dir(&self, dir: &Path) -> Result<(), VerifyError> {
        let entries = scan_dir(dir).map_err(VerifyError::Walk)?;
        self.verify_files(&entries)
    }

    /// Verifies already-scanned entries against this manifest.
    ///
    /// Detects missing files, extra files, duplicate actual entries, and
    /// files whose size, SHA-256 digest, or permission bits differ.
    pub fn verify_files(&self, actual_entries: &[ManifestEntry]) -> Result<(), VerifyError> {
        let expected: BTreeMap<&str, &ManifestEntry> = self
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry))
            .collect();
        let mut actual: BTreeMap<&str, &ManifestEntry> = BTreeMap::new();
        let mut diffs: Vec<Mismatch> = Vec::new();
        for entry in actual_entries {
            if actual.insert(entry.path.as_str(), entry).is_some() {
                diffs.push(Mismatch::Duplicate {
                    path: entry.path.clone(),
                });
            }
        }
        for (path, want) in &expected {
            match actual.get(*path) {
                None => diffs.push(Mismatch::Missing {
                    path: (*path).to_string(),
                }),
                Some(have) => {
                    let mut reasons = Vec::new();
                    if want.size != have.size {
                        reasons.push(ChangeReason::Size {
                            expected: want.size,
                            actual: have.size,
                        });
                    }
                    if want.sha256 != have.sha256 {
                        reasons.push(ChangeReason::Sha256 {
                            expected: want.sha256.clone(),
                            actual: have.sha256.clone(),
                        });
                    }
                    if want.mode != have.mode {
                        reasons.push(ChangeReason::Mode {
                            expected: want.mode,
                            actual: have.mode,
                        });
                    }
                    if !reasons.is_empty() {
                        diffs.push(Mismatch::Changed {
                            path: (*path).to_string(),
                            reasons,
                        });
                    }
                }
            }
        }
        for path in actual.keys() {
            if !expected.contains_key(*path) {
                diffs.push(Mismatch::Extra {
                    path: (*path).to_string(),
                });
            }
        }
        if diffs.is_empty() {
            Ok(())
        } else {
            Err(VerifyError::Mismatch(diffs))
        }
    }
}

/// Scans a directory tree into sorted manifest entries without building the
/// aggregate manifest.
///
/// Symbolic links, non-regular files, non-UTF-8 names, and unsafe paths
/// (absolute paths, `..`, backslashes) are rejected.
pub fn scan_dir(dir: &Path) -> Result<Vec<ManifestEntry>, ManifestError> {
    let metadata = fs::symlink_metadata(dir).map_err(|source| ManifestError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        return Err(ManifestError::Symlink {
            path: dir.to_path_buf(),
        });
    }
    if !file_type.is_dir() {
        return Err(ManifestError::NotDirectory {
            path: dir.to_path_buf(),
        });
    }
    let mut entries = Vec::new();
    walk_dir(dir, "", &mut entries)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

fn walk_dir(
    root: &Path,
    prefix: &str,
    entries: &mut Vec<ManifestEntry>,
) -> Result<(), ManifestError> {
    let dir_path = if prefix.is_empty() {
        root.to_path_buf()
    } else {
        root.join(prefix)
    };
    // Re-validate the directory immediately before reading it so a raced
    // replacement with a symlink or non-directory is rejected rather than
    // followed. (This narrows, but cannot fully close, a path-based TOCTOU
    // window without descriptor-relative traversal.)
    let dir_metadata = fs::symlink_metadata(&dir_path).map_err(|source| ManifestError::Io {
        path: dir_path.clone(),
        source,
    })?;
    let dir_type = dir_metadata.file_type();
    if dir_type.is_symlink() {
        return Err(ManifestError::Symlink { path: dir_path });
    }
    if !dir_type.is_dir() {
        return Err(ManifestError::UnsupportedFileType { path: dir_path });
    }
    let read_dir = fs::read_dir(&dir_path).map_err(|source| ManifestError::Io {
        path: dir_path.clone(),
        source,
    })?;
    for item in read_dir {
        let item = item.map_err(|source| ManifestError::Io {
            path: dir_path.clone(),
            source,
        })?;
        let file_name = item.file_name();
        let name = file_name
            .to_str()
            .ok_or_else(|| ManifestError::NonUtf8Path {
                path: item.path(),
            })?;
        let relative = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}/{name}")
        };
        validate_relative_path(&relative)?;
        let path = item.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| ManifestError::Io {
            path: path.clone(),
            source,
        })?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(ManifestError::Symlink { path });
        }
        if file_type.is_dir() {
            walk_dir(root, &relative, entries)?;
        } else if file_type.is_file() {
            let (hash, mode) = hash_file_with_mode(&path)?;
            entries.push(ManifestEntry {
                path: relative,
                size: hash.size,
                mode,
                sha256: hash.sha256,
            });
        } else {
            return Err(ManifestError::UnsupportedFileType { path });
        }
    }
    Ok(())
}

/// A single difference found while verifying a directory or entry list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// A file recorded in the manifest is absent from the directory.
    Missing {
        /// Relative path from the manifest.
        path: String,
    },
    /// A file exists in the directory but is not recorded in the manifest.
    Extra {
        /// Relative path found on disk.
        path: String,
    },
    /// A file exists in both but differs in one or more attributes.
    Changed {
        /// Relative path of the changed file.
        path: String,
        /// All detected differences for this file.
        reasons: Vec<ChangeReason>,
    },
    /// The supplied actual entry list contains the same path twice.
    Duplicate {
        /// Duplicated path.
        path: String,
    },
}

/// A specific attribute difference for a [`Mismatch::Changed`] file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeReason {
    /// File size differs.
    Size {
        /// Size recorded in the manifest.
        expected: u64,
        /// Size observed on disk.
        actual: u64,
    },
    /// File SHA-256 digest differs.
    Sha256 {
        /// Digest recorded in the manifest.
        expected: String,
        /// Digest observed on disk.
        actual: String,
    },
    /// File permission bits differ.
    Mode {
        /// Mode recorded in the manifest.
        expected: u32,
        /// Mode observed on disk.
        actual: u32,
    },
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { path } => write!(f, "missing: {path}"),
            Self::Extra { path } => write!(f, "extra: {path}"),
            Self::Duplicate { path } => write!(f, "duplicate actual entry: {path}"),
            Self::Changed { path, reasons } => {
                write!(f, "changed: {path} (")?;
                for (index, reason) in reasons.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    match reason {
                        ChangeReason::Size { expected, actual } => {
                            write!(f, "size {expected} -> {actual}")?;
                        }
                        ChangeReason::Sha256 { expected, actual } => {
                            write!(f, "sha256 {expected} -> {actual}")?;
                        }
                        ChangeReason::Mode { expected, actual } => {
                            write!(f, "mode {expected:04o} -> {actual:04o}")?;
                        }
                    }
                }
                write!(f, ")")
            }
        }
    }
}

/// Errors returned by [`Manifest::verify_dir`] and [`Manifest::verify_files`].
#[derive(Debug)]
pub enum VerifyError {
    /// Scanning the directory failed before comparison could complete.
    Walk(ManifestError),
    /// The tree does not match the manifest.
    Mismatch(Vec<Mismatch>),
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Walk(error) => write!(f, "failed to scan directory: {error}"),
            Self::Mismatch(diffs) => {
                write!(f, "verification failed with {} difference(s):", diffs.len())?;
                for diff in diffs {
                    write!(f, "\n  - {diff}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for VerifyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Walk(error) => Some(error),
            Self::Mismatch(_) => None,
        }
    }
}

impl From<ManifestError> for VerifyError {
    fn from(error: ManifestError) -> Self {
        Self::Walk(error)
    }
}

fn entry_lines(entries: &[ManifestEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        out.push_str(&format!(
            "{:04o} {} {} {}\n",
            entry.mode,
            entry.size,
            entry.sha256,
            escape_path(&entry.path)
        ));
    }
    out
}

fn is_plain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/' | b'~')
}

/// Escapes a relative path into the canonical manifest path token.
fn escape_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for &byte in path.as_bytes() {
        if is_plain_byte(byte) {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(UPPER_HEX[(byte >> 4) as usize] as char);
            out.push(UPPER_HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

fn upper_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decodes a path token and enforces canonical uppercase percent escapes.
fn unescape_path(token: &str) -> Result<String, ManifestError> {
    let bytes = token.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(ManifestError::InvalidPath {
                    path: token.to_string(),
                    reason: "truncated percent escape".to_string(),
                });
            }
            let hi = upper_nibble(bytes[index + 1]);
            let lo = upper_nibble(bytes[index + 2]);
            match (hi, lo) {
                (Some(hi), Some(lo)) => decoded.push((hi << 4) | lo),
                _ => {
                    return Err(ManifestError::InvalidPath {
                        path: token.to_string(),
                        reason: "percent escapes must use uppercase hex digits".to_string(),
                    });
                }
            }
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    let path = String::from_utf8(decoded).map_err(|_| ManifestError::InvalidPath {
        path: token.to_string(),
        reason: "decoded path is not valid UTF-8".to_string(),
    })?;
    if escape_path(&path) != token {
        return Err(ManifestError::InvalidPath {
            path: token.to_string(),
            reason: "path encoding is not canonical".to_string(),
        });
    }
    validate_relative_path(&path)?;
    Ok(path)
}

fn validate_relative_path(path: &str) -> Result<(), ManifestError> {
    let reject = |reason: &str| ManifestError::InvalidPath {
        path: path.to_string(),
        reason: reason.to_string(),
    };
    if path.is_empty() {
        return Err(reject("path is empty"));
    }
    if path.starts_with('/') {
        return Err(reject("absolute paths are not allowed"));
    }
    if path.ends_with('/') {
        return Err(reject("path must not end with '/'"));
    }
    if path.contains('\0') {
        return Err(reject("NUL bytes are not allowed"));
    }
    if path.contains('\\') {
        return Err(reject("backslashes are not allowed in portable paths"));
    }
    for component in path.split('/') {
        if component.is_empty() {
            return Err(reject("empty path components are not allowed"));
        }
        if component == "." || component == ".." {
            return Err(reject("'.' and '..' path components are not allowed"));
        }
    }
    Ok(())
}

fn parse_canonical_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if text.len() > 1 && text.starts_with('0') {
        return None;
    }
    text.parse::<u64>().ok()
}

fn parse_mode(text: &str) -> Option<u32> {
    if text.len() != 4 || !text.bytes().all(|byte| matches!(byte, b'0'..=b'7')) {
        return None;
    }
    u32::from_str_radix(text, 8).ok().filter(|mode| *mode <= 0o7777)
}

fn parse_lower_hex_32(text: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode_lower_exact(text, 64)?;
    hex::to_array::<32>(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn entry(path: &str, size: u64, mode: u32, sha256: &str) -> ManifestEntry {
        ManifestEntry {
            path: path.to_string(),
            size,
            mode,
            sha256: sha256.to_string(),
        }
    }

    fn sample_manifest() -> Manifest {
        let abc = crate::hash::sha256_hex(b"abc");
        let hello = crate::hash::sha256_hex(b"hello\n");
        Manifest::from_entries(vec![
            entry("src/main.rs", 4, 0o644, &abc),
            entry("README.md", 3, 0o644, &hello),
        ])
        .expect("sample manifest")
    }

    #[test]
    fn manifest_sorted_deterministic_roundtrip_and_empty_dir() {
        let dir = TempDir::new("manifest-sorted");
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("zeta.txt"), b"zeta").unwrap();
        std::fs::write(dir.path().join("alpha.txt"), b"alpha").unwrap();
        std::fs::write(dir.path().join("sub/beta.txt"), b"beta").unwrap();

        let first = Manifest::from_dir(dir.path()).unwrap();
        let second = Manifest::from_dir(dir.path()).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.encode(), second.encode());
        let paths: Vec<&str> = first.entries().iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["alpha.txt", "sub/beta.txt", "zeta.txt"]);
        assert_eq!(first.entry_count(), 3);
        // "zeta" (4) + "alpha" (5) + "beta" (4)
        assert_eq!(first.total_bytes(), 13);

        let encoded = first.encode();
        let parsed = Manifest::parse(&encoded).unwrap();
        assert_eq!(parsed, first);
        assert_eq!(parsed.encode(), encoded);
        first.verify_dir(dir.path()).unwrap();
        parsed.verify_files(&scan_dir(dir.path()).unwrap()).unwrap();

        // The aggregate digest is the SHA-256 of the canonical entry body.
        let body: String = encoded.lines().skip(4).map(|l| format!("{l}\n")).collect();
        assert_eq!(first.digest_hex(), crate::hash::sha256_hex(body.as_bytes()));

        // An empty directory is representable and roundtrips.
        let empty_dir = TempDir::new("manifest-empty");
        let empty = Manifest::from_dir(empty_dir.path()).unwrap();
        assert_eq!(empty.entry_count(), 0);
        assert_eq!(empty.total_bytes(), 0);
        assert_eq!(
            empty.digest_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let parsed_empty = Manifest::parse(&empty.encode()).unwrap();
        assert_eq!(parsed_empty, empty);
        parsed_empty.verify_dir(empty_dir.path()).unwrap();
    }

    #[test]
    fn manifest_detects_changed_content() {
        let dir = TempDir::new("manifest-changed");
        std::fs::write(dir.path().join("file.txt"), b"original").unwrap();
        let manifest = Manifest::from_dir(dir.path()).unwrap();
        std::fs::write(dir.path().join("file.txt"), b"tampered!").unwrap();
        let error = manifest.verify_dir(dir.path()).unwrap_err();
        match error {
            VerifyError::Mismatch(diffs) => {
                assert_eq!(diffs.len(), 1);
                match &diffs[0] {
                    Mismatch::Changed { path, reasons } => {
                        assert_eq!(path, "file.txt");
                        assert!(reasons.iter().any(|r| matches!(r, ChangeReason::Sha256 { .. })));
                    }
                    other => panic!("unexpected diff: {other:?}"),
                }
            }
            other => panic!("unexpected error: {other:?}"),
        }

        // Same-size change is still caught by digest comparison.
        std::fs::write(dir.path().join("file.txt"), b"original").unwrap();
        manifest.verify_dir(dir.path()).unwrap();
        std::fs::write(dir.path().join("file.txt"), b"originaX").unwrap();
        match manifest.verify_dir(dir.path()).unwrap_err() {
            VerifyError::Mismatch(diffs) => {
                assert!(matches!(&diffs[0], Mismatch::Changed { reasons, .. }
                    if reasons.iter().all(|r| matches!(r, ChangeReason::Sha256 { .. }))));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn manifest_detects_missing_and_extra_files() {
        let dir = TempDir::new("manifest-missing-extra");
        std::fs::write(dir.path().join("keep.txt"), b"keep").unwrap();
        std::fs::write(dir.path().join("gone.txt"), b"gone").unwrap();
        let manifest = Manifest::from_dir(dir.path()).unwrap();

        std::fs::remove_file(dir.path().join("gone.txt")).unwrap();
        std::fs::write(dir.path().join("extra.txt"), b"extra").unwrap();
        let error = manifest.verify_dir(dir.path()).unwrap_err();
        let VerifyError::Mismatch(diffs) = error else {
            panic!("expected mismatch");
        };
        assert_eq!(diffs.len(), 2);
        assert!(diffs.iter().any(|d| matches!(d, Mismatch::Missing { path } if path == "gone.txt")));
        assert!(diffs.iter().any(|d| matches!(d, Mismatch::Extra { path } if path == "extra.txt")));
        let text = manifest.verify_dir(dir.path()).unwrap_err().to_string();
        assert!(text.contains("missing: gone.txt"));
        assert!(text.contains("extra: extra.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn manifest_detects_mode_change() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("manifest-mode");
        let file = dir.path().join("script.sh");
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let manifest = Manifest::from_dir(dir.path()).unwrap();
        assert_eq!(manifest.entries()[0].mode, 0o644);
        manifest.verify_dir(dir.path()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        match manifest.verify_dir(dir.path()).unwrap_err() {
            VerifyError::Mismatch(diffs) => {
                assert!(matches!(&diffs[0], Mismatch::Changed { reasons, .. }
                    if reasons == &vec![ChangeReason::Mode { expected: 0o644, actual: 0o755 }]));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn manifest_parse_rejects_duplicate_paths() {
        let abc = crate::hash::sha256_hex(b"abc");
        let body = format!(
            "0644 3 {abc} dup.txt\n0644 3 {abc} dup.txt\n"
        );
        let digest = crate::hash::sha256_hex(body.as_bytes());
        let text = format!("ALPHEX-MANIFEST-V1\nfiles 2\nbytes 6\ndigest {digest}\n{body}");
        let error = Manifest::parse(&text).unwrap_err();
        assert!(matches!(error, ManifestError::DuplicatePath { ref path } if path == "dup.txt"), "{error}");

        // from_entries also rejects duplicates even when unsorted.
        let duplicated = vec![
            entry("a.txt", 1, 0o644, &crate::hash::sha256_hex(b"a")),
            entry("b.txt", 1, 0o644, &crate::hash::sha256_hex(b"b")),
            entry("a.txt", 1, 0o644, &crate::hash::sha256_hex(b"a")),
        ];
        assert!(matches!(
            Manifest::from_entries(duplicated).unwrap_err(),
            ManifestError::DuplicatePath { .. }
        ));
    }

    #[test]
    fn manifest_parse_rejects_traversal_and_absolute_paths() {
        let abc = crate::hash::sha256_hex(b"abc");
        for bad_path in [
            "../escape.txt",
            "a/../../b.txt",
            "/etc/passwd",
            "./a.txt",
            "a/./b.txt",
            "a//b.txt",
            "a/",
            "C:\\windows\\x",
            "a\\b",
            "../a%2Fb",
            "bad%00name",
        ] {
            // For percent-bearing cases the header digest must match the body
            // so that the path validator (not the digest check) rejects it.
            let body = format!("0644 3 {abc} {bad_path}\n");
            let digest = crate::hash::sha256_hex(body.as_bytes());
            let text = format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n{body}");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(
                matches!(error, ManifestError::InvalidPath { .. }),
                "path {bad_path:?} produced {error:?}"
            );
        }
        // Valid nested relative path is accepted.
        let body = format!("0644 3 {abc} a/b/c.txt\n");
        let digest = crate::hash::sha256_hex(body.as_bytes());
        let text = format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n{body}");
        assert!(Manifest::parse(&text).is_ok());
    }

    #[test]
    fn manifest_parse_rejects_bad_hex_and_fields() {
        let abc = crate::hash::sha256_hex(b"abc");
        let uppercase = abc.to_uppercase();
        let bad_digests = [
            "abc",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            uppercase.as_str(),
            "000000000000000000000000000000000000000000000000000000000000000",
        ];
        for bad in bad_digests {
            let body = format!("0644 3 {bad} file.txt\n");
            let digest = crate::hash::sha256_hex(body.as_bytes());
            let text = format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n{body}");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(matches!(error, ManifestError::Malformed { .. }), "{bad:?} -> {error:?}");
        }

        // Undeclared header digest fails after entry lines parse.
        let body = format!("0644 3 {abc} file.txt\n");
        let text = format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {}\n{body}", "0".repeat(64));
        assert!(matches!(Manifest::parse(&text).unwrap_err(), ManifestError::DigestMismatch { .. }));

        let body = format!("0644 3 {abc} file.txt\n");
        let digest = crate::hash::sha256_hex(body.as_bytes());
        let cases = [
            format!("ALPHEX-MANIFEST-V2\nfiles 1\nbytes 3\ndigest {digest}\n{body}"),
            format!("ALPHEX-MANIFEST-V1\nfiles 01\nbytes 3\ndigest {digest}\n{body}"),
            format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 03\ndigest {digest}\n{body}"),
            format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {}\n{body}", digest.to_uppercase()),
            format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n0644 3 {abc} file.txt\n\n"),
            format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n0644 3 {abc}\n"),
            format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n644 3 {abc} file.txt\n"),
            format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n0644 3 {abc} file.txt extra\n"),
        ];
        for text in cases {
            assert!(Manifest::parse(&text).is_err(), "should reject: {text:?}");
        }
    }

    #[test]
    fn manifest_parse_rejects_truncated_and_extra_lines() {
        let manifest = sample_manifest();
        let encoded = manifest.encode();
        assert!(matches!(
            Manifest::parse(&encoded[..encoded.len() - 1]).unwrap_err(),
            ManifestError::Truncated { .. }
        ));
        assert!(matches!(Manifest::parse("").unwrap_err(), ManifestError::Truncated { .. }));
        let lines: Vec<&str> = encoded.lines().collect();
        let missing_last = format!("{}\n", lines[..lines.len() - 1].join("\n"));
        assert!(matches!(
            Manifest::parse(&missing_last).unwrap_err(),
            ManifestError::Truncated { .. }
        ));
        let extra = format!("{encoded}0000 0 {} ghost.txt\n", crate::hash::sha256_hex(b""));
        assert!(matches!(
            Manifest::parse(&extra).unwrap_err(),
            ManifestError::CountMismatch { expected: 2, actual: 3 }
        ));
        // Truncated header.
        assert!(matches!(
            Manifest::parse("ALPHEX-MANIFEST-V1\nfiles 0\n").unwrap_err(),
            ManifestError::Truncated { .. }
        ));
    }

    #[test]
    fn manifest_parse_rejects_digest_and_total_tamper() {
        let manifest = sample_manifest();
        let encoded = manifest.encode();

        // Tamper with a file digest but fix the aggregate digest and size
        // fields: aggregate digest mismatch is still detected.
        let fake = crate::hash::sha256_hex(b"not the file");
        let tampered_entry = encoded.replacen(
            &manifest.entries()[0].sha256,
            &fake,
            1,
        );
        let error = Manifest::parse(&tampered_entry).unwrap_err();
        assert!(matches!(error, ManifestError::DigestMismatch { .. }), "{error}");

        // Entry size changed without updating the declared total: with the
        // aggregate digest recomputed over the tampered body, the total size
        // mismatch is caught.
        let lines: Vec<&str> = encoded.lines().collect();
        let tampered_body: String = lines[4..]
            .iter()
            .map(|line| {
                if let Some(rest) = line.strip_prefix("0644 3 ") {
                    format!("0644 4 {rest}\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        let new_digest = crate::hash::sha256_hex(tampered_body.as_bytes());
        let fixed_header = format!(
            "ALPHEX-MANIFEST-V1\n{}\n{}\ndigest {new_digest}\n{tampered_body}",
            lines[1], lines[2]
        );
        let error = Manifest::parse(&fixed_header).unwrap_err();
        assert!(matches!(error, ManifestError::TotalMismatch { .. }), "{error}");

        // Totals consistent but wrong declared bytes value.
        let body = format!("0644 3 {} a.txt\n", crate::hash::sha256_hex(b"abc"));
        let digest = crate::hash::sha256_hex(body.as_bytes());
        let wrong_total = format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 4\ndigest {digest}\n{body}");
        assert!(matches!(
            Manifest::parse(&wrong_total).unwrap_err(),
            ManifestError::TotalMismatch { expected: 4, actual: 3 }
        ));
    }

    #[test]
    fn manifest_weird_filenames_roundtrip() {
        let dir = TempDir::new("manifest-weird");
        let names = [
            "space name.txt",
            "newline\nname.txt",
            "percent%20literal.txt",
            "quote\"and'apostrophe.txt",
            "semi;colon&amp.txt",
            "unicode-日本語-🚀.txt",
            "tab\tname.txt",
            "hash#question?.txt",
        ];
        for (index, name) in names.iter().enumerate() {
            std::fs::write(dir.path().join(name), format!("content-{index}")).unwrap();
        }
        let manifest = Manifest::from_dir(dir.path()).unwrap();
        assert_eq!(manifest.entry_count(), names.len());
        let encoded = manifest.encode();
        // Escaped tokens never contain raw whitespace or percent ambiguities.
        let body: Vec<&str> = encoded.lines().skip(4).collect();
        assert!(body.iter().any(|l| l.ends_with("space%20name.txt")));
        assert!(body.iter().any(|l| l.ends_with("newline%0Aname.txt")));
        assert!(body.iter().any(|l| l.ends_with("percent%2520literal.txt")));
        assert!(body.iter().any(|l| l.ends_with("quote%22and%27apostrophe.txt")));
        assert!(body.iter().any(|l| l.ends_with("unicode-%E6%97%A5%E6%9C%AC%E8%AA%9E-%F0%9F%9A%80.txt")));
        let parsed = Manifest::parse(&encoded).unwrap();
        assert_eq!(parsed, manifest);
        parsed.verify_dir(dir.path()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn manifest_rejects_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = TempDir::new("manifest-symlink");
        std::fs::write(dir.path().join("real.txt"), b"real").unwrap();
        let outside = TempDir::new("manifest-symlink-outside");
        std::fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
        symlink(outside.path().join("secret.txt"), dir.path().join("link.txt")).unwrap();
        let error = Manifest::from_dir(dir.path()).unwrap_err();
        assert!(matches!(error, ManifestError::Symlink { .. }), "{error}");
        assert!(matches!(scan_dir(dir.path()).unwrap_err(), ManifestError::Symlink { .. }));

        // A symlink as the scan root itself is rejected too.
        let root_link = TempDir::new("manifest-symlink-root");
        let root_path = root_link.path().join("root-link");
        symlink(dir.path(), &root_path).unwrap();
        assert!(matches!(Manifest::from_dir(&root_path).unwrap_err(), ManifestError::Symlink { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn manifest_rejects_nested_symlink_directory_and_verify_walk() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new("manifest-nested-symlink");
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("keep.txt"), b"keep").unwrap();
        let outside = TempDir::new("manifest-nested-symlink-outside");
        std::fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
        symlink(outside.path(), dir.path().join("sub/escape")).unwrap();

        assert!(matches!(
            Manifest::from_dir(dir.path()).unwrap_err(),
            ManifestError::Symlink { .. }
        ));
        // scan_dir must not silently include files reached through the link.
        assert!(matches!(
            scan_dir(dir.path()).unwrap_err(),
            ManifestError::Symlink { .. }
        ));

        // Verification also fails closed when a symlink is injected after a
        // clean manifest was produced.
        let clean = TempDir::new("manifest-verify-symlink");
        std::fs::write(clean.path().join("real.txt"), b"real").unwrap();
        let manifest = Manifest::from_dir(clean.path()).unwrap();
        symlink(outside.path(), clean.path().join("injected")).unwrap();
        let error = manifest.verify_dir(clean.path()).unwrap_err();
        assert!(matches!(
            error,
            VerifyError::Walk(ManifestError::Symlink { .. })
        ));
    }

    #[test]
    fn manifest_parse_rejects_noncanonical_and_unsorted() {
        let abc = crate::hash::sha256_hex(b"abc");
        let make = |body: &str, files: usize, bytes: u64| {
            let digest = crate::hash::sha256_hex(body.as_bytes());
            format!("ALPHEX-MANIFEST-V1\nfiles {files}\nbytes {bytes}\ndigest {digest}\n{body}")
        };

        // Unsorted: b before a, with a consistent digest over the given body.
        let unsorted = make(&format!("0644 3 {abc} b.txt\n0644 3 {abc} a.txt\n"), 2, 6);
        assert!(matches!(
            Manifest::parse(&unsorted).unwrap_err(),
            ManifestError::Unsorted { .. }
        ));

        // Non-canonical escapes: lowercase percent, over-escaped plain char,
        // escaped slash, raw UTF-8 instead of percent-encoding.
        for token in ["bad%2ename.txt", "file%2Etxt", "a%2Fb.txt", "unicode-日本語.txt", "%41.txt"] {
            let body = format!("0644 3 {abc} {token}\n");
            let digest = crate::hash::sha256_hex(body.as_bytes());
            let text = format!("ALPHEX-MANIFEST-V1\nfiles 1\nbytes 3\ndigest {digest}\n{body}");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(
                matches!(error, ManifestError::InvalidPath { .. }),
                "token {token:?} -> {error:?}"
            );
        }
    }
}
