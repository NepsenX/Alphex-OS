//! Identity `TrustStore` integration for the secure channel.
//!
//! A [`NodeId`](alphex_identity::NodeId) is exactly the 32 bytes of a
//! peer's static Ed25519 public key, so this module maps
//! [`Identity`](crate::Identity) to and from node ids and resolves or
//! verifies expected peer identities through the fail-closed
//! [`TrustStore`](alphex_identity::TrustStore):
//!
//! - Only peers whose trust decision is
//!   [`Trusted`](alphex_identity::TrustDecision::Trusted) may complete a
//!   handshake: resolve the expected static key with
//!   [`resolve_trusted_peer_key`] before calling
//!   [`start_handshake`](crate::start_handshake), or verify an identity
//!   key observed on the wire with [`verify_handshake_peer`] before
//!   calling [`respond_handshake`](crate::respond_handshake).
//! - Revoked peers and unknown peers are both rejected (with distinct
//!   errors); there is no "trust on first use" here.
//! - Revocation wins while it is in effect: a peer that was trusted and
//!   then revoked fails verification until explicitly trusted again.
//!
//! The transport-level handshake helpers in the `alphex-transport`
//! crate enforce exactly these semantics on both sides.

use alphex_identity::{NodeId, PeerTrustError, TrustStore};

use crate::{HandshakeMessage, Identity, KEY_LEN};

/// Compile-time guarantee that node ids and static keys have the same
/// width on the wire.
const _: () = assert!(KEY_LEN == alphex_identity::NODE_ID_BYTES);

/// Returns the public [`NodeId`] for a static [`Identity`].
///
/// The node id bytes are the identity's static Ed25519 public key, so
/// [`node_id`](alphex_identity::NodeId::as_bytes) of the result equals
/// [`Identity::public_key`].
#[must_use]
pub fn node_id(identity: &Identity) -> NodeId {
    NodeId::from_public_key(identity.public_key())
}

/// Returns the Ed25519 static public key for a [`NodeId`].
///
/// This is the inverse of [`node_id`] and the identity mapping over
/// the node id bytes.
#[must_use]
pub fn public_key(node: &NodeId) -> [u8; KEY_LEN] {
    *node.as_bytes()
}

/// Resolves the expected static public key for a peer [`NodeId`]
/// through the trust store, fail-closed.
///
/// Returns a copy of the node id bytes (the peer's expected static
/// Ed25519 public key) when the peer is
/// [`Trusted`](alphex_identity::TrustDecision::Trusted), and errors for
/// revoked or unknown peers. Use the returned key as the `peer_public`
/// argument of [`start_handshake`](crate::start_handshake) so a
/// handshake can only be initiated towards a trusted peer.
pub fn resolve_trusted_peer_key(
    store: &TrustStore,
    peer: &NodeId,
) -> Result<[u8; KEY_LEN], PeerTrustError> {
    store.resolve_trusted_peer(*peer)
}

/// Verifies that an observed static Ed25519 public key belongs to a
/// trusted peer, fail-closed.
pub fn verify_peer_identity(
    store: &TrustStore,
    public_key: &[u8; KEY_LEN],
) -> Result<(), PeerTrustError> {
    store.verify_peer_identity(public_key)
}

