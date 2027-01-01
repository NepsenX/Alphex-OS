//! Blood crypto suite status table.
//!
//! The policy layer must be able to tell which primitives are actually
//! implemented so it never silently assumes an unimplemented suite is
//! available. All six listed suites are currently implemented; the status
//! table exists so policy can still check availability explicitly and so
//! future additions start out as `NotImplemented`.

/// Implementation status of a cipher/hash suite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuiteStatus {
    /// Implemented and currently covered by known-answer tests.
    Implemented,
    /// Not implemented in this crate; callers must not assume availability.
    NotImplemented,
}

impl SuiteStatus {
    /// Returns `true` for [`SuiteStatus::Implemented`].
    pub fn is_implemented(self) -> bool {
        matches!(self, SuiteStatus::Implemented)
    }

    /// Returns a stable lowercase label for reporting.
    pub fn as_str(self) -> &'static str {
        match self {
            SuiteStatus::Implemented => "implemented",
            SuiteStatus::NotImplemented => "not_implemented",
        }
    }
}

/// One row of the Blood crypto suite status table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptoSuiteStatus {
    /// Stable suite identifier used in policy/config.
    pub suite: &'static str,
    /// Whether the suite is implemented in this crate.
    pub status: SuiteStatus,
    /// Short human-readable note.
    pub note: &'static str,
}

/// Returns the complete status table for Blood domain crypto suites.
pub const fn blood_crypto_suites() -> &'static [CryptoSuiteStatus] {
    &[
        CryptoSuiteStatus {
            suite: "sha256",
            status: SuiteStatus::Implemented,
            note: "FIPS 180-4 streaming and one-shot SHA-256",
        },
        CryptoSuiteStatus {
            suite: "ed25519",
            status: SuiteStatus::Implemented,
            note: "RFC 8032 Ed25519 sign/verify, verified against section 7.1 vectors (scaffold, not side-channel audited)",
        },
        CryptoSuiteStatus {
            suite: "x25519",
            status: SuiteStatus::Implemented,
            note: "RFC 7748 X25519 key agreement, verified against sections 5.2/6.1 vectors (scaffold, not side-channel audited)",
        },
        CryptoSuiteStatus {
            suite: "chacha20poly1305",
            status: SuiteStatus::Implemented,
            note: "RFC 8439 one-shot ChaCha20-Poly1305 AEAD (scaffold, not side-channel audited)",
        },
        CryptoSuiteStatus {
            suite: "xchacha20poly1305",
            status: SuiteStatus::Implemented,
            note: "XChaCha20-Poly1305 AEAD with 24-byte nonce per draft-irtf-cfrg-xchacha (scaffold, not side-channel audited)",
        },
        CryptoSuiteStatus {
            suite: "blake3",
            status: SuiteStatus::Implemented,
            note: "BLAKE3 plain, keyed, derive-key and XOF modes, verified against reference vectors (scaffold, not side-channel audited)",
        },
    ]
}

/// Looks up the status of a suite by identifier.
pub fn suite_status(suite: &str) -> Option<SuiteStatus> {
    blood_crypto_suites()
        .iter()
        .find(|entry| entry.suite == suite)
        .map(|entry| entry.status)
}

/// Returns the identifiers of all suites that are not implemented.
pub fn unimplemented_suites() -> Vec<&'static str> {
    blood_crypto_suites()
        .iter()
        .filter(|entry| !entry.status.is_implemented())
        .map(|entry| entry.suite)
        .collect()
}

/// Returns `true` only if every listed suite is implemented.
pub fn all_suites_implemented() -> bool {
    blood_crypto_suites()
        .iter()
        .all(|entry| entry.status.is_implemented())
}
