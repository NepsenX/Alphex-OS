//! `alphex-secure-channel` — authenticated, encrypted P2P secure channel.
//!
//! # Status (read this before using)
//!
//! This crate is a **scaffold**, not a production-hardened protocol and
//! **not side-channel audited**. Handshake and session messages are
//! wired onto bounded `alphex-p2p` frames in [`framing`] and onto the
//! fail-closed `alphex-identity` trust store in [`trust`]; blocking TCP
//! and in-memory transports live in the sibling `alphex-transport`
//! crate.
//!
//! It composes the existing verified primitives in `alphex-crypto`:
//!
//! - **Identity:** a static Ed25519 keypair (32-byte seed + 32-byte public
//!   key). The caller supplies its own seed and the public key it expects
//!   for the peer.
//! - **Handshake (2 messages: Init -> Response):** each side supplies 32
//!   random bytes for a fresh ephemeral X25519 secret and 32 random bytes
//!   for a handshake nonce. There is no internal RNG; all randomness is
//!   caller-supplied so the protocol is deterministic and testable.
//! - **Key agreement:** X25519 shared secret plus the SHA-256 hash of a
//!   canonical transcript are fed into HKDF-SHA-256 with distinct
//!   direction-specific `info` labels.
//! - **Session:** XChaCha20-Poly1305 with per-direction keys and strictly
//!   sequential 64-bit sequence numbers. Each message header carries the
//!   sequence number and direction; both are bound into the nonce and the
//!   AEAD associated data. Replayed, reordered, and wrong-direction
//!   messages are rejected. Failed `open` calls never advance state.
//!
//! # Wire formats
//!
//! ## Handshake message ([`HANDSHAKE_MESSAGE_LEN`] = 162 bytes)
//!
//! ```text
//! offset  size  field
//! 0       1     protocol version (must be 1)
//! 1       1     role (1 = initiator, 2 = responder)
//! 2       32    ephemeral X25519 public key
//! 34      32    static Ed25519 identity public key
//! 66      32    handshake nonce (caller-supplied)
//! 98      64    Ed25519 signature
//! ```
//!
//! Any other length (truncated or trailing bytes) is rejected.
//!
//! ## Transcript and signatures
//!
//! ```text
//! transcript =
//!     "alphex-secure-channel/v1/transcript" ||
//!     version(1) ||
//!     initiator_ephemeral_public(32) ||
//!     responder_ephemeral_public(32) ||
//!     initiator_static_public(32) ||
//!     responder_static_public(32) ||
//!     initiator_nonce(32) ||
//!     responder_nonce(32)
//!
//! transcript_hash = SHA-256(transcript)
//!
//! initiator_signature = Ed25519(
//!     initiator_static_seed,
//!     "alphex-secure-channel/v1/signature/initiator" ||
//!     version(1) || initiator_ephemeral_public(32) ||
//!     initiator_static_public(32) || initiator_nonce(32))
//!
//! responder_signature = Ed25519(
//!     responder_static_seed,
//!     "alphex-secure-channel/v1/signature/responder" || transcript)
//! ```
//!
//! In a two-message handshake the initiator signs its own fields before it
//! has seen the responder's ephemeral key and nonce; the responder signs
//! the full transcript including both ephemeral keys, both static keys, and
//! both nonces. The initiator verifies the responder signature against the
//! full transcript before deriving any session key, so tampering with any
//! handshake field is detected on both sides.
//!
//! ## Key derivation
//!
//! ```text
//! shared = X25519(local_ephemeral_secret, peer_ephemeral_public)
//! key(initiator -> responder) =
//!     HKDF-SHA-256(ikm = shared, salt = transcript_hash,
//!                  info = "alphex-secure-channel/v1/key/initiator-to-responder",
//!                  len = 32)
//! key(responder -> initiator) =
//!     HKDF-SHA-256(ikm = shared, salt = transcript_hash,
//!                  info = "alphex-secure-channel/v1/key/responder-to-initiator",
//!                  len = 32)
//! ```
//!
//! An all-zero X25519 shared secret is rejected, which catches all
//! small-order peer ephemeral public keys.
//!
//! ## Session message
//!
//! ```text
//! offset  size       field
//! 0       8          sequence number, big-endian u64
//! 8       1          direction (0 = initiator->responder, 1 = responder->initiator)
//! 9       len(ct)+16 XChaCha20-Poly1305 ciphertext || 16-byte tag
//! ```
//!
//! ## Session nonce (24 bytes)
//!
//! ```text
//! bytes 0..8   sequence number, big-endian
//! byte  8      direction byte (0 or 1)
//! bytes 9..24  zero
//! ```
//!
//! ## Session AEAD associated data
//!
//! ```text
//! "alphex-secure-channel/v1/aead-aad" ||
//! message_header(9) ||
//! caller_aad
//! ```
//!
//! The nonce is unique per (key, direction, sequence); sequence numbers
//! are strictly monotonic per sender and each direction has a distinct key.
//! Callers must never reuse an ephemeral secret, handshake nonce, or
//! identity seed across handshakes, and must not clone session state.
//!
//! # Limitations
//!
//! - No post-handshake key ratchet, no rekeying, no key confirmation
//!   message beyond the responder's transcript signature.
//! - Handshake messages are fixed-size only; there is no negotiation or
//!   fragmentation.
//! - Secrets are not explicitly zeroized on drop.
//! - Framing and identity-trust wiring live in [`framing`] and [`trust`];
//!   blocking TCP and in-memory transports live in `alphex-transport`.
//!   There is still no replay cache across sessions and no denial of
//!   service protection; the caller must supply fresh randomness.
//! - Session data is unfragmented: a framed session message must fit a
//!   single p2p frame, capping plaintext at
//!   [`MAX_FRAMED_PLAINTEXT_BYTES`] (65511 bytes).
//! - Primitives come from `alphex-crypto`, which is itself a scaffold and
//!   has not been side-channel audited. Use reviewed, audited crates for
//!   production cryptography.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fmt;

use alphex_crypto::aead::AeadError;
use alphex_crypto::ed25519;
use alphex_crypto::hkdf;
use alphex_crypto::x25519;
use alphex_crypto::{XChaCha20Poly1305, sha256};

/// Frame mapping of handshake/session messages onto `alphex-p2p`
/// frames.
pub mod framing;

/// Identity and trust-store integration for peer verification.
pub mod trust;

pub use framing::{
    decode_handshake_frame, decode_reject_frame, decode_session_frame, encode_frame_bytes,
    handshake_frame, reject_frame, session_frame, FramingError, HANDSHAKE_FRAME_KIND,
    MAX_FRAMED_PLAINTEXT_BYTES, MAX_FRAMED_SESSION_MESSAGE_BYTES, REJECT_FRAME_KIND,
    SESSION_FRAME_KIND,
};
pub use trust::{
    node_id, public_key, resolve_trusted_peer_key, verify_handshake_peer, verify_peer_identity,
};

/// Protocol version carried in every handshake message.
pub const PROTOCOL_VERSION: u8 = 1;

/// Length of static and ephemeral public keys, nonces, and shared secrets.
pub const KEY_LEN: usize = 32;

/// Length of a handshake message in bytes.
pub const HANDSHAKE_MESSAGE_LEN: usize = 162;

/// Maximum accepted handshake message size in bytes.
///
/// Handshake messages are fixed-size; any shorter or longer input is
/// rejected.
pub const MAX_HANDSHAKE_MESSAGE_BYTES: usize = HANDSHAKE_MESSAGE_LEN;

/// Length of the 32-byte handshake nonce.
pub const HANDSHAKE_NONCE_LEN: usize = 32;

/// Length of the session message header (8-byte sequence + 1-byte direction).
pub const SESSION_HEADER_LEN: usize = 9;

/// Length of the XChaCha20-Poly1305 session nonce.
pub const SESSION_NONCE_LEN: usize = 24;

/// Length of the Poly1305 authentication tag.
pub const AEAD_TAG_LEN: usize = 16;

/// Maximum plaintext length accepted by the session AEAD (64 MiB, matching
/// `alphex_crypto::MAX_PLAINTEXT_LEN`).
pub const MAX_PLAINTEXT_LEN: usize = 64 * 1024 * 1024;

/// Maximum session message size in bytes (header + plaintext + tag).
pub const MAX_SESSION_MESSAGE_BYTES: usize =
    SESSION_HEADER_LEN + MAX_PLAINTEXT_LEN + AEAD_TAG_LEN;

const TRANSCRIPT_DOMAIN: &[u8] = b"alphex-secure-channel/v1/transcript";
const SIG_DOMAIN_INITIATOR: &[u8] = b"alphex-secure-channel/v1/signature/initiator";
const SIG_DOMAIN_RESPONDER: &[u8] = b"alphex-secure-channel/v1/signature/responder";
const KEY_DOMAIN_INITIATOR_TO_RESPONDER: &[u8] =
    b"alphex-secure-channel/v1/key/initiator-to-responder";
const KEY_DOMAIN_RESPONDER_TO_INITIATOR: &[u8] =
    b"alphex-secure-channel/v1/key/responder-to-initiator";
const AEAD_AAD_DOMAIN: &[u8] = b"alphex-secure-channel/v1/aead-aad";

