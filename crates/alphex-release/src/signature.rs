//! Detached Ed25519 signatures over canonical release manifests and key
//! parsing helpers.
//!
//! # Detached signature format (`ALPHEX-SIG-V1`)
//!
//! ```text
//! ALPHEX-SIG-V1
//! alg ed25519
//! public-key <64 lowercase hex characters>
//! manifest-digest <64 lowercase hex characters>
//! signature <128 lowercase hex characters>
//! ```
//!
//! Every line ends with `\n`. The signed message is the domain separator
//! `ALPHEX-RELEASE-MANIFEST-V1\0` followed by the raw 32-byte aggregate
//! manifest digest from the manifest header. Signing the digest (not the
//! full text) still binds every file entry because the manifest parser
//! rejects any manifest whose header digest does not match its entry lines.
//!
//! # Security notes
//!
//! - Signing and verification use the safe-Rust Ed25519 implementation in
//!   `alphex-crypto`, which has **not** been formally or independently
//!   side-channel audited.
//! - A private seed is a 32-byte raw value. Key files are read as-is; this
//!   crate does not provide key custody, passphrase protection, HSM support,
//!   or key rotation. Keep seed files offline with mode `0600`.
//! - Verification fails closed: the expected public key must match the
//!   embedded key, the signature file's digest must match the manifest, and
//!   the Ed25519 signature must verify before any success is reported.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use alphex_crypto::ed25519::{public_key, sign, verify};

use crate::hex;
use crate::manifest::Manifest;

/// Header line of the detached signature format.
pub const SIGNATURE_HEADER: &str = "ALPHEX-SIG-V1";

const SIGNATURE_ALG_LINE: &str = "alg ed25519";
const SIG_DOMAIN: &[u8] = b"ALPHEX-RELEASE-MANIFEST-V1\0";

/// A parsed or generated detached signature for a manifest digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureFile {
    /// Ed25519 public key that produced the signature (32 raw bytes).
    pub public_key: [u8; 32],
    /// Aggregate manifest digest that was signed (32 raw bytes).
    pub manifest_digest: [u8; 32],
    /// Ed25519 signature over the domain-separated manifest digest.
    pub signature: [u8; 64],
}

impl SignatureFile {
    /// Encodes the signature in the canonical `ALPHEX-SIG-V1` text format.
    pub fn encode(&self) -> String {
        format!(
            "{SIGNATURE_HEADER}\n{SIGNATURE_ALG_LINE}\npublic-key {}\nmanifest-digest {}\nsignature {}\n",
            hex::encode(&self.public_key),
            hex::encode(&self.manifest_digest),
            hex::encode(&self.signature)
        )
    }

    /// Parses a detached signature file strictly.
    ///
    /// Requires the exact header, algorithm line, field order, lowercase hex,
    /// exact field lengths, and a trailing newline.
    pub fn parse(input: &str) -> Result<Self, SignatureError> {
        let malformed = |message: &str| SignatureError::Malformed {
            message: message.to_string(),
        };
        let Some(without_final_newline) = input.strip_suffix('\n') else {
            return Err(malformed(
                "signature file must end with a newline (truncated input)",
            ));
        };
        let lines: Vec<&str> = without_final_newline.split('\n').collect();
        if lines.len() != 5 {
            return Err(malformed(&format!(
                "expected exactly 5 lines, found {}",
                lines.len()
            )));
        }
        if lines[0] != SIGNATURE_HEADER {
            return Err(malformed("unexpected header (expected 'ALPHEX-SIG-V1')"));
        }
        if lines[1] != SIGNATURE_ALG_LINE {
            return Err(malformed("unexpected algorithm line (expected 'alg ed25519')"));
        }
        let public_hex = lines[2]
            .strip_prefix("public-key ")
            .ok_or_else(|| malformed("line 3 must start with 'public-key '"))?;
        let digest_hex = lines[3]
            .strip_prefix("manifest-digest ")
            .ok_or_else(|| malformed("line 4 must start with 'manifest-digest '"))?;
        let signature_hex = lines[4]
            .strip_prefix("signature ")
            .ok_or_else(|| malformed("line 5 must start with 'signature '"))?;

        let public_key = hex::decode_lower_exact(public_hex, 64)
            .and_then(|bytes| hex::to_array::<32>(&bytes))
            .ok_or_else(|| malformed("public-key must be 64 lowercase hex characters"))?;
        let manifest_digest = hex::decode_lower_exact(digest_hex, 64)
            .and_then(|bytes| hex::to_array::<32>(&bytes))
            .ok_or_else(|| malformed("manifest-digest must be 64 lowercase hex characters"))?;
        let signature = hex::decode_lower_exact(signature_hex, 128)
            .and_then(|bytes| hex::to_array::<64>(&bytes))
            .ok_or_else(|| malformed("signature must be 128 lowercase hex characters"))?;

        Ok(Self {
            public_key,
            manifest_digest,
            signature,
        })
    }