/// Verifies that the static identity carried by a handshake message
/// belongs to a trusted peer, fail-closed.
///
/// A responder should call this with the decoded Init message **before**
/// running [`respond_handshake`](crate::respond_handshake), so that no
/// signature verification, key agreement, or response is produced for
/// revoked or unknown peers. On success the message's
/// [`static_public`](HandshakeMessage::static_public) is the trusted
/// expected peer key to pass on.
pub fn verify_handshake_peer(
    store: &TrustStore,
    message: &HandshakeMessage,
) -> Result<(), PeerTrustError> {
    store.verify_peer_identity(message.static_public())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{start_handshake, Role, HANDSHAKE_MESSAGE_LEN, HANDSHAKE_NONCE_LEN};

    fn pattern(start: u8) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = start.wrapping_add(i as u8);
        }
        out
    }

    #[test]
    fn identity_maps_to_node_id_and_back() {
        let alice = Identity::from_seed(pattern(0x10));
        let node = node_id(&alice);
        assert_eq!(node.as_bytes(), &alice.public_key());
        assert_eq!(public_key(&node), alice.public_key());
        assert_eq!(node, NodeId::from_public_key(alice.public_key()));
        // The mapping round-trips through the textual encoding too.
        assert_eq!(NodeId::parse(&node.encode()).unwrap(), node);
    }

    #[test]
    fn resolve_trusted_peer_key_returns_expected_key() {
        let bob = Identity::from_seed(pattern(0x50));
        let bob_node = node_id(&bob);
        let mut store = TrustStore::new();
        assert_eq!(
            resolve_trusted_peer_key(&store, &bob_node),
            Err(PeerTrustError::Unknown)
        );
        store.trust_public_key(bob.public_key());
        assert_eq!(resolve_trusted_peer_key(&store, &bob_node), Ok(bob.public_key()));
        store.revoke_public_key(bob.public_key());
        assert_eq!(
            resolve_trusted_peer_key(&store, &bob_node),
            Err(PeerTrustError::Revoked)
        );
    }

    #[test]
    fn verify_handshake_peer_is_fail_closed() {
        let alice = Identity::from_seed(pattern(0x10));
        let bob = Identity::from_seed(pattern(0x50));
        let (_, init_bytes) = start_handshake(
            &alice,
            bob.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let init = HandshakeMessage::decode(&init_bytes).unwrap();
        assert_eq!(init.role(), Role::Initiator);

        let mut store = TrustStore::new();
        // Unknown peers are denied by default.
        assert_eq!(
            verify_handshake_peer(&store, &init),
            Err(PeerTrustError::Unknown)
        );
        assert_eq!(
            verify_peer_identity(&store, init.static_public()),
            Err(PeerTrustError::Unknown)
        );

        store.trust_public_key(alice.public_key());
        assert_eq!(verify_handshake_peer(&store, &init), Ok(()));
        assert_eq!(verify_peer_identity(&store, init.static_public()), Ok(()));

        // Revocation wins until the peer is trusted again.
        store.revoke_public_key(alice.public_key());
        assert_eq!(
            verify_handshake_peer(&store, &init),
            Err(PeerTrustError::Revoked)
        );
        store.trust_public_key(alice.public_key());
        assert_eq!(verify_handshake_peer(&store, &init), Ok(()));

        // Trusting other keys does not change this message's outcome.
        store.trust_public_key(bob.public_key());
        assert_eq!(verify_handshake_peer(&store, &init), Ok(()));

        // A handshake from a different, untrusted identity is rejected
        // even though other identities in the store are trusted.
        let carol = Identity::from_seed(pattern(0x90));
        let (_, carol_init) = start_handshake(
            &carol,
            bob.public_key(),
            pattern(0xc1),
            pattern(0xd1),
        )
        .unwrap();
        let carol_message = HandshakeMessage::decode(&carol_init).unwrap();
        assert_eq!(carol_message.static_public(), &carol.public_key());
        assert_eq!(
            verify_handshake_peer(&store, &carol_message),
            Err(PeerTrustError::Unknown)
        );

        // Sanity: the wire formats this module integrates with are stable.
        assert_eq!(HANDSHAKE_MESSAGE_LEN, 162);
        assert_eq!(HANDSHAKE_NONCE_LEN, 32);
    }

    #[test]
    fn peer_trust_errors_are_displayable() {
        fn assert_error<E: std::error::Error>() {}
        assert_error::<PeerTrustError>();
        assert!(!PeerTrustError::Revoked.to_string().is_empty());
        assert!(!PeerTrustError::Unknown.to_string().is_empty());
    }
}