/// Errors returned by handshake and session operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecureChannelError {
    /// Handshake message carries an unsupported protocol version.
    UnsupportedVersion(u8),
    /// Handshake message carries a role byte other than 1 or 2.
    InvalidRole(u8),
    /// Handshake message is for the wrong role at this stage.
    UnexpectedRole {
        /// Role required by this side of the handshake.
        expected: Role,
        /// Role found in the message.
        found: Role,
    },
    /// Handshake message is truncated, has trailing bytes, or is oversized.
    InvalidHandshakeLength {
        /// Required fixed length in bytes.
        expected: usize,
        /// Actual input length in bytes.
        actual: usize,
    },
    /// Peer static identity key does not match the expected public key.
    IdentityMismatch,
    /// Peer Ed25519 signature over the transcript failed verification.
    SignatureVerificationFailed,
    /// Local ephemeral public key was degenerate (all zero).
    InvalidEphemeralKey,
    /// X25519 shared secret is all zero (small-order peer ephemeral key).
    ZeroSharedSecret,
    /// HKDF key derivation failed.
    KeyDerivationFailed,
    /// Plaintext or ciphertext exceeds [`MAX_PLAINTEXT_LEN`].
    MessageTooLarge {
        /// Maximum accepted plaintext length in bytes.
        max: usize,
    },
    /// Session message is shorter than header plus authentication tag.
    MessageTooShort {
        /// Minimum accepted session message length in bytes.
        minimum: usize,
    },
    /// Session header direction byte is neither 0 nor 1.
    UnknownDirection(u8),
    /// Session message travels in the wrong direction for this endpoint.
    DirectionMismatch {
        /// Direction this endpoint expects to receive.
        expected: Direction,
        /// Direction found in the message header.
        found: Direction,
    },
    /// Session message sequence number does not match the next expected
    /// value (replay, reorder, gap, or forgery).
    SequenceMismatch {
        /// Next expected receive sequence number.
        expected: u64,
        /// Sequence number found in the message header.
        received: u64,
    },
    /// Sequence number space is exhausted; a fresh handshake is required.
    SequenceExhausted,
    /// AEAD authentication failed; no plaintext is returned.
    AuthenticationFailed,
}

impl fmt::Display for SecureChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported secure-channel version {v}"),
            Self::InvalidRole(r) => write!(f, "invalid handshake role byte {r}"),
            Self::UnexpectedRole { expected, found } => {
                write!(f, "expected handshake role {expected}, found {found}")
            }
            Self::InvalidHandshakeLength { expected, actual } => {
                write!(f, "handshake message must be {expected} bytes, got {actual}")
            }
            Self::IdentityMismatch => f.write_str("peer identity does not match expected key"),
            Self::SignatureVerificationFailed => f.write_str("handshake signature is invalid"),
            Self::InvalidEphemeralKey => f.write_str("local ephemeral public key is degenerate"),
            Self::ZeroSharedSecret => f.write_str("X25519 shared secret is all zero"),
            Self::KeyDerivationFailed => f.write_str("session key derivation failed"),
            Self::MessageTooLarge { max } => write!(f, "message exceeds {max} byte plaintext limit"),
            Self::MessageTooShort { minimum } => {
                write!(f, "session message must be at least {minimum} bytes")
            }
            Self::UnknownDirection(d) => write!(f, "unknown session direction byte {d}"),
            Self::DirectionMismatch { expected, found } => {
                write!(f, "expected direction {expected}, found {found}")
            }
            Self::SequenceMismatch { expected, received } => {
                write!(f, "expected sequence {expected}, received {received}")
            }
            Self::SequenceExhausted => f.write_str("sequence number space exhausted"),
            Self::AuthenticationFailed => f.write_str("session message authentication failed"),
        }
    }
}

impl std::error::Error for SecureChannelError {}

/// Handshake role of an endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The side that sends the Init message and completes with Response.
    Initiator,
    /// The side that receives Init and replies with Response.
    Responder,
}

impl Role {
    /// Returns the wire byte for this role (1 = initiator, 2 = responder).
    #[must_use]
    pub const fn wire_byte(self) -> u8 {
        match self {
            Self::Initiator => 1,
            Self::Responder => 2,
        }
    }

    /// Parses a role wire byte.
    #[must_use]
    pub const fn from_wire_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Initiator),
            2 => Some(Self::Responder),
            _ => None,
        }
    }

    /// Returns the opposite role.
    #[must_use]
    pub const fn peer(self) -> Self {
        match self {
            Self::Initiator => Self::Responder,
            Self::Responder => Self::Initiator,
        }
    }

    /// Returns the direction of messages sent by this role.
    #[must_use]
    pub const fn send_direction(self) -> Direction {
        match self {
            Self::Initiator => Direction::InitiatorToResponder,
            Self::Responder => Direction::ResponderToInitiator,
        }
    }

    /// Returns the direction of messages received by this role.
    #[must_use]
    pub const fn receive_direction(self) -> Direction {
        self.peer().send_direction()
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Initiator => "initiator",
            Self::Responder => "responder",
        })
    }
}

/// Direction of a session message, encoded in the header and nonce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Messages sent by the initiator and received by the responder.
    InitiatorToResponder,
    /// Messages sent by the responder and received by the initiator.
    ResponderToInitiator,
}

impl Direction {
    /// Returns the wire byte for this direction (0 = initiator->responder).
    #[must_use]
    pub const fn wire_byte(self) -> u8 {
        match self {
            Self::InitiatorToResponder => 0,
            Self::ResponderToInitiator => 1,
        }
    }

    /// Parses a direction wire byte.
    #[must_use]
    pub const fn from_wire_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::InitiatorToResponder),
            1 => Some(Self::ResponderToInitiator),
            _ => None,
        }
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InitiatorToResponder => "initiator-to-responder",
            Self::ResponderToInitiator => "responder-to-initiator",
        })
    }
}

/// Static Ed25519 identity. The seed is caller-supplied and never logged.
pub struct Identity {
    seed: [u8; KEY_LEN],
    public_key: [u8; KEY_LEN],
}

impl Identity {
    /// Creates an identity from a 32-byte Ed25519 seed and derives its
    /// public key.
    #[must_use]
    pub fn from_seed(seed: [u8; KEY_LEN]) -> Self {
        let public_key = ed25519::public_key(&seed);
        Self { seed, public_key }
    }

    /// Returns the 32-byte Ed25519 public key for this identity.
    #[must_use]
    pub fn public_key(&self) -> [u8; KEY_LEN] {
        self.public_key
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("public_key", &self.public_key)
            .field("seed", &"<redacted>")
            .finish()
    }
}

/// Fixed-size handshake message (Init or Response).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandshakeMessage {
    version: u8,
    role: Role,
    ephemeral_public: [u8; KEY_LEN],
    static_public: [u8; KEY_LEN],
    nonce: [u8; HANDSHAKE_NONCE_LEN],
    signature: [u8; 64],
}

impl HandshakeMessage {
    /// Creates a handshake message with an all-zero signature placeholder.
    fn unsigned(
        role: Role,
        ephemeral_public: [u8; KEY_LEN],
        static_public: [u8; KEY_LEN],
        nonce: [u8; HANDSHAKE_NONCE_LEN],
    ) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            role,
            ephemeral_public,
            static_public,
            nonce,
            signature: [0u8; 64],
        }
    }

    /// Returns the protocol version field.
    #[must_use]
    pub const fn version(&self) -> u8 {
        self.version
    }

    /// Returns the role field.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// Returns the ephemeral X25519 public key.
    #[must_use]
    pub const fn ephemeral_public(&self) -> &[u8; KEY_LEN] {
        &self.ephemeral_public
    }

    /// Returns the static Ed25519 identity public key.
    #[must_use]
    pub const fn static_public(&self) -> &[u8; KEY_LEN] {
        &self.static_public
    }

    /// Returns the handshake nonce.
    #[must_use]
    pub const fn nonce(&self) -> &[u8; HANDSHAKE_NONCE_LEN] {
        &self.nonce
    }

    /// Returns the Ed25519 signature bytes.
    #[must_use]
    pub const fn signature(&self) -> &[u8; 64] {
        &self.signature
    }

    /// Encodes the message into its fixed 162-byte wire format.
    #[must_use]
    pub fn encode(&self) -> [u8; HANDSHAKE_MESSAGE_LEN] {
        let mut out = [0u8; HANDSHAKE_MESSAGE_LEN];
        out[0] = self.version;
        out[1] = self.role.wire_byte();
        out[2..34].copy_from_slice(&self.ephemeral_public);
        out[34..66].copy_from_slice(&self.static_public);
        out[66..98].copy_from_slice(&self.nonce);
        out[98..162].copy_from_slice(&self.signature);
        out
    }

    /// Decodes and validates the fixed-size handshake wire format.
    ///
    /// Rejects any length other than [`HANDSHAKE_MESSAGE_LEN`], unknown
    /// protocol versions, and unknown role bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, SecureChannelError> {
        if bytes.len() != HANDSHAKE_MESSAGE_LEN {
            return Err(SecureChannelError::InvalidHandshakeLength {
                expected: HANDSHAKE_MESSAGE_LEN,
                actual: bytes.len(),
            });
        }
        let version = bytes[0];
        if version != PROTOCOL_VERSION {
            return Err(SecureChannelError::UnsupportedVersion(version));
        }
        let role = Role::from_wire_byte(bytes[1])
            .ok_or(SecureChannelError::InvalidRole(bytes[1]))?;

        let mut ephemeral_public = [0u8; KEY_LEN];
        ephemeral_public.copy_from_slice(&bytes[2..34]);
        let mut static_public = [0u8; KEY_LEN];
        static_public.copy_from_slice(&bytes[34..66]);
        let mut nonce = [0u8; HANDSHAKE_NONCE_LEN];
        nonce.copy_from_slice(&bytes[66..98]);
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&bytes[98..162]);

        Ok(Self {
            version,
            role,
            ephemeral_public,
            static_public,
            nonce,
            signature,
        })
    }
}

