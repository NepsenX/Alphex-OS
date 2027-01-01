//! `alphex-release` — dependency-free release integrity tooling for file
//! trees: canonical manifests, deterministic file-level SBOMs, and detached
//! Ed25519 signatures.
//!
//! # What it does
//!
//! - [`manifest::Manifest`] recursively scans a directory into a sorted,
//!   canonical `ALPHEX-MANIFEST-V1` text manifest with SHA-256 per-file
//!   digests and an aggregate manifest digest, parses it back strictly, and
//!   verifies a directory against it with typed mismatch errors.
//! - [`sbom`] generates a deterministic CycloneDX-like JSON SBOM (file-level
//!   components with SHA-256 hashes and MIT licenses; no wall-clock time
//!   unless an explicit timestamp is supplied) and verifies it against a
//!   manifest or directory.
//! - [`signature`] signs the manifest digest with Ed25519 from
//!   `alphex-crypto` using a 32-byte seed and verifies detached
//!   `ALPHEX-SIG-V1` signature files fail-closed.
//! - [`cli`] implements the `alphex-release` command-line interface. Exit
//!   codes: `0` success, `1` verification/I/O/format error, `2` usage error.
//!
//! # Honest security and scope limits
//!
//! - **Not a formal audit.** `alphex-crypto` implements SHA-256 and Ed25519
//!   from public specifications in safe Rust, but it has not been formally
//!   or independently side-channel audited, and this crate adds no
//!   cryptographic review of its own. For high-assurance production use,
//!   prefer reviewed, audited cryptography libraries.
//! - **Integrity only after trust is established.** A manifest or SBOM
//!   without a verified signature only proves consistency with whatever
//!   source produced it. A signature proves integrity and origin only when
//!   the expected public key is trusted out of band. There is no PKI,
//!   transparency log, revocation, or key-management/HSM support here.
//! - **File-level SBOM.** The SBOM lists files in the scanned tree with
//!   hashes and the workspace license `MIT`. It does not resolve package
//!   dependencies or transitive libraries.
//! - **Filesystem bounds.** Scanning rejects symlinks, other non-regular
//!   files, non-UTF-8 names, and paths with backslashes; it applies no
//!   ignore rules (including `.git`); and it is not an atomic snapshot.
//! - **Signing key handling.** The CLI reads a raw 32-byte or 64-hex seed
//!   from a local file. Key generation, passphrase protection, permissions,
//!   and offline custody are the operator's responsibility. See the README.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod hex;

pub mod cli;
pub mod hash;
pub mod manifest;
pub mod sbom;
pub mod signature;

#[cfg(test)]
#[allow(dead_code)]
mod test_support;

/// Crate version reported by `--version` and embedded in SBOM tool metadata.
pub const VERSION: &str = match option_env!("CARGO_PKG_VERSION") {
    Some(version) => version,
    None => "1.2.0",
};

pub use hash::{FileHash, HashError, hash_file, sha256_bytes, sha256_hex};
pub use manifest::{
    ChangeReason, MANIFEST_HEADER, Manifest, ManifestEntry, ManifestError, Mismatch, VerifyError,
    scan_dir,
};
pub use sbom::{
    SbomError, generate_sbom, generate_sbom_for_dir, verify_sbom_matches_dir,
    verify_sbom_matches_manifest,
};
pub use signature::{
    KeyError, SIGNATURE_HEADER, SignatureError, SignatureFile, load_public_key_file,
    load_seed_file, parse_public_key_arg, parse_public_key_bytes, parse_seed_bytes, sign_manifest,
    verify_manifest_signature,
};
