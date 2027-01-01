//! Public node identity encoding and explicit trust store for Alphex.
//!
//! Cryptographic key generation and signature operations live in `alphex-crypto`;
//! this crate only models public node IDs and allow/deny trust decisions.

use std::fmt;

pub const NODE_ID_PREFIX: &str = "alphex1";
pub const NODE_ID_BYTES: usize = 32;
pub const NODE_ID_LEN: usize = NODE_ID_PREFIX.len() + NODE_ID_BYTES * 2;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IdentityError {
    InvalidLength,
    InvalidPrefix,
    InvalidHex,
    InvalidNodeId,
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidLength => "node id must contain 32 bytes",
            Self::InvalidPrefix => "node id must start with alphex1",
            Self::InvalidHex => "node id contains invalid hexadecimal characters",
            Self::InvalidNodeId => "node id is not valid",
        };
        f.write_str(message)
    }
}
impl std::error::Error for IdentityError {}

/// Public node identity derived from a 32-byte Ed25519 public key.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NodeId([u8; NODE_ID_BYTES]);

impl NodeId {
    pub const fn from_bytes(bytes: [u8; NODE_ID_BYTES]) -> Self {
        Self(bytes)
    }

    /// Creates a node id from a 32-byte Ed25519 static public key.
    ///
    /// A [`NodeId`] is exactly the peer's static Ed25519 public key bytes:
    /// [`NodeId::as_bytes`] returns the same key, so the mapping in both
    /// directions is the identity mapping. This constructor exists to
    /// make that secure-channel integration explicit at call sites.
    pub const fn from_public_key(key: [u8; NODE_ID_BYTES]) -> Self {
        Self(key)
    }

    pub const fn as_bytes(&self) -> &[u8; NODE_ID_BYTES] {
        &self.0
    }

    pub fn encode(&self) -> String {
        let mut encoded = String::with_capacity(NODE_ID_LEN);
        encoded.push_str(NODE_ID_PREFIX);
        for byte in self.0 {
            use std::fmt::Write;
            let _ = write!(&mut encoded, "{byte:02x}");
        }
        encoded
    }

    pub fn parse(value: &str) -> Result<Self, IdentityError> {
        let Some(hex_part) = value.strip_prefix(NODE_ID_PREFIX) else {
            return Err(IdentityError::InvalidPrefix);
        };
        if hex_part.len() != NODE_ID_BYTES * 2 {
            return Err(IdentityError::InvalidLength);
        }
        let bytes = hex_part.as_bytes();
        let mut out = [0_u8; NODE_ID_BYTES];
        for (index, chunk) in bytes.chunks_exact(2).enumerate() {
            let high = hex_digit(chunk[0]).ok_or(IdentityError::InvalidHex)?;
            let low = hex_digit(chunk[1]).ok_or(IdentityError::InvalidHex)?;
            out[index] = (high << 4) | low;
        }
        Ok(Self(out))
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode())
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Explicit trust store. Unknown peers are denied by default.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TrustStore {
    trusted: Vec<NodeId>,
    revoked: Vec<NodeId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrustDecision {
    Trusted,
    Revoked,
    Unknown,
}

impl TrustDecision {
    pub const fn is_trusted(self) -> bool {
        matches!(self, Self::Trusted)
    }
}

/// Error returned when a peer identity is not trusted.
///
/// The trust store is fail-closed: only peers whose [`TrustDecision`] is
/// [`TrustDecision::Trusted`] are accepted. Revoked and unknown peers are
/// both rejected, with distinct variants so callers can tell "explicitly
/// banned" apart from "not known".
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerTrustError {
    /// The peer is explicitly revoked; revocation always wins over trust.
    Revoked,
    /// The peer is not in the trust store; unknown peers are denied by
    /// default.
    Unknown,
}

impl fmt::Display for PeerTrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Revoked => "peer identity has been revoked",
            Self::Unknown => "peer identity is not in the trust store",
        };
        f.write_str(message)
    }
}
impl std::error::Error for PeerTrustError {}