/// State held by the initiator between sending Init and receiving Response.
pub struct InitiatorHandshake {
    expected_peer_public: [u8; KEY_LEN],
    local_ephemeral_secret: [u8; KEY_LEN],
    local_ephemeral_public: [u8; KEY_LEN],
    local_static_public: [u8; KEY_LEN],
    local_nonce: [u8; HANDSHAKE_NONCE_LEN],
    sent_message: HandshakeMessage,
}

impl fmt::Debug for InitiatorHandshake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InitiatorHandshake")
            .field("expected_peer_public", &self.expected_peer_public)
            .field("local_static_public", &self.local_static_public)
            .field("local_ephemeral_secret", &"<redacted>")
            .finish()
    }
}

/// Starts a handshake as the initiator.
///
/// The caller must supply fresh random `ephemeral_secret` (32 bytes) and
/// `nonce` (32 bytes). `peer_public` is the expected static Ed25519 public
/// key of the responder. Returns the initiator state and the encoded
/// 162-byte Init message to send to the responder.
pub fn start_handshake(
    identity: &Identity,
    peer_public: [u8; KEY_LEN],
    ephemeral_secret: [u8; KEY_LEN],
    nonce: [u8; HANDSHAKE_NONCE_LEN],
) -> Result<(InitiatorHandshake, [u8; HANDSHAKE_MESSAGE_LEN]), SecureChannelError> {
    let local_static_public = identity.public_key();
    let local_ephemeral_public = x25519::x25519_base(&ephemeral_secret);
    if is_all_zero(&local_ephemeral_public) {
        return Err(SecureChannelError::InvalidEphemeralKey);
    }

    let mut message = HandshakeMessage::unsigned(
        Role::Initiator,
        local_ephemeral_public,
        local_static_public,
        nonce,
    );
    let signing_input = initiator_signing_input(
        message.version,
        &local_ephemeral_public,
        &local_static_public,
        &nonce,
    );
    message.signature = ed25519::sign(&identity.seed, &signing_input);
    let encoded = message.encode();

    let state = InitiatorHandshake {
        expected_peer_public: peer_public,
        local_ephemeral_secret: ephemeral_secret,
        local_ephemeral_public,
        local_static_public,
        local_nonce: nonce,
        sent_message: message,
    };
    Ok((state, encoded))
}

impl InitiatorHandshake {
    /// Returns the Init message this handshake sent.
    #[must_use]
    pub const fn init_message(&self) -> &HandshakeMessage {
        &self.sent_message
    }

    /// Completes the handshake as the initiator from the responder's
    /// encoded Response message.
    ///
    /// Verifies the responder role, expected static identity, version, and
    /// signature over the full transcript; rejects an all-zero X25519
    /// shared secret; derives the session keys and returns a responder-role
    /// session.
    pub fn finish(self, response: &[u8]) -> Result<SecureSession, SecureChannelError> {
        let message = HandshakeMessage::decode(response)?;
        if message.role != Role::Responder {
            return Err(SecureChannelError::UnexpectedRole {
                expected: Role::Responder,
                found: message.role,
            });
        }
        if message.static_public != self.expected_peer_public {
            return Err(SecureChannelError::IdentityMismatch);
        }

        let transcript = build_transcript(
            message.version,
            &self.local_ephemeral_public,
            &message.ephemeral_public,
            &self.local_static_public,
            &message.static_public,
            &self.local_nonce,
            &message.nonce,
        );
        let responder_input = responder_signing_input(&transcript);
        if !ed25519::verify(
            &self.expected_peer_public,
            &responder_input,
            &message.signature,
        ) {
            return Err(SecureChannelError::SignatureVerificationFailed);
        }

        let shared = x25519::x25519(&self.local_ephemeral_secret, &message.ephemeral_public);
        if is_all_zero(&shared) {
            return Err(SecureChannelError::ZeroSharedSecret);
        }

        let transcript_hash = sha256(&transcript);
        let keys = derive_session_keys(&shared, &transcript_hash)?;
        Ok(SecureSession::new(Role::Initiator, keys))
    }
}

/// Processes an encoded Init message as the responder and produces the
/// encoded Response message and a responder-role session.
///
/// `identity` is the responder's static identity; `peer_public` is the
/// expected static Ed25519 public key of the initiator; `ephemeral_secret`
/// (32 bytes) and `nonce` (32 bytes) must be fresh caller-supplied random
/// values.
///
/// Rejects malformed messages, wrong version/role, unexpected peer
/// identity, invalid initiator signature, and all-zero shared secrets.
pub fn respond_handshake(
    identity: &Identity,
    peer_public: [u8; KEY_LEN],
    ephemeral_secret: [u8; KEY_LEN],
    nonce: [u8; HANDSHAKE_NONCE_LEN],
    init: &[u8],
) -> Result<(SecureSession, [u8; HANDSHAKE_MESSAGE_LEN]), SecureChannelError> {
    let init_message = HandshakeMessage::decode(init)?;
    if init_message.role != Role::Initiator {
        return Err(SecureChannelError::UnexpectedRole {
            expected: Role::Initiator,
            found: init_message.role,
        });
    }
    if init_message.static_public != peer_public {
        return Err(SecureChannelError::IdentityMismatch);
    }

    let initiator_input = initiator_signing_input(
        init_message.version,
        &init_message.ephemeral_public,
        &init_message.static_public,
        &init_message.nonce,
    );
    if !ed25519::verify(&peer_public, &initiator_input, &init_message.signature) {
        return Err(SecureChannelError::SignatureVerificationFailed);
    }

    let local_static_public = identity.public_key();
    let local_ephemeral_public = x25519::x25519_base(&ephemeral_secret);
    if is_all_zero(&local_ephemeral_public) {
        return Err(SecureChannelError::InvalidEphemeralKey);
    }

    let transcript = build_transcript(
        init_message.version,
        &init_message.ephemeral_public,
        &local_ephemeral_public,
        &init_message.static_public,
        &local_static_public,
        &init_message.nonce,
        &nonce,
    );

    let shared = x25519::x25519(&ephemeral_secret, &init_message.ephemeral_public);
    if is_all_zero(&shared) {
        return Err(SecureChannelError::ZeroSharedSecret);
    }

    let transcript_hash = sha256(&transcript);
    let keys = derive_session_keys(&shared, &transcript_hash)?;

    let mut response = HandshakeMessage::unsigned(
        Role::Responder,
        local_ephemeral_public,
        local_static_public,
        nonce,
    );
    let responder_input = responder_signing_input(&transcript);
    response.signature = ed25519::sign(&identity.seed, &responder_input);

    Ok((SecureSession::new(Role::Responder, keys), response.encode()))
}

/// Session traffic keys for both directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionKeys {
    /// Key used to protect messages from initiator to responder.
    pub initiator_to_responder: [u8; KEY_LEN],
    /// Key used to protect messages from responder to initiator.
    pub responder_to_initiator: [u8; KEY_LEN],
}

/// Derives both directional session keys with HKDF-SHA-256.
///
/// The X25519 `shared_secret` is the IKM and `transcript_hash` is the HKDF
/// salt. Distinct `info` labels derive the initiator-to-responder and
/// responder-to-initiator keys. Rejects an all-zero shared secret.
pub fn derive_session_keys(
    shared_secret: &[u8; KEY_LEN],
    transcript_hash: &[u8; 32],
) -> Result<SessionKeys, SecureChannelError> {
    if is_all_zero(shared_secret) {
        return Err(SecureChannelError::ZeroSharedSecret);
    }
    let (_, i2r) = hkdf::hkdf_sha256(
        Some(transcript_hash),
        shared_secret,
        KEY_DOMAIN_INITIATOR_TO_RESPONDER,
        KEY_LEN,
    )
    .map_err(|_| SecureChannelError::KeyDerivationFailed)?;
    let (_, r2i) = hkdf::hkdf_sha256(
        Some(transcript_hash),
        shared_secret,
        KEY_DOMAIN_RESPONDER_TO_INITIATOR,
        KEY_LEN,
    )
    .map_err(|_| SecureChannelError::KeyDerivationFailed)?;

    let mut initiator_to_responder = [0u8; KEY_LEN];
    let mut responder_to_initiator = [0u8; KEY_LEN];
    if i2r.len() != KEY_LEN || r2i.len() != KEY_LEN {
        return Err(SecureChannelError::KeyDerivationFailed);
    }
    initiator_to_responder.copy_from_slice(&i2r);
    responder_to_initiator.copy_from_slice(&r2i);
    Ok(SessionKeys {
        initiator_to_responder,
        responder_to_initiator,
    })
}

/// Encrypted, authenticated session state for one endpoint.
///
/// Not `Clone`: cloning would duplicate key material and the sequence
/// counter, allowing catastrophic nonce reuse.
pub struct SecureSession {
    role: Role,
    send_key: [u8; KEY_LEN],
    recv_key: [u8; KEY_LEN],
    send_seq: u64,
    recv_seq: u64,
    send_exhausted: bool,
    recv_exhausted: bool,
}

