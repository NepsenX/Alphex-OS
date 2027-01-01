//! Bounded P2P framing and session primitives. Transport, sockets and
//! encryption are separate milestones in `alphex-crypto` / `alphex-p2p`
//! integration.

use std::fmt;

mod assembler;
mod replay;
mod session;

pub use assembler::{FrameAssembler, MAX_CONFIGURED_FRAME_BYTES};
pub use replay::ReplayWindow;
pub use session::{validate_peer_id, HandshakeState, PeerRegistry, PeerSession};

pub const PROTOCOL_VERSION: u8 = 1;
pub const FRAME_HEADER_LEN: usize = 8;
pub const MAX_FRAME_BYTES: u32 = 65_536;
pub const MAX_MESSAGE_BYTES: u32 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameKind {
    Hello = 1,
    Data = 2,
    Ping = 3,
    Pong = 4,
    Policy = 5,
    Manifest = 6,
    Reject = 7,
}

impl FrameKind {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Hello),
            2 => Some(Self::Data),
            3 => Some(Self::Ping),
            4 => Some(Self::Pong),
            5 => Some(Self::Policy),
            6 => Some(Self::Manifest),
            7 => Some(Self::Reject),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub header: FrameHeader,
    pub payload: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum P2pError {
    InvalidHeaderLength,
    UnsupportedVersion,
    UnknownFrameKind,
    FrameTooLarge,
    InvalidLimits,
    ReplayDetected,
    SequenceTooOld,
    InvalidWindowSize,
    CapacityExceeded,
    InvalidState,
    InvalidPeerId,
    PeerLimitExceeded,
    DuplicatePeer,
}

impl fmt::Display for P2pError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidHeaderLength => "frame header must be 8 bytes",
            Self::UnsupportedVersion => "unsupported P2P protocol version",
            Self::UnknownFrameKind => "unknown frame kind",
            Self::FrameTooLarge => "frame payload exceeds limit",
            Self::InvalidLimits => "invalid peer limits",
            Self::ReplayDetected => "replayed sequence number detected",
            Self::SequenceTooOld => "sequence number is outside the replay window",
            Self::InvalidWindowSize => "replay window size must be between 1 and 128",
            Self::CapacityExceeded => "frame assembler buffer capacity exceeded",
            Self::InvalidState => "operation is invalid in the current handshake state",
            Self::InvalidPeerId => "peer identifier is empty, too long, or contains unsafe characters",
            Self::PeerLimitExceeded => "peer registry limit reached",
            Self::DuplicatePeer => "peer identifier already exists",
        };
        f.write_str(message)
    }
}
impl std::error::Error for P2pError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameHeader {
    pub version: u8,
    pub kind: FrameKind,
    pub payload_len: u32,
}

impl FrameHeader {
    pub fn new(kind: FrameKind, payload_len: u32) -> Result<Self, P2pError> {
        if payload_len > MAX_FRAME_BYTES {
            return Err(P2pError::FrameTooLarge);
        }
        Ok(Self {
            version: PROTOCOL_VERSION,
            kind,
            payload_len,
        })
    }

    pub fn encode(&self) -> [u8; FRAME_HEADER_LEN] {
        let mut out = [0_u8; FRAME_HEADER_LEN];
        out[0] = self.version;
        out[1] = self.kind as u8;
        out[2..6].copy_from_slice(&self.payload_len.to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, P2pError> {
        if bytes.len() != FRAME_HEADER_LEN {
            return Err(P2pError::InvalidHeaderLength);
        }
        if bytes[0] != PROTOCOL_VERSION {
            return Err(P2pError::UnsupportedVersion);
        }
        let kind = FrameKind::from_u8(bytes[1]).ok_or(P2pError::UnknownFrameKind)?;
        let payload_len = u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        if payload_len > MAX_FRAME_BYTES {
            return Err(P2pError::FrameTooLarge);
        }
        Ok(Self {
            version: bytes[0],
            kind,
            payload_len,
        })
    }
}

/// Policy-bounded peer limits derived from a Blood `kind network` policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerLimits {
    pub max_peers: u32,
    pub max_message_bytes: u32,
}

impl PeerLimits {
    pub const DEFAULT: Self = Self {
        max_peers: 16,
        max_message_bytes: MAX_MESSAGE_BYTES,
    };

    pub fn new(max_peers: u32, max_message_bytes: u32) -> Result<Self, P2pError> {
        if !(1..=1024).contains(&max_peers)
            || !(1..=16 * 1024 * 1024).contains(&max_message_bytes)
        {
            return Err(P2pError::InvalidLimits);
        }
        Ok(Self {
            max_peers,
            max_message_bytes,
        })
    }

    pub fn accepts_message(&self, length: u32) -> bool {
        length <= self.max_message_bytes
    }
}

impl Default for PeerLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let header = FrameHeader::new(FrameKind::Manifest, 128).unwrap();
        let bytes = header.encode();
        assert_eq!(FrameHeader::decode(&bytes).unwrap(), header);
        assert_eq!(
            FrameHeader::new(FrameKind::Data, MAX_FRAME_BYTES + 1),
            Err(P2pError::FrameTooLarge)
        );
    }

    #[test]
    fn invalid_headers_are_rejected() {
        assert_eq!(FrameHeader::decode(&[0; 7]), Err(P2pError::InvalidHeaderLength));
        let header = FrameHeader::new(FrameKind::Ping, 1).unwrap().encode();
        let mut wrong_version = header;
        wrong_version[0] = 9;
        assert_eq!(FrameHeader::decode(&wrong_version), Err(P2pError::UnsupportedVersion));
        let mut wrong_kind = header;
        wrong_kind[1] = 99;
        assert_eq!(FrameHeader::decode(&wrong_kind), Err(P2pError::UnknownFrameKind));
        let mut too_large = header;
        too_large[2..6].copy_from_slice(&(MAX_FRAME_BYTES + 1).to_be_bytes());
        assert_eq!(FrameHeader::decode(&too_large), Err(P2pError::FrameTooLarge));
    }

    #[test]
    fn peer_limits_are_bounded() {
        let limits = PeerLimits::default();
        assert!(limits.accepts_message(1024));
        assert!(!limits.accepts_message(MAX_MESSAGE_BYTES + 1));
        assert_eq!(PeerLimits::new(0, 1024), Err(P2pError::InvalidLimits));
        assert_eq!(PeerLimits::new(16, 0), Err(P2pError::InvalidLimits));
        assert!(PeerLimits::new(16, 1024 * 1024).is_ok());
    }
}