impl TrustStore {
    pub const fn new() -> Self {
        Self {
            trusted: Vec::new(),
            revoked: Vec::new(),
        }
    }

    pub fn trust(&mut self, node: NodeId) {
        self.revoked.retain(|entry| *entry != node);
        if !self.trusted.contains(&node) {
            self.trusted.push(node);
        }
    }

    pub fn revoke(&mut self, node: NodeId) {
        self.trusted.retain(|entry| *entry != node);
        if !self.revoked.contains(&node) {
            self.revoked.push(node);
        }
    }

    pub fn decide(&self, node: NodeId) -> TrustDecision {
        if self.revoked.contains(&node) {
            TrustDecision::Revoked
        } else if self.trusted.contains(&node) {
            TrustDecision::Trusted
        } else {
            TrustDecision::Unknown
        }
    }

    pub fn trusted_count(&self) -> usize {
        self.trusted.len()
    }

    /// Marks the peer owning this Ed25519 static public key as trusted.
    ///
    /// Equivalent to [`TrustStore::trust`] on the matching [`NodeId`].
    pub fn trust_public_key(&mut self, public_key: [u8; NODE_ID_BYTES]) {
        self.trust(NodeId::from_public_key(public_key));
    }

    /// Revokes the peer owning this Ed25519 static public key.
    ///
    /// Equivalent to [`TrustStore::revoke`] on the matching [`NodeId`].
    pub fn revoke_public_key(&mut self, public_key: [u8; NODE_ID_BYTES]) {
        self.revoke(NodeId::from_public_key(public_key));
    }

    /// Resolves a trusted peer node id to its Ed25519 static public key.
    ///
    /// Semantics (fail-closed): exactly the `decide` outcome decides.
    /// - [`Revoked`](TrustDecision::Revoked) returns
    ///   [`Err(PeerTrustError::Revoked)`](PeerTrustError::Revoked).
    /// - [`Unknown`](TrustDecision::Unknown) returns
    ///   [`Err(PeerTrustError::Unknown)`](PeerTrustError::Unknown);
    ///   peers must be trusted explicitly.
    /// - [`Unknown`](TrustDecision::Unknown) returns
    ///   [`Err(PeerTrustError::Unknown)`](PeerTrustError::Unknown);
    ///   peers must be trusted explicitly.
    pub fn resolve_trusted_peer(
        &self,
        node: NodeId,
    ) -> Result<[u8; NODE_ID_BYTES], PeerTrustError> {
        match self.decide(node) {
            TrustDecision::Trusted => Ok(*node.as_bytes()),
            TrustDecision::Revoked => Err(PeerTrustError::Revoked),
            TrustDecision::Unknown => Err(PeerTrustError::Unknown),
        }
    }