impl fmt::Debug for SecureSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureSession")
            .field("role", &self.role)
            .field("send_seq", &self.send_seq)
            .field("recv_seq", &self.recv_seq)
            .field("send_key", &"<redacted>")
            .field("recv_key", &"<redacted>")
            .finish()
    }
}

impl SecureSession {
    fn new(role: Role, keys: SessionKeys) -> Self {
        let (send_key, recv_key) = match role {
            Role::Initiator => (
                keys.initiator_to_responder,
                keys.responder_to_initiator,
            ),
            Role::Responder => (
                keys.responder_to_initiator,
                keys.initiator_to_responder,
            ),
        };
        Self {
            role,
            send_key,
            recv_key,
            send_seq: 0,
            recv_seq: 0,
            send_exhausted: false,
            recv_exhausted: false,
        }
    }

    /// Returns this endpoint's handshake role.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// Returns the next sequence number that [`seal`](Self::seal) will use.
    #[must_use]
    pub const fn send_sequence(&self) -> u64 {
        self.send_seq
    }

    /// Returns the next sequence number that [`open`](Self::open) expects.
    #[must_use]
    pub const fn receive_sequence(&self) -> u64 {
        self.recv_seq
    }

    /// Returns the direction this endpoint sends in.
    #[must_use]
    pub const fn send_direction(&self) -> Direction {
        self.role.send_direction()
    }

    /// Returns the direction this endpoint expects to receive.
    #[must_use]
    pub const fn receive_direction(&self) -> Direction {
        self.role.receive_direction()
    }

    /// Seals `plaintext` with optional caller `aad`.
    ///
    /// Returns the wire message `header(9) || ciphertext || tag(16)` and
    /// advances the send sequence number on success. Rejects plaintexts
    /// longer than [`MAX_PLAINTEXT_LEN`]. On error, state is unchanged.
    pub fn seal(
        &mut self,
        plaintext: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, SecureChannelError> {
        if plaintext.len() > MAX_PLAINTEXT_LEN {
            return Err(SecureChannelError::MessageTooLarge {
                max: MAX_PLAINTEXT_LEN,
            });
        }
        if self.send_exhausted {
            return Err(SecureChannelError::SequenceExhausted);
        }

        let seq = self.send_seq;
        let direction = self.send_direction();
        let header = session_header(seq, direction);
        let nonce = session_nonce(seq, direction);
        let aead_aad = build_aead_aad(&header, aad);

        let ciphertext_and_tag =
            XChaCha20Poly1305::encrypt(&self.send_key, &nonce, &aead_aad, plaintext)
                .map_err(map_aead_error)?;

        let mut message = Vec::with_capacity(SESSION_HEADER_LEN + ciphertext_and_tag.len());
        message.extend_from_slice(&header);
        message.extend_from_slice(&ciphertext_and_tag);

        if seq == u64::MAX {
            self.send_exhausted = true;
        } else {
            self.send_seq = seq + 1;
        }
        Ok(message)
    }

    /// Opens and authenticates a session wire message with the given
    /// caller `aad`.
    ///
    /// Validates minimum length, direction byte, and strict sequence order,
    /// then verifies and decrypts with XChaCha20-Poly1305. On any failure
    /// (including authentication failure) no state is advanced and no
    /// plaintext is returned. On success the receive sequence number
    /// advances by one.
    pub fn open(
        &mut self,
        message: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, SecureChannelError> {
        let minimum = SESSION_HEADER_LEN + AEAD_TAG_LEN;
        if message.len() < minimum {
            return Err(SecureChannelError::MessageTooShort { minimum });
        }

        let mut header = [0u8; SESSION_HEADER_LEN];
        header.copy_from_slice(&message[..SESSION_HEADER_LEN]);
        let mut seq_bytes = [0u8; 8];
        seq_bytes.copy_from_slice(&header[..8]);
        let seq = u64::from_be_bytes(seq_bytes);
        let direction_byte = header[8];

        let direction = Direction::from_wire_byte(direction_byte)
            .ok_or(SecureChannelError::UnknownDirection(direction_byte))?;
        let expected_direction = self.receive_direction();
        if direction != expected_direction {
            return Err(SecureChannelError::DirectionMismatch {
                expected: expected_direction,
                found: direction,
            });
        }
        if self.recv_exhausted {
            return Err(SecureChannelError::SequenceExhausted);
        }
        if seq != self.recv_seq {
            return Err(SecureChannelError::SequenceMismatch {
                expected: self.recv_seq,
                received: seq,
            });
        }

        let body = &message[SESSION_HEADER_LEN..];
        let plaintext_len = body.len() - AEAD_TAG_LEN;
        if plaintext_len > MAX_PLAINTEXT_LEN {
            return Err(SecureChannelError::MessageTooLarge {
                max: MAX_PLAINTEXT_LEN,
            });
        }

        let nonce = session_nonce(seq, direction);
        let aead_aad = build_aead_aad(&header, aad);
        let plaintext = XChaCha20Poly1305::decrypt(&self.recv_key, &nonce, &aead_aad, body)
            .map_err(map_aead_error)?;

        if seq == u64::MAX {
            self.recv_exhausted = true;
        } else {
            self.recv_seq = seq + 1;
        }
        Ok(plaintext)
    }
}

/// Builds the 9-byte session header from a sequence number and direction.
///
/// Layout: `sequence.to_be_bytes()` in bytes `0..8`, direction wire byte
/// in byte `8`.
#[must_use]
pub fn session_header(sequence: u64, direction: Direction) -> [u8; SESSION_HEADER_LEN] {
    let mut header = [0u8; SESSION_HEADER_LEN];
    header[..8].copy_from_slice(&sequence.to_be_bytes());
    header[8] = direction.wire_byte();
    header
}

/// Builds the 24-byte XChaCha20-Poly1305 nonce for a sequence/direction.
///
/// Layout: `sequence.to_be_bytes()` in bytes `0..8`, direction wire byte
/// in byte `8`, zero in bytes `9..24`.
#[must_use]
pub fn session_nonce(sequence: u64, direction: Direction) -> [u8; SESSION_NONCE_LEN] {
    let mut nonce = [0u8; SESSION_NONCE_LEN];
    nonce[..8].copy_from_slice(&sequence.to_be_bytes());
    nonce[8] = direction.wire_byte();
    nonce
}

fn is_all_zero(bytes: &[u8]) -> bool {
    let mut acc = 0u8;
    for &b in bytes {
        acc |= b;
    }
    acc == 0
}

fn initiator_signing_input(
    version: u8,
    initiator_ephemeral: &[u8; KEY_LEN],
    initiator_static: &[u8; KEY_LEN],
    initiator_nonce: &[u8; HANDSHAKE_NONCE_LEN],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        SIG_DOMAIN_INITIATOR.len() + 1 + KEY_LEN + KEY_LEN + HANDSHAKE_NONCE_LEN,
    );
    out.extend_from_slice(SIG_DOMAIN_INITIATOR);
    out.push(version);
    out.extend_from_slice(initiator_ephemeral);
    out.extend_from_slice(initiator_static);
    out.extend_from_slice(initiator_nonce);
    out
}

fn build_transcript(
    version: u8,
    initiator_ephemeral: &[u8; KEY_LEN],
    responder_ephemeral: &[u8; KEY_LEN],
    initiator_static: &[u8; KEY_LEN],
    responder_static: &[u8; KEY_LEN],
    initiator_nonce: &[u8; HANDSHAKE_NONCE_LEN],
    responder_nonce: &[u8; HANDSHAKE_NONCE_LEN],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(TRANSCRIPT_DOMAIN.len() + 1 + 6 * KEY_LEN);
    out.extend_from_slice(TRANSCRIPT_DOMAIN);
    out.push(version);
    out.extend_from_slice(initiator_ephemeral);
    out.extend_from_slice(responder_ephemeral);
    out.extend_from_slice(initiator_static);
    out.extend_from_slice(responder_static);
    out.extend_from_slice(initiator_nonce);
    out.extend_from_slice(responder_nonce);
    out
}

fn responder_signing_input(transcript: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(SIG_DOMAIN_RESPONDER.len() + transcript.len());
    out.extend_from_slice(SIG_DOMAIN_RESPONDER);
    out.extend_from_slice(transcript);
    out
}

fn build_aead_aad(header: &[u8; SESSION_HEADER_LEN], caller_aad: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(AEAD_AAD_DOMAIN.len() + SESSION_HEADER_LEN + caller_aad.len());
    out.extend_from_slice(AEAD_AAD_DOMAIN);
    out.extend_from_slice(header);
    out.extend_from_slice(caller_aad);
    out
}

fn map_aead_error(err: AeadError) -> SecureChannelError {
    match err {
        AeadError::AuthenticationFailed => SecureChannelError::AuthenticationFailed,
        AeadError::CiphertextTooShort => SecureChannelError::MessageTooShort {
            minimum: SESSION_HEADER_LEN + AEAD_TAG_LEN,
        },
        AeadError::MessageTooLarge => SecureChannelError::MessageTooLarge {
            max: MAX_PLAINTEXT_LEN,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(start: u8) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = start.wrapping_add(i as u8);
        }
        out
    }

    fn alice_identity() -> Identity {
        Identity::from_seed(pattern(0x10))
    }

    fn bob_identity() -> Identity {
        Identity::from_seed(pattern(0x50))
    }

    fn carol_identity() -> Identity {
        Identity::from_seed(pattern(0x90))
    }

    struct HandshakeFixture {
        alice: SecureSession,
        bob: SecureSession,
        init_bytes: [u8; HANDSHAKE_MESSAGE_LEN],
        response_bytes: [u8; HANDSHAKE_MESSAGE_LEN],
    }

    fn run_handshake() -> HandshakeFixture {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let (initiator, init_bytes) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .expect("start handshake");
        let (responder, response_bytes) = respond_handshake(
            &bob_id,
            alice_id.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .expect("respond handshake");
        let initiator = initiator.finish(&response_bytes).expect("finish handshake");
        HandshakeFixture {
            alice: initiator,
            bob: responder,
            init_bytes,
            response_bytes,
        }
    }

    fn tamper(bytes: &[u8], offset: usize) -> Vec<u8> {
        let mut out = bytes.to_vec();
        out[offset] ^= 0x01;
        out
    }

    // ------------------------------------------------------------------
    // Identity and handshake message format
    // ------------------------------------------------------------------

    #[test]
    fn identity_derives_deterministic_public_key() {
        let id = Identity::from_seed(pattern(0x10));
        let expected = ed25519::public_key(&pattern(0x10));
        assert_eq!(id.public_key(), expected);
        assert!(!is_all_zero(&id.public_key()));
        let again = Identity::from_seed(pattern(0x10));
        assert_eq!(id.public_key(), again.public_key());
        let other = Identity::from_seed(pattern(0x11));
        assert_ne!(id.public_key(), other.public_key());
    }

    #[test]
    fn identity_debug_redacts_seed() {
        let id = alice_identity();
        let debug = format!("{id:?}");
        assert!(debug.contains("redacted"));
        assert!(debug.contains("Identity"));
    }

    #[test]
    fn handshake_message_encode_decode_roundtrip() {
        let fixture = run_handshake();
        let init = HandshakeMessage::decode(&fixture.init_bytes).expect("decode init");
        assert_eq!(init.version(), PROTOCOL_VERSION);
        assert_eq!(init.role(), Role::Initiator);
        assert_eq!(init.encode(), fixture.init_bytes);

        let response = HandshakeMessage::decode(&fixture.response_bytes).expect("decode resp");
        assert_eq!(response.version(), PROTOCOL_VERSION);
        assert_eq!(response.role(), Role::Responder);
        assert_eq!(response.encode(), fixture.response_bytes);
    }

    #[test]
    fn role_and_direction_wire_bytes_are_stable() {
        assert_eq!(Role::Initiator.wire_byte(), 1);
        assert_eq!(Role::Responder.wire_byte(), 2);
        assert_eq!(Role::from_wire_byte(0), None);
        assert_eq!(Role::from_wire_byte(3), None);
        assert_eq!(Role::Initiator.peer(), Role::Responder);
        assert_eq!(Role::Responder.peer(), Role::Initiator);
        assert_eq!(Role::Initiator.send_direction(), Direction::InitiatorToResponder);
        assert_eq!(Role::Initiator.receive_direction(), Direction::ResponderToInitiator);
        assert_eq!(Role::Responder.send_direction(), Direction::ResponderToInitiator);
        assert_eq!(Direction::InitiatorToResponder.wire_byte(), 0);
        assert_eq!(Direction::ResponderToInitiator.wire_byte(), 1);
        assert_eq!(Direction::from_wire_byte(2), None);
    }

    // ------------------------------------------------------------------
    // Handshake success paths and key agreement
    // ------------------------------------------------------------------

    #[test]
    fn full_handshake_both_sides_derive_identical_directional_keys() {
        let fixture = run_handshake();
        assert_eq!(fixture.alice.role(), Role::Initiator);
        assert_eq!(fixture.bob.role(), Role::Responder);
        assert_eq!(fixture.alice.send_key, fixture.bob.recv_key);
        assert_eq!(fixture.alice.recv_key, fixture.bob.send_key);
        assert_ne!(fixture.alice.send_key, fixture.alice.recv_key);
        assert!(!is_all_zero(&fixture.alice.send_key));
        assert!(!is_all_zero(&fixture.alice.recv_key));
        assert_eq!(fixture.alice.send_sequence(), 0);
        assert_eq!(fixture.bob.receive_sequence(), 0);
    }

    #[test]
    fn session_roundtrip_multiple_messages_both_directions() {
        let mut fixture = run_handshake();
        for i in 0u8..16 {
            let from_alice = vec![i; 1 + usize::from(i) * 7];
            let sealed = fixture
                .alice
                .seal(&from_alice, b"alice-aad")
                .expect("alice seal");
            let opened = fixture
                .bob
                .open(&sealed, b"alice-aad")
                .expect("bob open");
            assert_eq!(opened, from_alice);

            let from_bob = vec![i.wrapping_add(100); 3 + usize::from(i)];
            let sealed = fixture
                .bob
                .seal(&from_bob, b"bob-aad")
                .expect("bob seal");
            let opened = fixture
                .alice
                .open(&sealed, b"bob-aad")
                .expect("alice open");
            assert_eq!(opened, from_bob);
        }
        assert_eq!(fixture.alice.send_sequence(), 16);
        assert_eq!(fixture.bob.receive_sequence(), 16);
        assert_eq!(fixture.bob.send_sequence(), 16);
        assert_eq!(fixture.alice.receive_sequence(), 16);
    }

    #[test]
    fn empty_plaintext_and_empty_aad_roundtrip() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(&[], &[]).expect("seal empty");
        assert_eq!(sealed.len(), SESSION_HEADER_LEN + AEAD_TAG_LEN);
        let opened = fixture.bob.open(&sealed, &[]).expect("open empty");
        assert!(opened.is_empty());

        let sealed = fixture.bob.seal(&[], b"aad-only").expect("seal empty aad");
        let opened = fixture.alice.open(&sealed, b"aad-only").expect("open");
        assert!(opened.is_empty());
    }

    #[test]
    fn handshake_is_deterministic_for_same_caller_randomness() {
        let first = run_handshake();
        let second = run_handshake();
        assert_eq!(first.init_bytes, second.init_bytes);
        assert_eq!(first.response_bytes, second.response_bytes);
        assert_eq!(first.alice.send_key, second.alice.send_key);
        assert_eq!(first.alice.recv_key, second.alice.recv_key);
    }

    #[test]
    fn changing_ephemeral_or_nonce_changes_keys_and_messages() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();

        let run = |alice_eph: [u8; 32], bob_nonce: [u8; 32]| {
            let (initiator, init_bytes) =
                start_handshake(&alice_id, bob_id.public_key(), alice_eph, pattern(0xa1)).unwrap();
            let (responder, response_bytes) = respond_handshake(
                &bob_id,
                alice_id.public_key(),
                pattern(0x71),
                bob_nonce,
                &init_bytes,
            )
            .unwrap();
            let initiator = initiator.finish(&response_bytes).unwrap();
            (
                initiator.send_key,
                response_bytes,
                responder.receive_key_check(),
            )
        };

        // Cannot call a test-only helper on SecureSession, compare keys directly.
        let base = run(pattern(0x31), pattern(0xb1));
        let diff_eph = run(pattern(0x32), pattern(0xb1));
        let diff_nonce = run(pattern(0x31), pattern(0xb2));
        assert_ne!(base.0, diff_eph.0);
        assert_ne!(base.0, diff_nonce.0);
        assert_ne!(base.1, diff_eph.1);
        assert_ne!(base.1, diff_nonce.1);
        assert_eq!(base.2, base.0);
    }