    /// Verifies this detached signature against `manifest` using
    /// `expected_public_key`.
    ///
    /// Verification is strict and fail-closed: the signed manifest digest
    /// must match, the embedded public key must equal the expected key, and
    /// the Ed25519 signature must verify. No fallback or partial success is
    /// attempted.
    pub fn verify_manifest(
        &self,
        manifest: &Manifest,
        expected_public_key: &[u8; 32],
    ) -> Result<(), SignatureError> {
        if &self.manifest_digest != manifest.digest_bytes() {
            return Err(SignatureError::DigestMismatch {
                expected: manifest.digest_hex(),
                actual: hex::encode(&self.manifest_digest),
            });
        }
        if &self.public_key != expected_public_key {
            return Err(SignatureError::PublicKeyMismatch {
                expected: hex::encode(expected_public_key),
                actual: hex::encode(&self.public_key),
            });
        }
        let payload = signing_payload(&self.manifest_digest);
        if verify(expected_public_key, &payload, &self.signature) {
            Ok(())
        } else {
            Err(SignatureError::InvalidSignature)
        }
    }
}

/// Errors produced while parsing or verifying a detached signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureError {
    /// The signature file is structurally invalid.
    Malformed {
        /// Description of the format violation.
        message: String,
    },
    /// The signature was made for a different manifest digest.
    DigestMismatch {
        /// Digest of the manifest being verified (lowercase hex).
        expected: String,
        /// Digest recorded inside the signature file (lowercase hex).
        actual: String,
    },
    /// The signature file names a different public key than the expected one.
    PublicKeyMismatch {
        /// Expected public key (lowercase hex).
        expected: String,
        /// Public key embedded in the signature file (lowercase hex).
        actual: String,
    },
    /// The Ed25519 signature did not verify for the expected key.
    InvalidSignature,
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed { message } => write!(f, "malformed signature file: {message}"),
            Self::DigestMismatch { expected, actual } => write!(
                f,
                "signature manifest digest mismatch: manifest is {expected}, signature is {actual}"
            ),
            Self::PublicKeyMismatch { expected, actual } => write!(
                f,
                "signature public key mismatch: expected {expected}, signature file contains {actual}"
            ),
            Self::InvalidSignature => write!(f, "Ed25519 signature verification failed"),
        }
    }
}

impl std::error::Error for SignatureError {}

/// Errors produced while parsing key material.
#[derive(Debug)]
pub enum KeyError {
    /// The key input was empty.
    Empty {
        /// Human-readable key kind (for example `"seed key"`).
        kind: &'static str,
    },
    /// The key input was neither 32 raw bytes nor 64 hexadecimal characters.
    InvalidFormat {
        /// Human-readable key kind.
        kind: &'static str,
        /// Description of the format problem.
        reason: String,
    },
    /// A key file could not be read.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { kind } => write!(f, "{kind} is empty"),
            Self::InvalidFormat { kind, reason } => write!(f, "invalid {kind}: {reason}"),
            Self::Io { path, source } => {
                write!(f, "cannot read key file '{}': {source}", path.display())
            }
        }
    }
}

impl std::error::Error for KeyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

fn signing_payload(manifest_digest: &[u8; 32]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(SIG_DOMAIN.len() + manifest_digest.len());
    payload.extend_from_slice(SIG_DOMAIN);
    payload.extend_from_slice(manifest_digest);
    payload
}

/// Signs `manifest` with a 32-byte Ed25519 seed and returns the detached
/// signature.
///
/// Signing is deterministic for a given seed and manifest (RFC 8032).
pub fn sign_manifest(manifest: &Manifest, seed: &[u8; 32]) -> SignatureFile {
    let public_key = public_key(seed);
    let manifest_digest = *manifest.digest_bytes();
    let payload = signing_payload(&manifest_digest);
    let signature = sign(seed, &payload);
    SignatureFile {
        public_key,
        manifest_digest,
        signature,
    }
}