    /// Verifies that an observed Ed25519 static public key belongs to a
    /// trusted peer.
    ///
    /// Use this to gate a handshake on an identity key observed on the
    /// wire (for example the static key carried in a secure-channel
    /// handshake message) before deriving any session keys. The same
    /// fail-closed semantics apply as for
    /// [`resolve_trusted_peer`](TrustStore::resolve_trusted_peer).
    pub fn verify_peer_identity(
        &self,
        public_key: &[u8; NODE_ID_BYTES],
    ) -> Result<(), PeerTrustError> {
        match self.decide(NodeId::from_bytes(*public_key)) {
            TrustDecision::Trusted => Ok(()),
            TrustDecision::Revoked => Err(PeerTrustError::Revoked),
            TrustDecision::Unknown => Err(PeerTrustError::Unknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(byte: u8) -> NodeId {
        NodeId::from_bytes([byte; NODE_ID_BYTES])
    }

    #[test]
    fn node_id_roundtrip() {
        let node = sample(0xab);
        let encoded = node.encode();
        assert_eq!(encoded.len(), NODE_ID_LEN);
        assert!(encoded.starts_with(NODE_ID_PREFIX));
        assert_eq!(NodeId::parse(&encoded).unwrap(), node);
        assert_eq!(NodeId::parse("alphex1").unwrap_err(), IdentityError::InvalidLength);
        assert_eq!(NodeId::parse("nope").unwrap_err(), IdentityError::InvalidPrefix);
        assert!(NodeId::parse(&format!("{NODE_ID_PREFIX}zz")).is_err());
    }

    #[test]
    fn unknown_is_denied_and_revocation_wins() {
        let mut store = TrustStore::new();
        let node = sample(1);
        assert_eq!(store.decide(node), TrustDecision::Unknown);
        assert!(!store.decide(node).is_trusted());
        store.trust(node);
        assert_eq!(store.decide(node), TrustDecision::Trusted);
        assert_eq!(store.trusted_count(), 1);
        store.revoke(node);
        assert_eq!(store.decide(node), TrustDecision::Revoked);
        assert!(!store.decide(node).is_trusted());
        store.trust(node);
        assert_eq!(store.decide(node), TrustDecision::Trusted);
    }

    #[test]
    fn duplicate_trust_is_idempotent() {
        let mut store = TrustStore::new();
        let node = sample(2);
        store.trust(node);
        store.trust(node);
        assert_eq!(store.trusted_count(), 1);
    }

    #[test]
    fn resolve_trusted_peer_returns_public_key_for_trusted_nodes() {
        let mut store = TrustStore::new();
        let node = sample(0x5a);
        store.trust(node);
        assert_eq!(store.resolve_trusted_peer(node), Ok(*node.as_bytes()));
        assert_eq!(store.trusted_count(), 1);
    }

    #[test]
    fn resolve_trusted_peer_rejects_revoked_and_unknown_nodes() {
        let mut store = TrustStore::new();
        let revoked = sample(3);
        store.trust(revoked);
        store.revoke(revoked);
        assert_eq!(
            store.resolve_trusted_peer(revoked),
            Err(PeerTrustError::Revoked)
        );
        assert_eq!(
            store.resolve_trusted_peer(sample(4)),
            Err(PeerTrustError::Unknown)
        );
    }

    #[test]
    fn verify_peer_identity_is_fail_closed() {
        let mut store = TrustStore::new();
        let key = [0x21_u8; NODE_ID_BYTES];
        store.trust_public_key(key);
        assert_eq!(store.verify_peer_identity(&key), Ok(()));

        store.revoke_public_key(key);
        assert_eq!(
            store.verify_peer_identity(&key),
            Err(PeerTrustError::Revoked)
        );

        let empty = TrustStore::new();
        assert_eq!(
            empty.verify_peer_identity(&key),
            Err(PeerTrustError::Unknown)
        );
    }

    #[test]
    fn verify_peer_identity_rejects_wrong_keys() {
        let mut store = TrustStore::new();
        let key = [0x77_u8; NODE_ID_BYTES];
        store.trust_public_key(key);
        let wrong = [0x78_u8; NODE_ID_BYTES];
        assert_eq!(
            store.verify_peer_identity(&wrong),
            Err(PeerTrustError::Unknown)
        );
        assert_eq!(
            store.resolve_trusted_peer(NodeId::from_bytes(wrong)),
            Err(PeerTrustError::Unknown)
        );
    }

    #[test]
    fn public_key_helpers_roundtrip_node_ids() {
        let key = [0xab_u8; NODE_ID_BYTES];
        let node = NodeId::from_public_key(key);
        assert_eq!(node.as_bytes(), &key);
        assert_eq!(*node.as_bytes(), key);
        assert_eq!(
            NodeId::parse(&node.encode()).unwrap(),
            NodeId::from_public_key(key)
        );

        let mut store = TrustStore::new();
        store.trust_public_key(key);
        assert_eq!(store.resolve_trusted_peer(node), Ok(key));
        assert_eq!(store.verify_peer_identity(node.as_bytes()), Ok(()));
    }

    #[test]
    fn peer_trust_error_display_is_helpful() {
        fn assert_error<E: std::error::Error>() {}
        assert_error::<PeerTrustError>();
        assert_eq!(
            PeerTrustError::Revoked.to_string(),
            "peer identity has been revoked"
        );
        assert_eq!(
            PeerTrustError::Unknown.to_string(),
            "peer identity is not in the trust store"
        );
    }
}