    #[test]
    fn direct_key_derivation_is_symmetric_and_domain_separated() {
        let shared = pattern(0x42);
        let transcript_hash = sha256(b"transcript");
        let keys = derive_session_keys(&shared, &transcript_hash).expect("derive");
        assert_ne!(keys.initiator_to_responder, keys.responder_to_initiator);
        let again = derive_session_keys(&shared, &transcript_hash).expect("derive");
        assert_eq!(keys, again);

        let other_hash = sha256(b"other transcript");
        let other = derive_session_keys(&shared, &other_hash).expect("derive");
        assert_ne!(keys.initiator_to_responder, other.initiator_to_responder);
        assert_ne!(keys.responder_to_initiator, other.responder_to_initiator);

        // Manual HKDF with the documented labels matches the helper.
        let (_, expected_i2r) = hkdf::hkdf_sha256(
            Some(&transcript_hash),
            &shared,
            b"alphex-secure-channel/v1/key/initiator-to-responder",
            32,
        )
        .unwrap();
        assert_eq!(&keys.initiator_to_responder[..], &expected_i2r[..]);
    }

    #[test]
    fn derive_session_keys_rejects_zero_shared_secret() {
        let hash = sha256(b"x");
        assert_eq!(
            derive_session_keys(&[0u8; 32], &hash),
            Err(SecureChannelError::ZeroSharedSecret)
        );
    }

    // ------------------------------------------------------------------
    // Handshake authentication failures
    // ------------------------------------------------------------------

    #[test]
    fn responder_rejects_wrong_expected_peer_identity() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let carol_id = carol_identity();
        // Alice thinks she is talking to Bob but Bob expects Carol's key.
        let (_initiator, init_bytes) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let err = respond_handshake(
            &bob_id,
            carol_id.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap_err();
        assert_eq!(err, SecureChannelError::IdentityMismatch);
    }

