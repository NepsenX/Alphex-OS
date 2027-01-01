//! Per-peer handshake state, replay integration, and bounded peer registry.

use std::collections::BTreeMap;

use crate::{P2pError, PeerLimits, ReplayWindow};

pub const MAX_PEER_ID_LEN: usize = 128;

/// Validate a peer identifier: non-empty, at most 128 bytes, and restricted
/// to printable ASCII identifier characters (`A-Z`, `a-z`, `0-9`, `-_.:@`).
pub fn validate_peer_id(id: &str) -> Result<(), P2pError> {
    if id.is_empty() || id.len() > MAX_PEER_ID_LEN {
        return Err(P2pError::InvalidPeerId);
    }
    let safe = id.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'@')
    });
    if !safe {
        return Err(P2pError::InvalidPeerId);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandshakeState {
    Init,
    HelloSent,
    Established,
    Closed,
}

/// Bounded per-peer session state.
#[derive(Clone, Debug)]
pub struct PeerSession {
    pub node_id: Option<String>,
    pub state: HandshakeState,
    pub replay: ReplayWindow,
    pub last_activity_ms: u64,
}

impl PeerSession {
    pub fn new(window_size: u8) -> Result<Self, P2pError> {
        Ok(Self {
            node_id: None,
            state: HandshakeState::Init,
            replay: ReplayWindow::new(window_size)?,
            last_activity_ms: 0,
        })
    }

    pub fn with_node_id(window_size: u8, node_id: &str) -> Result<Self, P2pError> {
        validate_peer_id(node_id)?;
        let mut session = Self::new(window_size)?;
        session.node_id = Some(node_id.to_owned());
        Ok(session)
    }

    pub fn set_node_id(&mut self, node_id: &str) -> Result<(), P2pError> {
        validate_peer_id(node_id)?;
        self.node_id = Some(node_id.to_owned());
        Ok(())
    }

    /// Begin the handshake from `Init`. Moves the session to `HelloSent`.
    pub fn begin_handshake(&mut self) -> Result<(), P2pError> {
        match self.state {
            HandshakeState::Init => {
                self.state = HandshakeState::HelloSent;
                Ok(())
            }
            _ => Err(P2pError::InvalidState),
        }
    }

    /// Record that the hello frame has been sent. Allowed from `Init` or
    /// idempotently from `HelloSent`.
    pub fn mark_hello_sent(&mut self) -> Result<(), P2pError> {
        match self.state {
            HandshakeState::Init | HandshakeState::HelloSent => {
                self.state = HandshakeState::HelloSent;
                Ok(())
            }
            _ => Err(P2pError::InvalidState),
        }
    }

    /// Complete the handshake. Only valid from `HelloSent`.
    pub fn establish(&mut self) -> Result<(), P2pError> {
        match self.state {
            HandshakeState::HelloSent => {
                self.state = HandshakeState::Established;
                Ok(())
            }
            _ => Err(P2pError::InvalidState),
        }
    }

    /// Close the session from any state. Idempotent.
    pub fn close(&mut self) {
        self.state = HandshakeState::Closed;
    }

    /// Record activity at `now_ms`. Timestamps never move backwards.
    pub fn touch(&mut self, now_ms: u64) {
        self.last_activity_ms = self.last_activity_ms.max(now_ms);
    }

    /// A session is expired once `timeout_ms` has elapsed since the last
    /// activity, including exactly at the boundary.
    pub fn is_expired(&self, now_ms: u64, timeout_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_activity_ms) >= timeout_ms
    }

    /// Accept a sequence number only for established sessions.
    pub fn accept_sequence(&mut self, seq: u64) -> Result<(), P2pError> {
        if self.state != HandshakeState::Established {
            return Err(P2pError::InvalidState);
        }
        self.replay.check_and_record(seq)
    }
}

/// Bounded registry of peers keyed by validated identifier.
#[derive(Clone, Debug)]
pub struct PeerRegistry {
    max_peers: usize,
    peers: BTreeMap<String, PeerSession>,
}