/// Convenience wrapper equivalent to
/// [`SignatureFile::verify_manifest`].
pub fn verify_manifest_signature(
    manifest: &Manifest,
    expected_public_key: &[u8; 32],
    signature: &SignatureFile,
) -> Result<(), SignatureError> {
    signature.verify_manifest(manifest, expected_public_key)
}

fn parse_32_or_hex(raw: &[u8], kind: &'static str) -> Result<[u8; 32], KeyError> {
    // Exact 32 raw bytes always win so that a raw seed containing whitespace
    // bytes is never altered by trimming.
    if raw.len() == 32 {
        return hex::to_array::<32>(raw).ok_or_else(|| KeyError::InvalidFormat {
            kind,
            reason: "32 raw bytes could not be converted".to_string(),
        });
    }
    let trimmed = raw.trim_ascii();
    if trimmed.is_empty() {
        return Err(KeyError::Empty { kind });
    }
    if trimmed.len() == 32 {
        return hex::to_array::<32>(trimmed).ok_or_else(|| KeyError::InvalidFormat {
            kind,
            reason: "32 raw bytes could not be converted".to_string(),
        });
    }
    if trimmed.len() == 64 {
        let text = std::str::from_utf8(trimmed).map_err(|_| KeyError::InvalidFormat {
            kind,
            reason: "64-byte key input is not valid UTF-8 hex".to_string(),
        })?;
        let decoded = hex::decode_ci_exact(text, 64).ok_or_else(|| KeyError::InvalidFormat {
            kind,
            reason: "64-character key input is not hexadecimal".to_string(),
        })?;
        return hex::to_array::<32>(&decoded).ok_or_else(|| KeyError::InvalidFormat {
            kind,
            reason: "hex key did not decode to 32 bytes".to_string(),
        });
    }
    Err(KeyError::InvalidFormat {
        kind,
        reason: format!(
            "expected 32 raw bytes or 64 hex characters, found {} bytes after trimming whitespace",
            trimmed.len()
        ),
    })
}

/// Parses a 32-byte Ed25519 signing seed from raw key-file bytes.
///
/// Accepted forms:
/// - exactly 32 bytes (used verbatim, never trimmed);
/// - 32 bytes after trimming ASCII whitespace;
/// - 64 hexadecimal characters (case-insensitive) after trimming ASCII
///   whitespace.
///
/// Anything else is rejected.
pub fn parse_seed_bytes(raw: &[u8]) -> Result<[u8; 32], KeyError> {
    parse_32_or_hex(raw, "seed key")
}

/// Parses a 32-byte Ed25519 public key from raw file bytes.
///
/// Accepts the same encodings as [`parse_seed_bytes`]: 32 raw bytes or 64
/// hexadecimal characters, with surrounding ASCII whitespace trimmed for
/// text input.
pub fn parse_public_key_bytes(raw: &[u8]) -> Result<[u8; 32], KeyError> {
    parse_32_or_hex(raw, "public key")
}