    #[test]
    fn initiator_rejects_wrong_expected_peer_identity() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let carol_id = carol_identity();
        // Alice expects Carol, but Bob responds with his own identity.
        let (initiator, init_bytes) = start_handshake(
            &alice_id,
            carol_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        // Bob accepts because his expected peer is Alice; response carries Bob's key.
        let (_bob, response_bytes) = respond_handshake(
            &bob_id,
            alice_id.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap();
        let err = initiator.finish(&response_bytes).unwrap_err();
        assert_eq!(err, SecureChannelError::IdentityMismatch);
    }

    #[test]
    fn responder_rejects_tampered_init_signature() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let (_init, init_bytes) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        for offset in [98usize, 120, 161] {
            let tampered = tamper(&init_bytes, offset);
            let err = respond_handshake(
                &bob_id,
                alice_id.public_key(),
                pattern(0x71),
                pattern(0xb1),
                &tampered,
            )
            .unwrap_err();
            assert_eq!(err, SecureChannelError::SignatureVerificationFailed);
        }
    }

    #[test]
    fn initiator_rejects_tampered_response_signature() {
        let fixture = run_handshake();
        for offset in [98usize, 130, 161] {
            let (initiator, init_bytes) = start_handshake(
                &alice_identity(),
                bob_identity().public_key(),
                pattern(0x31),
                pattern(0xa1),
            )
            .unwrap();
            let (_, response_bytes) = respond_handshake(
                &bob_identity(),
                alice_identity().public_key(),
                pattern(0x71),
                pattern(0xb1),
                &init_bytes,
            )
            .unwrap();
            assert_eq!(fixture.response_bytes, response_bytes);
            let tampered = tamper(&response_bytes, offset);
            let err = initiator.finish(&tampered).unwrap_err();
            assert_eq!(err, SecureChannelError::SignatureVerificationFailed);
        }
    }

    #[test]
    fn responder_rejects_tampered_init_ephemeral_key() {
        let (_init, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let tampered = tamper(&init_bytes, 2);
        let err = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &tampered,
        )
        .unwrap_err();
        assert_eq!(err, SecureChannelError::SignatureVerificationFailed);
    }

    #[test]
    fn initiator_rejects_tampered_response_ephemeral_key() {
        let (initiator, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let (_, response_bytes) = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap();
        let tampered = tamper(&response_bytes, 2);
        let err = initiator.finish(&tampered).unwrap_err();
        assert_eq!(err, SecureChannelError::SignatureVerificationFailed);
    }

    #[test]
    fn responder_rejects_tampered_init_nonce() {
        let (_init, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let tampered = tamper(&init_bytes, 66);
        let err = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &tampered,
        )
        .unwrap_err();
        assert_eq!(err, SecureChannelError::SignatureVerificationFailed);
    }

    #[test]
    fn initiator_rejects_tampered_response_nonce() {
        let (initiator, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let (_, response_bytes) = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap();
        let tampered = tamper(&response_bytes, 66);
        let err = initiator.finish(&tampered).unwrap_err();
        assert_eq!(err, SecureChannelError::SignatureVerificationFailed);
    }

    #[test]
    fn responder_rejects_tampered_init_static_identity() {
        let (_init, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let tampered = tamper(&init_bytes, 34);
        let err = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &tampered,
        )
        .unwrap_err();
        assert_eq!(err, SecureChannelError::IdentityMismatch);
    }

    #[test]
    fn initiator_rejects_tampered_response_static_identity() {
        let (initiator, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let (_, response_bytes) = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap();
        let tampered = tamper(&response_bytes, 34);
        let err = initiator.finish(&tampered).unwrap_err();
        assert_eq!(err, SecureChannelError::IdentityMismatch);
    }

    #[test]
    fn responder_rejects_response_role_in_init() {
        let (_init, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let mut tampered = init_bytes;
        tampered[1] = Role::Responder.wire_byte();
        let err = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &tampered,
        )
        .unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::UnexpectedRole {
                expected: Role::Initiator,
                found: Role::Responder,
            }
        );
    }

    #[test]
    fn initiator_rejects_init_role_in_response() {
        let (initiator, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let (_, response_bytes) = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap();
        let mut tampered = response_bytes;
        tampered[1] = Role::Initiator.wire_byte();
        let err = initiator.finish(&tampered).unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::UnexpectedRole {
                expected: Role::Responder,
                found: Role::Initiator,
            }
        );
    }

    #[test]
    fn handshake_rejects_unknown_role_byte() {
        let mut bytes = run_handshake().init_bytes;
        bytes[1] = 3;
        assert_eq!(
            HandshakeMessage::decode(&bytes),
            Err(SecureChannelError::InvalidRole(3))
        );
        bytes[1] = 0;
        assert_eq!(
            HandshakeMessage::decode(&bytes),
            Err(SecureChannelError::InvalidRole(0))
        );
    }

    #[test]
    fn handshake_rejects_wrong_version_init() {
        let (_init, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        for version in [0u8, 2, 255] {
            let mut bytes = init_bytes;
            bytes[0] = version;
            assert_eq!(
                HandshakeMessage::decode(&bytes),
                Err(SecureChannelError::UnsupportedVersion(version))
            );
            let err = respond_handshake(
                &bob_identity(),
                alice_identity().public_key(),
                pattern(0x71),
                pattern(0xb1),
                &bytes,
            )
            .unwrap_err();
            assert_eq!(err, SecureChannelError::UnsupportedVersion(version));
        }
    }

    #[test]
    fn handshake_rejects_wrong_version_response() {
        let (initiator, init_bytes) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let (_, response_bytes) = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_bytes,
        )
        .unwrap();
        let mut bytes = response_bytes;
        bytes[0] = 2;
        assert_eq!(
            initiator.finish(&bytes).unwrap_err(),
            SecureChannelError::UnsupportedVersion(2)
        );
    }

    #[test]
    fn handshake_rejects_truncated_messages_without_panic() {
        let fixture = run_handshake();
        for len in [0usize, 1, 2, 97, 98, 161] {
            let err = HandshakeMessage::decode(&fixture.init_bytes[..len]).unwrap_err();
            assert_eq!(
                err,
                SecureChannelError::InvalidHandshakeLength {
                    expected: HANDSHAKE_MESSAGE_LEN,
                    actual: len,
                }
            );
            let (initiator, _) = start_handshake(
                &alice_identity(),
                bob_identity().public_key(),
                pattern(0x31),
                pattern(0xa1),
            )
            .unwrap();
            assert!(matches!(
                initiator.finish(&fixture.response_bytes[..len]),
                Err(SecureChannelError::InvalidHandshakeLength { .. })
            ));
            assert!(matches!(
                respond_handshake(
                    &bob_identity(),
                    alice_identity().public_key(),
                    pattern(0x71),
                    pattern(0xb1),
                    &fixture.init_bytes[..len],
                ),
                Err(SecureChannelError::InvalidHandshakeLength { .. })
            ));
        }
    }

    #[test]
    fn handshake_rejects_trailing_bytes_without_panic() {
        let fixture = run_handshake();
        let mut longer = fixture.init_bytes.to_vec();
        longer.push(0);
        assert_eq!(
            HandshakeMessage::decode(&longer),
            Err(SecureChannelError::InvalidHandshakeLength {
                expected: HANDSHAKE_MESSAGE_LEN,
                actual: HANDSHAKE_MESSAGE_LEN + 1,
            })
        );
        assert!(matches!(
            respond_handshake(
                &bob_identity(),
                alice_identity().public_key(),
                pattern(0x71),
                pattern(0xb1),
                &longer,
            ),
            Err(SecureChannelError::InvalidHandshakeLength { .. })
        ));
    }

    #[test]
    fn handshake_rejects_oversized_messages_without_panic() {
        let huge = vec![0xabu8; 1024 * 1024];
        assert_eq!(
            HandshakeMessage::decode(&huge),
            Err(SecureChannelError::InvalidHandshakeLength {
                expected: HANDSHAKE_MESSAGE_LEN,
                actual: huge.len(),
            })
        );
        assert!(matches!(
            respond_handshake(
                &bob_identity(),
                alice_identity().public_key(),
                pattern(0x71),
                pattern(0xb1),
                &huge,
            ),
            Err(SecureChannelError::InvalidHandshakeLength { .. })
        ));
        let (initiator, _) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        assert!(matches!(
            initiator.finish(&huge),
            Err(SecureChannelError::InvalidHandshakeLength { .. })
        ));
    }

    #[test]
    fn responder_rejects_small_order_ephemeral_with_valid_signature() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let small_order_points: [[u8; 32]; 5] = [
            [0u8; 32],
            {
                let mut p = [0u8; 32];
                p[0] = 1;
                p
            },
            // 325606250916557431795983626356110631294008115727848805560023387167927233504
            [
                0xe0, 0xeb, 0x7a, 0x7c, 0x3b, 0x41, 0xb8, 0xae, 0x16, 0x56, 0xe3, 0xfa, 0xf1,
                0x9f, 0xc4, 0x6a, 0xda, 0x09, 0x8d, 0xeb, 0x9c, 0x32, 0xb1, 0xfd, 0x86, 0x62,
                0x05, 0x16, 0x5f, 0x49, 0xb8, 0x00,
            ],
            // 39382357235489614581723060781553021112529911719440698176882885853963445705823
            [
                0x5f, 0x9c, 0x95, 0xbc, 0xa3, 0x50, 0x8c, 0x24, 0xb1, 0xd0, 0xb1, 0x55, 0x9c,
                0x83, 0xef, 0x5b, 0x04, 0x44, 0x5c, 0xc4, 0x58, 0x1c, 0x8e, 0x86, 0xd8, 0x22,
                0x4e, 0xdd, 0xd0, 0x9f, 0x11, 0x57,
            ],
            // p - 1 = 2^255 - 20, another low-order point.
            [
                0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
                0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
                0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
            ],
        ];

        for point in small_order_points {
            let mut message = HandshakeMessage::unsigned(
                Role::Initiator,
                point,
                alice_id.public_key(),
                pattern(0xa1),
            );
            let signing_input = initiator_signing_input(
                message.version,
                &message.ephemeral_public,
                &message.static_public,
                &message.nonce,
            );
            message.signature = ed25519::sign(&pattern(0x10), &signing_input);
            let err = respond_handshake(
                &bob_id,
                alice_id.public_key(),
                pattern(0x71),
                pattern(0xb1),
                &message.encode(),
            )
            .unwrap_err();
            assert_eq!(err, SecureChannelError::ZeroSharedSecret);
        }
    }

    #[test]
    fn initiator_rejects_small_order_ephemeral_with_valid_signature() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let small_order = [0u8; 32];
        let (initiator, init_bytes) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let init_message = HandshakeMessage::decode(&init_bytes).unwrap();

        let mut response = HandshakeMessage::unsigned(
            Role::Responder,
            small_order,
            bob_id.public_key(),
            pattern(0xb1),
        );
        let transcript = build_transcript(
            response.version,
            &init_message.ephemeral_public,
            &response.ephemeral_public,
            &init_message.static_public,
            &response.static_public,
            &init_message.nonce,
            &response.nonce,
        );
        let signing_input = responder_signing_input(&transcript);
        response.signature = ed25519::sign(&pattern(0x50), &signing_input);
        let err = initiator.finish(&response.encode()).unwrap_err();
        assert_eq!(err, SecureChannelError::ZeroSharedSecret);
    }