impl PeerRegistry {
    pub fn new(limits: PeerLimits) -> Self {
        Self {
            max_peers: limits.max_peers as usize,
            peers: BTreeMap::new(),
        }
    }

    pub fn max_peers(&self) -> usize {
        self.max_peers
    }

    pub fn add_peer(
        &mut self,
        id: impl Into<String>,
        session: PeerSession,
    ) -> Result<(), P2pError> {
        let id = id.into();
        validate_peer_id(&id)?;
        if self.peers.contains_key(&id) {
            return Err(P2pError::DuplicatePeer);
        }
        if self.peers.len() >= self.max_peers {
            return Err(P2pError::PeerLimitExceeded);
        }
        self.peers.insert(id, session);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&PeerSession> {
        self.peers.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut PeerSession> {
        self.peers.get_mut(id)
    }

    pub fn remove(&mut self, id: &str) -> Option<PeerSession> {
        self.peers.remove(id)
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    /// Number of peers whose session is not `Closed`.
    pub fn active_count(&self) -> usize {
        self.peers
            .values()
            .filter(|session| session.state != HandshakeState::Closed)
            .count()
    }

    /// Remove every peer whose session is expired at `now_ms`, returning the
    /// number of removed peers.
    pub fn purge_expired(&mut self, now_ms: u64, timeout_ms: u64) -> usize {
        let before = self.peers.len();
        self.peers
            .retain(|_, session| !session.is_expired(now_ms, timeout_ms));
        before - self.peers.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_transitions_follow_handshake_order() {
        let mut session = PeerSession::new(64).unwrap();
        assert_eq!(session.node_id, None);
        assert_eq!(session.state, HandshakeState::Init);
        assert_eq!(session.last_activity_ms, 0);

        assert_eq!(session.begin_handshake(), Ok(()));
        assert_eq!(session.state, HandshakeState::HelloSent);
        assert_eq!(session.mark_hello_sent(), Ok(()));
        assert_eq!(session.state, HandshakeState::HelloSent);
        assert_eq!(session.establish(), Ok(()));
        assert_eq!(session.state, HandshakeState::Established);
        session.close();
        assert_eq!(session.state, HandshakeState::Closed);
    }

    #[test]
    fn session_mark_hello_sent_from_init_is_valid() {
        let mut session = PeerSession::new(16).unwrap();
        assert_eq!(session.mark_hello_sent(), Ok(()));
        assert_eq!(session.state, HandshakeState::HelloSent);
        assert_eq!(session.establish(), Ok(()));
        assert_eq!(session.state, HandshakeState::Established);
    }

    #[test]
    fn session_rejects_invalid_transitions() {
        let mut session = PeerSession::new(16).unwrap();
        assert_eq!(session.establish(), Err(P2pError::InvalidState));

        let mut duplicate_begin = PeerSession::new(16).unwrap();
        assert_eq!(duplicate_begin.begin_handshake(), Ok(()));
        assert_eq!(duplicate_begin.begin_handshake(), Err(P2pError::InvalidState));
        assert_eq!(duplicate_begin.establish(), Ok(()));
        assert_eq!(duplicate_begin.begin_handshake(), Err(P2pError::InvalidState));
        assert_eq!(duplicate_begin.mark_hello_sent(), Err(P2pError::InvalidState));

        let mut closed = PeerSession::new(16).unwrap();
        closed.close();
        assert_eq!(closed.begin_handshake(), Err(P2pError::InvalidState));
        assert_eq!(closed.mark_hello_sent(), Err(P2pError::InvalidState));
        assert_eq!(closed.establish(), Err(P2pError::InvalidState));
        closed.close();
        assert_eq!(closed.state, HandshakeState::Closed);
    }

    #[test]
    fn session_rejects_sequence_before_established() {
        let mut session = PeerSession::new(8).unwrap();
        assert_eq!(session.accept_sequence(1), Err(P2pError::InvalidState));
        assert_eq!(session.begin_handshake(), Ok(()));
        assert_eq!(session.accept_sequence(1), Err(P2pError::InvalidState));
        assert_eq!(session.establish(), Ok(()));
        assert_eq!(session.accept_sequence(1), Ok(()));
        assert_eq!(session.accept_sequence(1), Err(P2pError::ReplayDetected));
        session.close();
        assert_eq!(session.accept_sequence(2), Err(P2pError::InvalidState));
    }

    #[test]
    fn session_validates_peer_ids() {
        let session = PeerSession::with_node_id(16, "node-01:alpha").unwrap();
        assert_eq!(session.node_id.as_deref(), Some("node-01:alpha"));

        assert_eq!(
            PeerSession::with_node_id(16, "").unwrap_err(),
            P2pError::InvalidPeerId
        );
        let too_long = "a".repeat(MAX_PEER_ID_LEN + 1);
        assert_eq!(validate_peer_id(&too_long), Err(P2pError::InvalidPeerId));
        assert_eq!(validate_peer_id(&"a".repeat(MAX_PEER_ID_LEN)), Ok(()));
        assert_eq!(validate_peer_id("bad peer"), Err(P2pError::InvalidPeerId));
        assert_eq!(validate_peer_id("bad/peer"), Err(P2pError::InvalidPeerId));
        assert_eq!(validate_peer_id("bad\npeer"), Err(P2pError::InvalidPeerId));
        assert_eq!(validate_peer_id("ümlaut"), Err(P2pError::InvalidPeerId));

        let mut mutable = PeerSession::new(16).unwrap();
        assert_eq!(mutable.set_node_id("peer_2"), Ok(()));
        assert_eq!(mutable.node_id.as_deref(), Some("peer_2"));
        assert_eq!(mutable.set_node_id(""), Err(P2pError::InvalidPeerId));
        assert_eq!(mutable.node_id.as_deref(), Some("peer_2"));
        assert_eq!(PeerSession::new(0).unwrap_err(), P2pError::InvalidWindowSize);
    }

    #[test]
    fn session_touch_and_expiry_boundaries() {
        let mut session = PeerSession::new(8).unwrap();
        assert!(!session.is_expired(999, 1000));
        assert!(session.is_expired(1000, 1000));
        assert!(session.is_expired(0, 0));

        session.touch(500);
        assert_eq!(session.last_activity_ms, 500);
        session.touch(400);
        assert_eq!(session.last_activity_ms, 500);
        assert!(!session.is_expired(1499, 1000));
        assert!(session.is_expired(1500, 1000));
        assert!(session.is_expired(2000, 1000));
        // A clock before last_activity clamps elapsed time to zero.
        assert!(!session.is_expired(100, 1000));
    }

    #[test]
    fn registry_add_get_remove_and_counts() {
        let limits = PeerLimits::new(3, 1024).unwrap();
        let mut registry = PeerRegistry::new(limits);
        assert_eq!(registry.max_peers(), 3);
        assert!(registry.is_empty());

        let mut a = PeerSession::new(8).unwrap();
        a.begin_handshake().unwrap();
        let b = PeerSession::new(8).unwrap();
        let mut c = PeerSession::new(8).unwrap();
        c.close();

        assert_eq!(registry.add_peer("peer-a", a), Ok(()));
        assert_eq!(registry.add_peer("peer-b", b), Ok(()));
        assert_eq!(registry.add_peer("peer-c", c), Ok(()));
        assert_eq!(registry.len(), 3);
        assert_eq!(registry.active_count(), 2);
        assert!(registry.get("peer-a").is_some());
        assert!(registry.get("missing").is_none());
        assert_eq!(registry.get("peer-c").unwrap().state, HandshakeState::Closed);

        let removed = registry.remove("peer-b").unwrap();
        assert_eq!(removed.state, HandshakeState::Init);
        assert_eq!(registry.len(), 2);
        assert!(registry.remove("peer-b").is_none());
    }

    #[test]
    fn registry_rejects_duplicate_and_invalid_peer_ids() {
        let limits = PeerLimits::new(4, 1024).unwrap();
        let mut registry = PeerRegistry::new(limits);
        assert_eq!(registry.add_peer("peer-1", PeerSession::new(8).unwrap()), Ok(()));
        assert_eq!(
            registry.add_peer("peer-1", PeerSession::new(8).unwrap()),
            Err(P2pError::DuplicatePeer)
        );
        assert_eq!(
            registry.add_peer("", PeerSession::new(8).unwrap()),
            Err(P2pError::InvalidPeerId)
        );
        assert_eq!(
            registry.add_peer("bad id", PeerSession::new(8).unwrap()),
            Err(P2pError::InvalidPeerId)
        );
        let long_id = "x".repeat(MAX_PEER_ID_LEN + 1);
        assert_eq!(
            registry.add_peer(long_id, PeerSession::new(8).unwrap()),
            Err(P2pError::InvalidPeerId)
        );
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn registry_enforces_max_peers_limit() {
        let limits = PeerLimits::new(2, 1024).unwrap();
        let mut registry = PeerRegistry::new(limits);
        assert_eq!(registry.add_peer("p1", PeerSession::new(8).unwrap()), Ok(()));
        assert_eq!(registry.add_peer("p2", PeerSession::new(8).unwrap()), Ok(()));
        assert_eq!(
            registry.add_peer("p3", PeerSession::new(8).unwrap()),
            Err(P2pError::PeerLimitExceeded)
        );
        assert_eq!(registry.len(), 2);

        // Removing a peer frees capacity, and duplicates still report DuplicatePeer.
        assert!(registry.remove("p1").is_some());
        assert_eq!(
            registry.add_peer("p2", PeerSession::new(8).unwrap()),
            Err(P2pError::DuplicatePeer)
        );
        assert_eq!(registry.add_peer("p3", PeerSession::new(8).unwrap()), Ok(()));
        assert_eq!(registry.len(), 2);
    }

    #[test]
    fn registry_purges_expired_peers() {
        let limits = PeerLimits::new(4, 1024).unwrap();
        let mut registry = PeerRegistry::new(limits);
        let mut fresh = PeerSession::new(8).unwrap();
        fresh.touch(1000);
        let mut stale = PeerSession::new(8).unwrap();
        stale.touch(100);
        let mut boundary = PeerSession::new(8).unwrap();
        boundary.touch(500);

        registry.add_peer("fresh", fresh).unwrap();
        registry.add_peer("stale", stale).unwrap();
        registry.add_peer("boundary", boundary).unwrap();

        // At now=1500 with timeout=1000: stale (1400) and boundary (1000) expire,
        // fresh (500) does not.
        let removed = registry.purge_expired(1500, 1000);
        assert_eq!(removed, 2);
        assert_eq!(registry.len(), 1);
        assert!(registry.get("fresh").is_some());
        assert!(registry.get("stale").is_none());
        assert!(registry.get("boundary").is_none());
        assert_eq!(registry.purge_expired(1500, 1000), 0);
    }

    #[test]
    fn registry_active_count_updates_after_state_changes() {
        let limits = PeerLimits::new(4, 1024).unwrap();
        let mut registry = PeerRegistry::new(limits);
        for id in ["one", "two", "three"] {
            registry.add_peer(id, PeerSession::new(8).unwrap()).unwrap();
        }
        assert_eq!(registry.active_count(), 3);
        registry.get_mut("one").unwrap().close();
        assert_eq!(registry.active_count(), 2);
        assert_eq!(registry.len(), 3);
        registry.get_mut("two").unwrap().close();
        registry.get_mut("three").unwrap().close();
        assert_eq!(registry.active_count(), 0);
        assert_eq!(registry.len(), 3);
    }
}