/// Reads and parses a signing seed from `path`.
///
/// See [`parse_seed_bytes`] for accepted encodings. Missing or unreadable
/// files are reported as [`KeyError::Io`].
pub fn load_seed_file(path: &Path) -> Result<[u8; 32], KeyError> {
    let bytes = fs::read(path).map_err(|source| KeyError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_seed_bytes(&bytes)
}

/// Reads and parses a public key from `path`.
pub fn load_public_key_file(path: &Path) -> Result<[u8; 32], KeyError> {
    let bytes = fs::read(path).map_err(|source| KeyError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_public_key_bytes(&bytes)
}

/// Parses a public key given either directly as 64 hexadecimal characters or
/// as a path to a key file.
///
/// A 64-character hexadecimal argument is always interpreted as key material;
/// any other argument is treated as a file path. This avoids ambiguity and is
/// documented in the README.
pub fn parse_public_key_arg(arg: &str) -> Result<[u8; 32], KeyError> {
    let trimmed = arg.trim();
    if trimmed.len() == 64 && hex::decode_ci_exact(trimmed, 64).is_some() {
        return parse_public_key_bytes(trimmed.as_bytes());
    }
    load_public_key_file(Path::new(arg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::sha256_hex;
    use crate::manifest::ManifestEntry;
    use crate::test_support::TempDir;

    fn manifest_with(content: &[u8], seed_byte: u8) -> Manifest {
        let sha256 = sha256_hex(content);
        Manifest::from_entries(vec![
            ManifestEntry {
                path: "a.txt".to_string(),
                size: content.len() as u64,
                mode: 0o644,
                sha256,
            },
            ManifestEntry {
                path: "b.txt".to_string(),
                size: 1,
                mode: 0o600,
                sha256: sha256_hex(&[seed_byte]),
            },
        ])
        .unwrap()
    }

    #[test]
    fn sign_verify_roundtrip_and_deterministic() {
        let manifest = manifest_with(b"release payload", 1);
        let seed = [7u8; 32];
        let expected_public = public_key(&seed);

        let first = sign_manifest(&manifest, &seed);
        let second = sign_manifest(&manifest, &seed);
        assert_eq!(first, second, "Ed25519 signing must be deterministic");
        assert_eq!(first.public_key, expected_public);
        assert_eq!(&first.manifest_digest, manifest.digest_bytes());
        first.verify_manifest(&manifest, &expected_public).unwrap();
        verify_manifest_signature(&manifest, &expected_public, &first).unwrap();

        let encoded = first.encode();
        let parsed = SignatureFile::parse(&encoded).unwrap();
        assert_eq!(parsed, first);
        assert_eq!(parsed.encode(), encoded);
        parsed.verify_manifest(&manifest, &expected_public).unwrap();

        // Different manifests and different message content produce different
        // signatures/digests.
        let other = manifest_with(b"other payload", 1);
        let other_sig = sign_manifest(&other, &seed);
        assert_ne!(other_sig.manifest_digest, first.manifest_digest);
        assert_ne!(other_sig.signature, first.signature);
    }

    #[test]
    fn signature_rejects_tampered_manifest() {
        let manifest = manifest_with(b"release payload", 1);
        let seed = [9u8; 32];
        let public = public_key(&seed);
        let sig = sign_manifest(&manifest, &seed);

        // A manifest with different file contents has a different digest.
        let tampered = manifest_with(b"tampered payload", 1);
        let error = sig.verify_manifest(&tampered, &public).unwrap_err();
        assert!(matches!(error, SignatureError::DigestMismatch { .. }), "{error}");

        // Tampering with the stored digest inside the signature file is also
        // rejected before the cryptographic check.
        let mut forged = sig.clone();
        forged.manifest_digest[0] ^= 0x01;
        assert!(matches!(
            forged.verify_manifest(&manifest, &public).unwrap_err(),
            SignatureError::DigestMismatch { .. }
        ));

        // Tampering with a signature byte while keeping digest and key fields
        // intact fails the Ed25519 verification.
        let mut bad_sig = sig.clone();
        bad_sig.signature[10] ^= 0x80;
        assert_eq!(
            bad_sig.verify_manifest(&manifest, &public).unwrap_err(),
            SignatureError::InvalidSignature
        );

        // Tampering with the manifest after parsing is caught by the parser's
        // own aggregate digest check.
        let encoded = manifest.encode().replace("a.txt", "c.txt");
        assert!(Manifest::parse(&encoded).is_err());
    }

    #[test]
    fn signature_rejects_wrong_key() {
        let manifest = manifest_with(b"release payload", 1);
        let seed_a = [1u8; 32];
        let seed_b = [2u8; 32];
        let public_a = public_key(&seed_a);
        let public_b = public_key(&seed_b);
        assert_ne!(public_a, public_b);

        let sig = sign_manifest(&manifest, &seed_a);
        // Verifying against a different expected key is rejected.
        let error = sig.verify_manifest(&manifest, &public_b).unwrap_err();
        assert!(matches!(error, SignatureError::PublicKeyMismatch { .. }), "{error}");

        // Even if the embedded public key is rewritten to the expected key,
        // the signature (made by seed_a) fails Ed25519 verification under
        // public_b.
        let mut forged = sig.clone();
        forged.public_key = public_b;
        assert_eq!(
            forged.verify_manifest(&manifest, &public_b).unwrap_err(),
            SignatureError::InvalidSignature
        );

        // Signature made with seed_b verifies only with public_b.
        let sig_b = sign_manifest(&manifest, &seed_b);
        sig_b.verify_manifest(&manifest, &public_b).unwrap();
        assert!(sig_b.verify_manifest(&manifest, &public_a).is_err());
    }

    #[test]
    fn signature_rejects_malformed() {
        let manifest = manifest_with(b"release payload", 1);
        let sig = sign_manifest(&manifest, &[3u8; 32]);
        let encoded = sig.encode();
        assert!(SignatureFile::parse(&encoded).is_ok());

        let sig_hex = hex::encode(&sig.signature);
        let pub_hex = hex::encode(&sig.public_key);
        let digest_hex = hex::encode(&sig.manifest_digest);

        let cases: Vec<String> = vec![
            encoded.trim_end().to_string(), // missing trailing newline
            encoded.replace("ALPHEX-SIG-V1", "ALPHEX-SIG-V2"),
            encoded.replace("alg ed25519", "alg ed448"),
            encoded.replace("public-key ", "public_key "),
            encoded.replace(&pub_hex, &pub_hex.to_uppercase()),
            encoded.replace(&digest_hex, &digest_hex.to_uppercase()),
            encoded.replace("signature ", "signature"),
            encoded.replace(&pub_hex, &pub_hex[..62]),
            encoded.replace(&digest_hex, &digest_hex[..62]),
            encoded.replace(&sig_hex, &sig_hex[..126]),
            encoded.replace(&sig_hex, &"zz".repeat(64)),
            format!("{encoded}extra line\n"),
            format!("{encoded}\n"),
            encoded.replace("manifest-digest ", "manifest_digest "),
        ];
        for (index, text) in cases.iter().enumerate() {
            let error = SignatureFile::parse(text).unwrap_err();
            assert!(
                matches!(error, SignatureError::Malformed { .. }),
                "case {index} produced {error:?}"
            );
        }
        // Truncated input and empty input.
        assert!(SignatureFile::parse("").is_err());
        assert!(SignatureFile::parse("ALPHEX-SIG-V1\n").is_err());
    }

    #[test]
    fn key_parsing_valid_and_invalid() {
        let seed = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
            0x0d, 0x0e, 0x0f, 0x10,
        ];
        assert_eq!(parse_seed_bytes(&seed).unwrap(), seed);

        let hex_lower = hex::encode(&seed);
        assert_eq!(parse_seed_bytes(hex_lower.as_bytes()).unwrap(), seed);
        assert_eq!(
            parse_seed_bytes(format!("  {}\n", hex_lower.to_uppercase()).as_bytes()).unwrap(),
            seed
        );
        // 32 raw bytes followed by a newline (33 bytes) are trimmed to 32.
        let mut with_newline = seed.to_vec();
        with_newline.push(b'\n');
        assert_eq!(parse_seed_bytes(&with_newline).unwrap(), seed);
        // Raw 32-byte keys are taken verbatim even if they contain whitespace.
        let mut spaced = [0u8; 32];
        spaced[0] = b' ';
        spaced[31] = b'\n';
        assert_eq!(parse_seed_bytes(&spaced).unwrap(), spaced);
        // Hex decoding accepts uppercase; mixed case too.
        let upper = hex_lower.to_uppercase();
        assert_eq!(parse_seed_bytes(upper.as_bytes()).unwrap(), seed);

        // Invalid key inputs.
        let invalid: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"   \n\t".to_vec(),
            vec![0u8; 31],
            vec![0u8; 33],
            vec![b'g'; 64],
            vec![b'0'; 62],
            vec![b'0'; 66],
            "00".repeat(31).into_bytes(),
            "00".repeat(33).into_bytes(),
            vec![0xff; 64],
        ];
        for (index, raw) in invalid.iter().enumerate() {
            let error = parse_seed_bytes(raw).unwrap_err();
            assert!(
                matches!(error, KeyError::Empty { .. } | KeyError::InvalidFormat { .. }),
                "case {index} produced {error:?}"
            );
            assert!(parse_public_key_bytes(raw).is_err());
        }

        // Public key text and file parsing through the CLI helper.
        let public = public_key(&seed);
        let public_hex = hex::encode(&public);
        assert_eq!(parse_public_key_arg(&public_hex).unwrap(), public);
        assert_eq!(
            parse_public_key_arg(&public_hex.to_uppercase()).unwrap(),
            public
        );
        let temp = TempDir::new("key-files");
        let seed_path = temp.path().join("seed.hex");
        fs::write(&seed_path, format!("{hex_lower}\n")).unwrap();
        assert_eq!(load_seed_file(&seed_path).unwrap(), seed);

        let raw_pub_path = temp.path().join("pub.raw");
        fs::write(&raw_pub_path, public).unwrap();
        assert_eq!(
            parse_public_key_arg(raw_pub_path.to_str().unwrap()).unwrap(),
            public
        );
        let missing_arg = temp.path().join("does-not-exist.hex");
        let error = parse_public_key_arg(missing_arg.to_str().unwrap()).unwrap_err();
        assert!(matches!(error, KeyError::Io { .. }), "{error}");
    }
}