    #[test]
    fn initiator_rejects_response_from_a_different_handshake() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();

        // Honest handshake 1.
        let (initiator_one, init_one) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let (_, response_one) = respond_handshake(
            &bob_id,
            alice_id.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init_one,
        )
        .unwrap();
        // Handshake 2 with a different initiator ephemeral/nonce.
        let (_init_two, init_two) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x32),
            pattern(0xa2),
        )
        .unwrap();
        assert_ne!(init_one, init_two);

        // Response from handshake 1 fails against handshake 2's state.
        let (initiator_two, _) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x32),
            pattern(0xa2),
        )
        .unwrap();
        let err = initiator_two.finish(&response_one).unwrap_err();
        assert_eq!(err, SecureChannelError::SignatureVerificationFailed);

        // And the original response only completes the original handshake.
        assert!(initiator_one.finish(&response_one).is_ok());
    }

    #[test]
    fn initiator_rejects_replayed_response_from_other_peer() {
        let alice_id = alice_identity();
        let bob_id = bob_identity();
        let carol_id = carol_identity();

        // Carol starts a handshake expecting Bob.
        let (carol_initiator, carol_init) = start_handshake(
            &carol_id,
            bob_id.public_key(),
            pattern(0xc1),
            pattern(0xd1),
        )
        .unwrap();
        // Bob responds to Carol.
        let (_, bob_response) = respond_handshake(
            &bob_id,
            carol_id.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &carol_init,
        )
        .unwrap();

        // Alice expects Bob but receives Carol's response; identity is Bob's,
        // yet the transcript signature does not cover Alice's Init.
        let (alice_initiator, _) = start_handshake(
            &alice_id,
            bob_id.public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let err = alice_initiator.finish(&bob_response).unwrap_err();
        assert_eq!(err, SecureChannelError::SignatureVerificationFailed);

        // Carol's own handshake still succeeds with Bob's response.
        assert!(carol_initiator.finish(&bob_response).is_ok());
    }

    // ------------------------------------------------------------------
    // Session wire format and nonce uniqueness
    // ------------------------------------------------------------------

    #[test]
    fn session_header_and_nonce_layout_matches_documentation() {
        let header = session_header(0x0102_0304_0506_0708, Direction::ResponderToInitiator);
        assert_eq!(
            header,
            [1, 2, 3, 4, 5, 6, 7, 8, 1]
        );
        let nonce = session_nonce(0x0102_0304_0506_0708, Direction::InitiatorToResponder);
        let mut expected = [0u8; 24];
        expected[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        expected[8] = 0;
        assert_eq!(nonce, expected);
    }

    #[test]
    fn sealed_message_header_has_monotonic_sequence_and_direction() {
        let mut fixture = run_handshake();
        for expected_seq in 0u64..8 {
            let sealed = fixture.alice.seal(b"payload", b"").unwrap();
            assert_eq!(&sealed[..8], &expected_seq.to_be_bytes());
            assert_eq!(sealed[8], Direction::InitiatorToResponder.wire_byte());
            assert_eq!(sealed.len(), SESSION_HEADER_LEN + 7 + AEAD_TAG_LEN);

            let sealed_bob = fixture.bob.seal(b"payload", b"").unwrap();
            assert_eq!(&sealed_bob[..8], &expected_seq.to_be_bytes());
            assert_eq!(sealed_bob[8], Direction::ResponderToInitiator.wire_byte());
        }
    }

    #[test]
    fn nonces_are_unique_across_messages_and_directions() {
        let mut fixture = run_handshake();
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..32 {
            let sealed = fixture.alice.seal(b"x", b"").unwrap();
            let mut seq_bytes = [0u8; 8];
            seq_bytes.copy_from_slice(&sealed[..8]);
            let seq = u64::from_be_bytes(seq_bytes);
            let direction = Direction::from_wire_byte(sealed[8]).unwrap();
            let nonce = session_nonce(seq, direction);
            assert!(seen.insert(nonce), "duplicate nonce generated");
            let sealed_bob = fixture.bob.seal(b"y", b"").unwrap();
            let mut seq_bytes = [0u8; 8];
            seq_bytes.copy_from_slice(&sealed_bob[..8]);
            let seq = u64::from_be_bytes(seq_bytes);
            let direction = Direction::from_wire_byte(sealed_bob[8]).unwrap();
            let nonce_bob = session_nonce(seq, direction);
            assert!(seen.insert(nonce_bob), "duplicate nonce generated");
        }
        assert_eq!(seen.len(), 64);
    }

    // ------------------------------------------------------------------
    // Session replay, ordering, direction, and authentication failures
    // ------------------------------------------------------------------

    #[test]
    fn replayed_message_is_rejected() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(b"once", b"").unwrap();
        assert_eq!(fixture.bob.open(&sealed, b"").unwrap(), b"once");
        let err = fixture.bob.open(&sealed, b"").unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::SequenceMismatch {
                expected: 1,
                received: 0,
            }
        );
    }

    #[test]
    fn reordered_messages_are_rejected() {
        let mut fixture = run_handshake();
        let first = fixture.alice.seal(b"first", b"").unwrap();
        let second = fixture.alice.seal(b"second", b"").unwrap();
        let err = fixture.bob.open(&second, b"").unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::SequenceMismatch {
                expected: 0,
                received: 1,
            }
        );
        // After the failed out-of-order open, the first message still opens.
        assert_eq!(fixture.bob.open(&first, b"").unwrap(), b"first");
        assert_eq!(fixture.bob.open(&second, b"").unwrap(), b"second");
    }

    #[test]
    fn skipped_sequence_number_is_rejected() {
        let mut fixture = run_handshake();
        let first = fixture.alice.seal(b"first", b"").unwrap();
        let _skipped = fixture.alice.seal(b"skipped", b"").unwrap();
        let third = fixture.alice.seal(b"third", b"").unwrap();
        assert!(fixture.bob.open(&first, b"").is_ok());
        let err = fixture.bob.open(&third, b"").unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::SequenceMismatch {
                expected: 1,
                received: 2,
            }
        );
    }

    #[test]
    fn wrong_direction_message_is_rejected() {
        let mut fixture = run_handshake();
        let alice_outgoing = fixture.alice.seal(b"from alice", b"").unwrap();
        // Alice receives only responder->initiator messages.
        let err = fixture.alice.open(&alice_outgoing, b"").unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::DirectionMismatch {
                expected: Direction::ResponderToInitiator,
                found: Direction::InitiatorToResponder,
            }
        );
        assert_eq!(fixture.alice.receive_sequence(), 0);

        let bob_outgoing = fixture.bob.seal(b"from bob", b"").unwrap();
        let err = fixture.bob.open(&bob_outgoing, b"").unwrap_err();
        assert_eq!(
            err,
            SecureChannelError::DirectionMismatch {
                expected: Direction::InitiatorToResponder,
                found: Direction::ResponderToInitiator,
            }
        );
    }

    #[test]
    fn unknown_direction_byte_is_rejected() {
        let mut fixture = run_handshake();
        for byte in [2u8, 3, 127, 255] {
            let mut sealed = fixture.alice.seal(b"payload", b"").unwrap();
            sealed[8] = byte;
            let err = fixture.bob.open(&sealed, b"").unwrap_err();
            assert_eq!(err, SecureChannelError::UnknownDirection(byte));
        }
        assert_eq!(fixture.bob.receive_sequence(), 0);
    }

    #[test]
    fn message_from_a_different_session_is_rejected() {
        let mut first = run_handshake();
        // Second session with different caller randomness, so it has
        // different keys but the same sequence/direction numbering.
        let (second_initiator, second_init) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x32),
            pattern(0xa2),
        )
        .unwrap();
        let (mut second_bob, second_response) = respond_handshake(
            &bob_identity(),
            alice_identity().public_key(),
            pattern(0x72),
            pattern(0xb2),
            &second_init,
        )
        .unwrap();
        let second_alice = second_initiator.finish(&second_response).unwrap();
        assert_ne!(first.alice.send_key, second_alice.send_key);

        let sealed = first.alice.seal(b"secret", b"").unwrap();
        let err = second_bob.open(&sealed, b"").unwrap_err();
        assert_eq!(err, SecureChannelError::AuthenticationFailed);
        assert_eq!(second_bob.receive_sequence(), 0);
    }

    #[test]
    fn tampered_ciphertext_is_rejected_without_state_change() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(b"hello world", b"aad").unwrap();
        let tampered = tamper(&sealed, SESSION_HEADER_LEN + 2);
        assert_eq!(
            fixture.bob.open(&tampered, b"aad").unwrap_err(),
            SecureChannelError::AuthenticationFailed
        );
        assert_eq!(fixture.bob.receive_sequence(), 0);
        assert_eq!(fixture.bob.open(&sealed, b"aad").unwrap(), b"hello world");
        assert_eq!(fixture.bob.receive_sequence(), 1);
    }

    #[test]
    fn tampered_tag_is_rejected_without_state_change() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(b"tagged", b"").unwrap();
        for offset in [sealed.len() - 1, sealed.len() - 16] {
            let tampered = tamper(&sealed, offset);
            assert_eq!(
                fixture.bob.open(&tampered, b"").unwrap_err(),
                SecureChannelError::AuthenticationFailed
            );
            assert_eq!(fixture.bob.receive_sequence(), 0);
        }
        assert_eq!(fixture.bob.open(&sealed, b"").unwrap(), b"tagged");
    }

    #[test]
    fn tampered_or_mismatched_aad_is_rejected_without_state_change() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(b"bound to aad", b"context-a").unwrap();
        assert_eq!(
            fixture.bob.open(&sealed, b"context-b").unwrap_err(),
            SecureChannelError::AuthenticationFailed
        );
        assert_eq!(
            fixture.bob.open(&sealed, b"").unwrap_err(),
            SecureChannelError::AuthenticationFailed
        );
        assert_eq!(
            fixture
                .bob
                .open(&sealed, b"context-a-extra")
                .unwrap_err(),
            SecureChannelError::AuthenticationFailed
        );
        assert_eq!(fixture.bob.receive_sequence(), 0);
        assert_eq!(fixture.bob.open(&sealed, b"context-a").unwrap(), b"bound to aad");
    }

    #[test]
    fn tampered_ciphertext_does_not_advance_send_state_either() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(b"one", b"").unwrap();
        let mut tampered = sealed.clone();
        tampered[SESSION_HEADER_LEN] ^= 0xff;
        assert_eq!(
            fixture.bob.open(&tampered, b"").unwrap_err(),
            SecureChannelError::AuthenticationFailed
        );
        // Bob's receive state is untouched, and Alice's send state is
        // unaffected by Bob's failure; the next message has sequence 1.
        let next = fixture.alice.seal(b"two", b"").unwrap();
        assert_eq!(&next[..8], &1u64.to_be_bytes());
        assert_eq!(fixture.bob.open(&sealed, b"").unwrap(), b"one");
        assert_eq!(fixture.bob.open(&next, b"").unwrap(), b"two");
    }

    #[test]
    fn failed_open_of_all_rejectable_kinds_never_advances_state() {
        let mut fixture = run_handshake();
        let sealed = fixture.alice.seal(b"valid", b"").unwrap();

        // Too short.
        for len in 0..(SESSION_HEADER_LEN + AEAD_TAG_LEN) {
            let err = fixture.bob.open(&sealed[..len], b"").unwrap_err();
            assert_eq!(
                err,
                SecureChannelError::MessageTooShort {
                    minimum: SESSION_HEADER_LEN + AEAD_TAG_LEN,
                }
            );
        }
        // Sequence mismatch.
        let mut wrong_seq = sealed.clone();
        wrong_seq[..8].copy_from_slice(&7u64.to_be_bytes());
        assert!(matches!(
            fixture.bob.open(&wrong_seq, b""),
            Err(SecureChannelError::SequenceMismatch { .. })
        ));
        // Direction mismatch.
        let mut wrong_dir = sealed.clone();
        wrong_dir[8] = Direction::ResponderToInitiator.wire_byte();
        assert!(matches!(
            fixture.bob.open(&wrong_dir, b""),
            Err(SecureChannelError::DirectionMismatch { .. })
        ));
        // Authentication failure.
        let mut bad_tag = sealed.clone();
        let last = bad_tag.len() - 1;
        bad_tag[last] ^= 0x80;
        assert_eq!(
            fixture.bob.open(&bad_tag, b"").unwrap_err(),
            SecureChannelError::AuthenticationFailed
        );
        // State is still at zero and the original message opens.
        assert_eq!(fixture.bob.receive_sequence(), 0);
        assert_eq!(fixture.bob.open(&sealed, b"").unwrap(), b"valid");
        assert_eq!(fixture.bob.receive_sequence(), 1);
    }

    // ------------------------------------------------------------------
    // Size limits and sequence exhaustion handling
    // ------------------------------------------------------------------

    #[test]
    fn seal_rejects_oversized_plaintext_without_advancing_state() {
        let mut fixture = run_handshake();
        let too_big = vec![0u8; MAX_PLAINTEXT_LEN + 1];
        assert_eq!(
            fixture.alice.seal(&too_big, b"").unwrap_err(),
            SecureChannelError::MessageTooLarge {
                max: MAX_PLAINTEXT_LEN,
            }
        );
        assert_eq!(fixture.alice.send_sequence(), 0);
        let sealed = fixture.alice.seal(b"small", b"").unwrap();
        assert_eq!(&sealed[..8], &0u64.to_be_bytes());
        assert_eq!(fixture.bob.open(&sealed, b"").unwrap(), b"small");
    }

    #[test]
    fn open_rejects_oversized_ciphertext_message() {
        let mut fixture = run_handshake();
        let mut huge = vec![0u8; MAX_SESSION_MESSAGE_BYTES + 1];
        huge[8] = Direction::InitiatorToResponder.wire_byte();
        // Sequence 0 matches; the size check fires before any decryption.
        assert_eq!(
            fixture.bob.open(&huge, b"").unwrap_err(),
            SecureChannelError::MessageTooLarge {
                max: MAX_PLAINTEXT_LEN,
            }
        );
        assert_eq!(fixture.bob.receive_sequence(), 0);
    }

    #[test]
    fn maximum_plaintext_length_is_64_mib() {
        assert_eq!(MAX_PLAINTEXT_LEN, 64 * 1024 * 1024);
        assert_eq!(
            MAX_SESSION_MESSAGE_BYTES,
            SESSION_HEADER_LEN + MAX_PLAINTEXT_LEN + AEAD_TAG_LEN
        );
    }

    #[test]
    fn errors_implement_display_and_error() {
        fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
        assert_error::<SecureChannelError>();

        let samples = [
            SecureChannelError::UnsupportedVersion(9),
            SecureChannelError::InvalidRole(7),
            SecureChannelError::UnexpectedRole {
                expected: Role::Initiator,
                found: Role::Responder,
            },
            SecureChannelError::InvalidHandshakeLength {
                expected: HANDSHAKE_MESSAGE_LEN,
                actual: 3,
            },
            SecureChannelError::IdentityMismatch,
            SecureChannelError::SignatureVerificationFailed,
            SecureChannelError::InvalidEphemeralKey,
            SecureChannelError::ZeroSharedSecret,
            SecureChannelError::KeyDerivationFailed,
            SecureChannelError::MessageTooLarge {
                max: MAX_PLAINTEXT_LEN,
            },
            SecureChannelError::MessageTooShort { minimum: 25 },
            SecureChannelError::UnknownDirection(5),
            SecureChannelError::DirectionMismatch {
                expected: Direction::InitiatorToResponder,
                found: Direction::ResponderToInitiator,
            },
            SecureChannelError::SequenceMismatch {
                expected: 1,
                received: 0,
            },
            SecureChannelError::SequenceExhausted,
            SecureChannelError::AuthenticationFailed,
        ];
        for err in samples {
            assert!(!err.to_string().is_empty());
            assert!(!format!("{err:?}").is_empty());
        }
    }

    #[test]
    fn debug_for_session_and_handshake_redacts_secrets() {
        let fixture = run_handshake();
        let session_debug = format!("{:?}", fixture.alice);
        assert!(session_debug.contains("redacted"));
        assert!(!session_debug.contains("send_key: ["));
        let (initiator, _) = start_handshake(
            &alice_identity(),
            bob_identity().public_key(),
            pattern(0x31),
            pattern(0xa1),
        )
        .unwrap();
        let handshake_debug = format!("{initiator:?}");
        assert!(handshake_debug.contains("redacted"));
        assert!(handshake_debug.contains("InitiatorHandshake"));
    }

    // Test-only helper used by one key-agreement test above.
    impl SecureSession {
        fn receive_key_check(&self) -> [u8; KEY_LEN] {
            self.recv_key
        }
    }
}
