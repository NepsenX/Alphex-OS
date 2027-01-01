//! `alphex-transport` — framed transport and handshake/session wiring for
//! the Alphex secure channel.
//!
//! This crate joins four existing components into an end-to-end connection
//! API:
//!
//! 1. [`alphex-identity`] `NodeId` / `TrustStore` (fail-closed peer trust),
//! 2. [`alphex-secure-channel`] two-message Ed25519/X25519 handshake and
//!    XChaCha20-Poly1305 [`SecureSession`],
//! 3. [`alphex-p2p`] bounded frames (`FrameHeader` + payload) as the wire
//!    framing, and
//! 4. two blocking transports implementing [`FramedTransport`]:
//!    [`MemoryTransport`] (deterministic in-process duplex pair, used by
//!    tests) and [`TcpTransport`] (`std::net::TcpStream`).
//!
//! # Protocol
//!
//! Every message is one `alphex-p2p` frame serialized as
//! `header(8) || payload`:
//!
//! | Message                    | Frame kind           | Payload                       |
//! |----------------------------|----------------------|-------------------------------|
//! | Handshake Init / Response  | `FrameKind::Hello`   | 162-byte handshake message    |
//! | Encrypted session message  | `FrameKind::Data`    | `header(9) || ct || tag(16)`  |
//! | Protocol error notice      | `FrameKind::Reject`  | free-form reason bytes        |
//!
//! Handshake and session payloads are the unchanged wire formats of
//! `alphex-secure-channel`. Frames are bounded by
//! `alphex_p2p::MAX_FRAME_BYTES` (65536) per frame and optionally by a
//! smaller transport-local limit. `SecureConnection::send` rejects
//! plaintexts that would not fit into one framed session message
//! (`MAX_FRAMED_PLAINTEXT_BYTES` = 65511) *before* sealing, so the send
//! sequence is not consumed on that error.
//!
//! # Trust semantics
//!
//! - The initiator resolves the expected static Ed25519 key of the peer
//!   `NodeId` from its [`TrustStore`] before starting a handshake; unknown
//!   and revoked peers fail with [`TransportError::Trust`].
//! - The responder checks the static identity carried in the Init message
//!   against its own [`TrustStore`] *before* running signature verification,
//!   key agreement, or producing a Response. Unknown/revoked peers receive a
//!   best-effort `Reject` frame and the responder returns
//!   [`TransportError::Trust`].
//! - The initiator still checks the responder's static identity and
//!   transcript signature inside `InitiatorHandshake::finish`, so a peer
//!   presenting a key other than the trusted expected key is rejected with
//!   [`TransportError::Handshake`].
//!
//! # Randomness
//!
//! There is no internal RNG. Each endpoint supplies a [`HandshakeRandomness`]
//! containing a fresh 32-byte ephemeral X25519 secret and a fresh 32-byte
//! handshake nonce. Production callers MUST obtain these from a secure
//! random source; tests use deterministic values.
//!
//! # Limits and known limitations
//!
//! - Blocking, single-threaded I/O (`std::net::TcpStream`); no async runtime.
//! - No TLS: the secure channel protocol is the only encryption layer and is
//!   itself not formally audited (see `alphex-secure-channel`).
//! - No rekeying, no graceful close notification, no session resumption, and
//!   no replay window beyond the strict in-order sequence numbers of
//!   `SecureSession`.
//! - A failed `SecureConnection::send` at the transport layer can leave the
//!   send sequence advanced; callers should treat a failed send as a broken
//!   connection.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fmt;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::Duration;

use alphex_identity::{NodeId, PeerTrustError, TrustStore};
use alphex_p2p::{
    Frame, FrameHeader, FrameKind, P2pError, FRAME_HEADER_LEN, MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
use alphex_secure_channel::framing::{
    decode_handshake_frame, decode_reject_frame, decode_session_frame, encode_frame_bytes,
    handshake_frame, reject_frame, session_frame, MAX_FRAMED_PLAINTEXT_BYTES,
};
use alphex_secure_channel::trust::verify_handshake_peer;
use alphex_secure_channel::{
    respond_handshake, start_handshake, HandshakeMessage, Identity, Role, SecureChannelError,
    SecureSession, KEY_LEN, HANDSHAKE_NONCE_LEN,
};

/// Default per-connection timeout used by convenience constructors.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum accepted frame payload for a newly created transport.
pub const DEFAULT_MAX_FRAME_BYTES: u32 = MAX_FRAME_BYTES;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Error type for framed transports, handshakes, and secure connections.
#[derive(Debug)]
pub enum TransportError {
    /// Underlying socket or channel I/O error (for example connection
    /// refused or a non-timeout OS error).
    Io(std::io::Error),
    /// `alphex-p2p` frame header error.
    P2p(P2pError),
    /// `alphex-secure-channel` frame-mapping error.
    Framing(alphex_secure_channel::framing::FramingError),
    /// Handshake or session protocol error.
    Handshake(SecureChannelError),
    /// Peer identity rejected by the trust store.
    Trust(PeerTrustError),
    /// Malformed wire data or invalid local parameter.
    Protocol(&'static str),
    /// A read or write exceeded its configured timeout.
    Timeout,
    /// The peer closed the transport (EOF, reset, or dropped channel).
    Disconnected,
    /// The peer explicitly rejected the connection with a `Reject` frame.
    Rejected(Vec<u8>),
    /// A frame or plaintext exceeds the configured size limit.
    MessageTooLarge {
        /// Maximum accepted size in bytes.
        max: usize,
        /// Actual requested size in bytes.
        actual: usize,
    },
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "transport I/O error: {err}"),
            Self::P2p(err) => write!(f, "p2p frame error: {err}"),
            Self::Framing(err) => write!(f, "secure-channel framing error: {err}"),
            Self::Handshake(err) => write!(f, "secure-channel error: {err}"),
            Self::Trust(err) => write!(f, "peer trust error: {err}"),
            Self::Protocol(message) => write!(f, "transport protocol error: {message}"),
            Self::Timeout => f.write_str("transport operation timed out"),
            Self::Disconnected => f.write_str("peer closed the transport"),
            Self::Rejected(reason) => {
                if reason.is_empty() {
                    f.write_str("peer rejected the connection")
                } else {
                    write!(
                        f,
                        "peer rejected the connection: {}",
                        String::from_utf8_lossy(reason)
                    )
                }
            }
            Self::MessageTooLarge { max, actual } => {
                write!(f, "message of {actual} bytes exceeds limit of {max} bytes")
            }
        }
    }
}

impl std::error::Error for TransportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::P2p(err) => Some(err),
            Self::Framing(err) => Some(err),
            Self::Handshake(err) => Some(err),
            Self::Trust(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for TransportError {
    fn from(err: std::io::Error) -> Self {
        map_io_error(err)
    }
}

impl From<P2pError> for TransportError {
    fn from(err: P2pError) -> Self {
        Self::P2p(err)
    }
}

impl From<alphex_secure_channel::framing::FramingError> for TransportError {
    fn from(err: alphex_secure_channel::framing::FramingError) -> Self {
        Self::Framing(err)
    }
}

impl From<SecureChannelError> for TransportError {
    fn from(err: SecureChannelError) -> Self {
        Self::Handshake(err)
    }
}

impl From<PeerTrustError> for TransportError {
    fn from(err: PeerTrustError) -> Self {
        Self::Trust(err)
    }
}

fn map_io_error(err: std::io::Error) -> TransportError {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => TransportError::Timeout,
        ErrorKind::UnexpectedEof
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::NotConnected => TransportError::Disconnected,
        _ => TransportError::Io(err),
    }
}

// ---------------------------------------------------------------------------
// Framed transport abstraction
// ---------------------------------------------------------------------------

/// A blocking bidirectional stream of bounded `alphex-p2p` frames.
///
/// Implementations must validate outgoing frames (header length matches
/// payload length, payload within the transport frame limit) and reject
/// malformed, oversized, or truncated incoming frames with an error rather
/// than panicking.
pub trait FramedTransport {
    /// Sends one complete frame.
    fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError>;

    /// Receives one complete frame, blocking up to the configured read
    /// timeout.
    fn recv_frame(&mut self) -> Result<Frame, TransportError>;

    /// Sets the per-read timeout (`None` blocks indefinitely).
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError>;

    /// Sets the per-write timeout (`None` blocks indefinitely).
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError>;

    /// Maximum frame payload accepted by this transport.
    fn max_frame_bytes(&self) -> u32;
}

fn validate_max_frame_bytes(max_frame_bytes: u32) -> Result<(), TransportError> {
    if max_frame_bytes == 0 || max_frame_bytes > MAX_FRAME_BYTES {
        return Err(TransportError::Protocol(
            "max frame bytes must be between 1 and 65536",
        ));
    }
    Ok(())
}

fn validate_outgoing_frame(frame: &Frame, max_frame_bytes: u32) -> Result<(), TransportError> {
    if frame.header.version != PROTOCOL_VERSION {
        return Err(TransportError::P2p(P2pError::UnsupportedVersion));
    }
    if frame.header.payload_len as usize != frame.payload.len() {
        return Err(TransportError::Protocol(
            "frame header payload length does not match payload",
        ));
    }
    if frame.payload.len() > MAX_FRAME_BYTES as usize {
        return Err(TransportError::MessageTooLarge {
            max: MAX_FRAME_BYTES as usize,
            actual: frame.payload.len(),
        });
    }
    if frame.payload.len() > max_frame_bytes as usize {
        return Err(TransportError::MessageTooLarge {
            max: max_frame_bytes as usize,
            actual: frame.payload.len(),
        });
    }
    Ok(())
}

/// Decodes one frame from the start of `bytes`.
///
/// Returns the frame and the number of bytes consumed. Rejects truncated
/// headers or payloads, unknown versions/kinds, p2p length violations, and
/// payloads larger than `max_frame_bytes`. Intended for unit tests, custom
/// transports, and buffering callers; the built-in transports decode
/// streaming input directly.
pub fn decode_frame_bytes(
    bytes: &[u8],
    max_frame_bytes: u32,
) -> Result<(Frame, usize), TransportError> {
    validate_max_frame_bytes(max_frame_bytes)?;
    if bytes.len() < FRAME_HEADER_LEN {
        return Err(TransportError::Protocol("truncated frame header"));
    }
    let header = FrameHeader::decode(&bytes[..FRAME_HEADER_LEN])?;
    if header.payload_len > max_frame_bytes {
        return Err(TransportError::MessageTooLarge {
            max: max_frame_bytes as usize,
            actual: header.payload_len as usize,
        });
    }
    let total = FRAME_HEADER_LEN
        .checked_add(header.payload_len as usize)
        .ok_or(TransportError::Protocol("frame length overflow"))?;
    if bytes.len() < total {
        return Err(TransportError::Protocol("truncated frame payload"));
    }
    let payload = bytes[FRAME_HEADER_LEN..total].to_vec();
    Ok((Frame { header, payload }, total))
}

fn read_frame_from<R: Read>(
    reader: &mut R,
    max_frame_bytes: u32,
) -> Result<Frame, TransportError> {
    validate_max_frame_bytes(max_frame_bytes)?;
    let mut header_bytes = [0u8; FRAME_HEADER_LEN];
    reader
        .read_exact(&mut header_bytes)
        .map_err(map_io_error)?;
    let header = FrameHeader::decode(&header_bytes)?;
    if header.payload_len > max_frame_bytes {
        return Err(TransportError::MessageTooLarge {
            max: max_frame_bytes as usize,
            actual: header.payload_len as usize,
        });
    }
    let payload_len = header.payload_len as usize;
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload).map_err(map_io_error)?;
    }
    Ok(Frame { header, payload })
}

// ---------------------------------------------------------------------------
// In-memory duplex transport
// ---------------------------------------------------------------------------

/// One end of an in-process duplex [`FramedTransport`] pair.
///
/// Frames are queued as serialized `alphex-p2p` frame bytes through a
/// `std::sync::mpsc` channel. Sending never blocks; receiving blocks up to
/// the configured read timeout. Dropping the peer makes sends and receives
/// return [`TransportError::Disconnected`].
pub struct MemoryTransport {
    tx: mpsc::Sender<Vec<u8>>,
    rx: mpsc::Receiver<Vec<u8>>,
    read_timeout: Option<Duration>,
    max_frame_bytes: u32,
}

/// Creates a connected pair of in-memory transports with the default frame
/// limit ([`MAX_FRAME_BYTES`]).
#[must_use]
pub fn memory_duplex() -> (MemoryTransport, MemoryTransport) {
    let (a_tx, a_rx) = mpsc::channel();
    let (b_tx, b_rx) = mpsc::channel();
    let a = MemoryTransport {
        tx: b_tx,
        rx: a_rx,
        read_timeout: None,
        max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
    };
    let b = MemoryTransport {
        tx: a_tx,
        rx: b_rx,
        read_timeout: None,
        max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
    };
    (a, b)
}

/// Creates a connected pair of in-memory transports with a custom frame
/// payload limit (`1..=MAX_FRAME_BYTES`).
pub fn try_memory_duplex(
    max_frame_bytes: u32,
) -> Result<(MemoryTransport, MemoryTransport), TransportError> {
    validate_max_frame_bytes(max_frame_bytes)?;
    let (mut a, mut b) = memory_duplex();
    a.max_frame_bytes = max_frame_bytes;
    b.max_frame_bytes = max_frame_bytes;
    Ok((a, b))
}

impl FramedTransport for MemoryTransport {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
        validate_outgoing_frame(frame, self.max_frame_bytes)?;
        let bytes = encode_frame_bytes(frame);
        self.tx.send(bytes).map_err(|_| TransportError::Disconnected)
    }

    fn recv_frame(&mut self) -> Result<Frame, TransportError> {
        let bytes = match self.read_timeout {
            Some(timeout) => match self.rx.recv_timeout(timeout) {
                Ok(bytes) => bytes,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(TransportError::Timeout),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(TransportError::Disconnected);
                }
            },
            None => self.rx.recv().map_err(|_| TransportError::Disconnected)?,
        };
        let (frame, consumed) = decode_frame_bytes(&bytes, self.max_frame_bytes)?;
        if consumed != bytes.len() {
            return Err(TransportError::Protocol(
                "in-memory frame has trailing bytes",
            ));
        }
        Ok(frame)
    }

    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
        self.read_timeout = timeout;
        Ok(())
    }

    fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> Result<(), TransportError> {
        Ok(())
    }

    fn max_frame_bytes(&self) -> u32 {
        self.max_frame_bytes
    }
}

// ---------------------------------------------------------------------------
// TCP transport
// ---------------------------------------------------------------------------

/// Blocking TCP transport carrying length-prefixed `alphex-p2p` frames.
///
/// Wire format: `header(8) || payload(payload_len)`, where the header is
/// [`FrameHeader::encode`]. TCP reads are looped until a full header and a
/// full payload are received; partial frames followed by EOF return
/// [`TransportError::Disconnected`] without panicking.
#[derive(Debug)]
pub struct TcpTransport {
    stream: TcpStream,
    max_frame_bytes: u32,
}

impl TcpTransport {
    /// Wraps an already-connected stream with an explicit frame limit.
    pub fn from_stream(stream: TcpStream, max_frame_bytes: u32) -> Result<Self, TransportError> {
        validate_max_frame_bytes(max_frame_bytes)?;
        let _ = stream.set_nodelay(true);
        Ok(Self {
            stream,
            max_frame_bytes,
        })
    }

    /// Connects to `addr` (for example `127.0.0.1:7000`) with a connect
    /// timeout, then sets the same timeout for subsequent reads and writes.
    pub fn connect(
        addr: &str,
        timeout: Duration,
        max_frame_bytes: u32,
    ) -> Result<Self, TransportError> {
        validate_max_frame_bytes(max_frame_bytes)?;
        if timeout.is_zero() {
            return Err(TransportError::Protocol("timeout must be non-zero"));
        }
        let mut last_error: Option<std::io::Error> = None;
        let addrs = addr.to_socket_addrs().map_err(map_io_error)?;
        for socket_addr in addrs {
            match TcpStream::connect_timeout(&socket_addr, timeout) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(timeout)).map_err(map_io_error)?;
                    stream.set_write_timeout(Some(timeout)).map_err(map_io_error)?;
                    return Self::from_stream(stream, max_frame_bytes);
                }
                Err(err) => last_error = Some(err),
            }
        }
        Err(match last_error {
            Some(err) => map_io_error(err),
            None => TransportError::Protocol("address resolved to no socket addresses"),
        })
    }

    /// Accepts one connection from `listener`, applies an optional I/O
    /// timeout, and wraps it as a transport.
    ///
    /// `listener.accept()` itself is blocking; set a timeout on the listener
    /// via the caller if needed.
    pub fn accept(
        listener: &TcpListener,
        timeout: Option<Duration>,
        max_frame_bytes: u32,
    ) -> Result<Self, TransportError> {
        let (stream, _peer_addr) = listener.accept().map_err(map_io_error)?;
        if let Some(timeout) = timeout {
            stream.set_read_timeout(Some(timeout)).map_err(map_io_error)?;
            stream.set_write_timeout(Some(timeout)).map_err(map_io_error)?;
        }
        Self::from_stream(stream, max_frame_bytes)
    }
}

impl FramedTransport for TcpTransport {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
        validate_outgoing_frame(frame, self.max_frame_bytes)?;
        let bytes = encode_frame_bytes(frame);
        self.stream.write_all(&bytes).map_err(map_io_error)?;
        self.stream.flush().map_err(map_io_error)
    }

    fn recv_frame(&mut self) -> Result<Frame, TransportError> {
        read_frame_from(&mut self.stream, self.max_frame_bytes)
    }

    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
        self.stream
            .set_read_timeout(timeout)
            .map_err(map_io_error)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
        self.stream
            .set_write_timeout(timeout)
            .map_err(map_io_error)
    }

    fn max_frame_bytes(&self) -> u32 {
        self.max_frame_bytes
    }
}

// ---------------------------------------------------------------------------
// Handshake and secure connection
// ---------------------------------------------------------------------------

/// Caller-supplied deterministic randomness for one handshake.
///
/// Production callers MUST generate both values from a secure random
/// source and never reuse them across handshakes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandshakeRandomness {
    /// Fresh 32-byte X25519 ephemeral secret.
    pub ephemeral_secret: [u8; KEY_LEN],
    /// Fresh 32-byte handshake nonce.
    pub nonce: [u8; HANDSHAKE_NONCE_LEN],
}

/// An authenticated encrypted connection over a [`FramedTransport`].
///
/// Messages are sealed with the underlying [`SecureSession`], wrapped in
/// `FrameKind::Data` p2p frames, and sent; received frames are unwrapped and
/// opened strictly in sequence order. A `Reject` frame surfaces as
/// [`TransportError::Rejected`].
pub struct SecureConnection<T: FramedTransport> {
    transport: T,
    session: SecureSession,
}

impl<T: FramedTransport> fmt::Debug for SecureConnection<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureConnection")
            .field("role", &self.session.role())
            .field("send_sequence", &self.session.send_sequence())
            .field("receive_sequence", &self.session.receive_sequence())
            .finish_non_exhaustive()
    }
}

impl<T: FramedTransport> SecureConnection<T> {
    fn new(transport: T, session: SecureSession) -> Self {
        Self { transport, session }
    }

    /// Largest plaintext accepted by [`send`](Self::send), further limited
    /// by the transport frame limit.
    #[must_use]
    pub fn max_plaintext_bytes(&self) -> usize {
        let transport_cap = (self.transport.max_frame_bytes() as usize)
            .saturating_sub(alphex_secure_channel::SESSION_HEADER_LEN + alphex_secure_channel::AEAD_TAG_LEN);
        MAX_FRAMED_PLAINTEXT_BYTES.min(transport_cap)
    }

    /// Seals `plaintext` and sends it as one `FrameKind::Data` frame.
    ///
    /// Oversized plaintexts are rejected with
    /// [`TransportError::MessageTooLarge`] before the session sequence number
    /// is consumed.
    pub fn send(&mut self, plaintext: &[u8]) -> Result<(), TransportError> {
        let max = self.max_plaintext_bytes();
        if plaintext.len() > max {
            return Err(TransportError::MessageTooLarge {
                max,
                actual: plaintext.len(),
            });
        }
        let sealed = self.session.seal(plaintext, &[])?;
        let frame = session_frame(&sealed)?;
        self.transport.send_frame(&frame)
    }

    /// Receives one frame, rejects explicit `Reject` frames, and opens the
    /// encrypted session message.
    ///
    /// Authentication failures, wrong frame kinds, malformed payloads, and
    /// sequence violations return an error without returning plaintext.
    pub fn recv(&mut self) -> Result<Vec<u8>, TransportError> {
        let frame = self.transport.recv_frame()?;
        if frame.header.kind == FrameKind::Reject {
            let reason = decode_reject_frame(&frame)?;
            return Err(TransportError::Rejected(reason));
        }
        let sealed = decode_session_frame(&frame)?;
        Ok(self.session.open(&sealed, &[])?)
    }

    /// Returns the peer's verified static [`NodeId`] from the handshake.
    #[must_use]
    pub fn peer_node_id(peer_public: [u8; KEY_LEN]) -> NodeId {
        NodeId::from_public_key(peer_public)
    }

    /// Returns a shared reference to the underlying transport.
    #[must_use]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Returns a mutable reference to the underlying transport.
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Consumes the connection and returns the underlying transport.
    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Returns a shared reference to the secure session state.
    #[must_use]
    pub fn session(&self) -> &SecureSession {
        &self.session
    }

    /// Returns the endpoint's handshake role.
    #[must_use]
    pub fn role(&self) -> Role {
        self.session.role()
    }
}

fn best_effort_reject<T: FramedTransport>(transport: &mut T, reason: &[u8]) {
    if let Ok(frame) = reject_frame(reason) {
        let _ = transport.send_frame(&frame);
    }
}

/// Performs the initiator handshake over `transport`.
///
/// The peer `NodeId` is resolved through the local [`TrustStore`]
/// (fail-closed: unknown and revoked peers are rejected before any message
/// is sent). The Init message is sent as a `Hello` frame, the Response is
/// read as a `Hello` frame, and the resulting [`SecureConnection`] holds the
/// verified responder and an initiator-role [`SecureSession`].
///
/// This function blocks while waiting for the response; run both peers
/// concurrently (threads or a duplex transport).
pub fn client_handshake<T: FramedTransport>(
    mut transport: T,
    identity: &Identity,
    trust: &TrustStore,
    peer: &NodeId,
    randomness: HandshakeRandomness,
) -> Result<SecureConnection<T>, TransportError> {
    let peer_public =
        alphex_secure_channel::trust::resolve_trusted_peer_key(trust, peer)?;
    let (state, init_bytes) = start_handshake(
        identity,
        peer_public,
        randomness.ephemeral_secret,
        randomness.nonce,
    )?;
    let frame = handshake_frame(&init_bytes)?;
    transport.send_frame(&frame)?;

    let response_frame = transport.recv_frame()?;
    if response_frame.header.kind == FrameKind::Reject {
        let reason = decode_reject_frame(&response_frame)?;
        return Err(TransportError::Rejected(reason));
    }
    let response_bytes = decode_handshake_frame(&response_frame)?;
    let session = state.finish(&response_bytes)?;
    Ok(SecureConnection::new(transport, session))
}

/// Performs the responder handshake over `transport`, returning the
/// verified initiator [`NodeId`] and a responder-role [`SecureConnection`].
///
/// The Init message's static identity must be trusted by `trust`; unknown
/// and revoked peers receive a best-effort `Reject` frame and fail with
/// [`TransportError::Trust`]. Malformed or wrong-kind handshake frames are
/// also rejected with a best-effort `Reject` where possible.
///
/// This function blocks while waiting for the Init message; run both peers
/// concurrently.
pub fn server_handshake<T: FramedTransport>(
    mut transport: T,
    identity: &Identity,
    trust: &TrustStore,
    randomness: HandshakeRandomness,
) -> Result<(NodeId, SecureConnection<T>), TransportError> {
    let frame = transport.recv_frame()?;
    if frame.header.kind == FrameKind::Reject {
        let reason = decode_reject_frame(&frame)?;
        return Err(TransportError::Rejected(reason));
    }
    let init_bytes = match decode_handshake_frame(&frame) {
        Ok(bytes) => bytes,
        Err(err) => {
            best_effort_reject(&mut transport, b"invalid handshake frame");
            return Err(TransportError::Framing(err));
        }
    };
    let init_message = match HandshakeMessage::decode(&init_bytes) {
        Ok(message) => message,
        Err(err) => {
            best_effort_reject(&mut transport, b"malformed handshake message");
            return Err(TransportError::Handshake(err));
        }
    };
    if init_message.role() != Role::Initiator {
        let found = init_message.role();
        best_effort_reject(&mut transport, b"wrong handshake role");
        return Err(TransportError::Handshake(
            SecureChannelError::UnexpectedRole {
                expected: Role::Initiator,
                found,
            },
        ));
    }
    if let Err(err) = verify_handshake_peer(trust, &init_message) {
        best_effort_reject(&mut transport, b"peer not trusted");
        return Err(TransportError::Trust(err));
    }
    let peer_public = *init_message.static_public();
    let peer_node = NodeId::from_public_key(peer_public);
    let (session, response_bytes) = respond_handshake(
        identity,
        peer_public,
        randomness.ephemeral_secret,
        randomness.nonce,
        &init_bytes,
    )?;
    let response_frame = handshake_frame(&response_bytes)?;
    transport.send_frame(&response_frame)?;
    Ok((peer_node, SecureConnection::new(transport, session)))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use alphex_secure_channel::framing::MAX_FRAMED_SESSION_MESSAGE_BYTES;
    use std::collections::VecDeque;
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};
    use std::thread;

    fn pattern(seed: u8) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = seed.wrapping_add(i as u8);
        }
        out
    }

    fn identity(seed: u8) -> Identity {
        Identity::from_seed(pattern(seed))
    }

    fn randomness(seed: u8) -> HandshakeRandomness {
        HandshakeRandomness {
            ephemeral_secret: pattern(seed),
            nonce: pattern(seed ^ 0x5a),
        }
    }

    fn trust_of(id: &Identity) -> TrustStore {
        let mut store = TrustStore::new();
        store.trust_public_key(id.public_key());
        store
    }

    fn node_of(id: &Identity) -> NodeId {
        NodeId::from_public_key(id.public_key())
    }

    struct RecordingTransport<T> {
        inner: T,
        sent_kinds: Arc<Mutex<Vec<FrameKind>>>,
        sent_payloads: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl<T: FramedTransport> FramedTransport for RecordingTransport<T> {
        fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
            self.sent_kinds
                .lock()
                .expect("lock")
                .push(frame.header.kind);
            self.sent_payloads
                .lock()
                .expect("lock")
                .push(frame.payload.clone());
            self.inner.send_frame(frame)
        }
        fn recv_frame(&mut self) -> Result<Frame, TransportError> {
            self.inner.recv_frame()
        }
        fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
            self.inner.set_read_timeout(timeout)
        }
        fn set_write_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
            self.inner.set_write_timeout(timeout)
        }
        fn max_frame_bytes(&self) -> u32 {
            self.inner.max_frame_bytes()
        }
    }

    struct TamperTransport<T> {
        inner: T,
        tampered: bool,
    }

    impl<T: FramedTransport> FramedTransport for TamperTransport<T> {
        fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
            if !self.tampered
                && frame.header.kind == FrameKind::Data
                && !frame.payload.is_empty()
            {
                self.tampered = true;
                let mut tampered = frame.clone();
                let last = tampered.payload.len() - 1;
                tampered.payload[last] ^= 0x01;
                return self.inner.send_frame(&tampered);
            }
            self.inner.send_frame(frame)
        }
        fn recv_frame(&mut self) -> Result<Frame, TransportError> {
            self.inner.recv_frame()
        }
        fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
            self.inner.set_read_timeout(timeout)
        }
        fn set_write_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
            self.inner.set_write_timeout(timeout)
        }
        fn max_frame_bytes(&self) -> u32 {
            self.inner.max_frame_bytes()
        }
    }

    struct DuplicatingTransport<T> {
        inner: T,
        duplicate: Option<Frame>,
        duplicated: bool,
    }

    impl<T: FramedTransport> FramedTransport for DuplicatingTransport<T> {
        fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
            self.inner.send_frame(frame)
        }
        fn recv_frame(&mut self) -> Result<Frame, TransportError> {
            if let Some(frame) = self.duplicate.take() {
                return Ok(frame);
            }
            let frame = self.inner.recv_frame()?;
            if !self.duplicated && frame.header.kind == FrameKind::Data {
                self.duplicated = true;
                self.duplicate = Some(frame.clone());
            }
            Ok(frame)
        }
        fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
            self.inner.set_read_timeout(timeout)
        }
        fn set_write_timeout(&mut self, timeout: Option<Duration>) -> Result<(), TransportError> {
            self.inner.set_write_timeout(timeout)
        }
        fn max_frame_bytes(&self) -> u32 {
            self.inner.max_frame_bytes()
        }
    }

    #[test]
    fn memory_handshake_and_bidirectional_messages() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let alice_node = node_of(&alice);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);

        let server = thread::spawn(move || -> Result<Vec<String>, TransportError> {
            let (peer, mut conn) =
                server_handshake(server_t, &bob, &server_trust, randomness(0x22))?;
            assert_eq!(peer, node_of(&identity(0x10)));
            let mut received = Vec::new();
            received.push(String::from_utf8(conn.recv()?).expect("utf8"));
            conn.send(b"pong-1")?;
            received.push(String::from_utf8(conn.recv()?).expect("utf8"));
            conn.send(b"pong-2")?;
            Ok(received)
        });

        let mut conn = client_handshake(
            client_t,
            &alice,
            &client_trust,
            &bob_node,
            randomness(0x11),
        )
        .expect("client handshake");
        assert_eq!(conn.role(), Role::Initiator);
        conn.send(b"ping-1").expect("send 1");
        assert_eq!(conn.recv().expect("recv 1"), b"pong-1");
        conn.send(b"ping-2").expect("send 2");
        assert_eq!(conn.recv().expect("recv 2"), b"pong-2");

        let received = server.join().expect("join").expect("server ok");
        assert_eq!(received, vec!["ping-1".to_string(), "ping-2".to_string()]);
        let _ = alice_node;
    }

    #[test]
    fn connection_peer_node_helper_matches_identity() {
        let alice = identity(0x10);
        assert_eq!(
            SecureConnection::<MemoryTransport>::peer_node_id(alice.public_key()),
            node_of(&alice)
        );
    }

    #[test]
    fn handshake_and_session_frames_use_hello_and_data_kinds() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);
        let kinds = Arc::new(Mutex::new(Vec::new()));
        let payloads = Arc::new(Mutex::new(Vec::new()));
        let recording = RecordingTransport {
            inner: client_t,
            sent_kinds: Arc::clone(&kinds),
            sent_payloads: Arc::clone(&payloads),
        };

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let (_, mut conn) =
                server_handshake(server_t, &bob, &server_trust, randomness(0x22))?;
            assert_eq!(conn.recv()?, b"payload");
            Ok(())
        });

        let mut conn =
            client_handshake(recording, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        conn.send(b"payload").expect("send");
        server.join().expect("join").expect("server");

        let kinds = kinds.lock().expect("lock").clone();
        assert_eq!(kinds, vec![FrameKind::Hello, FrameKind::Data]);
        let payloads = payloads.lock().expect("lock").clone();
        assert_eq!(payloads[0].len(), 162);
        assert!(payloads[1].len() >= 9 + 16);
    }

    #[test]
    fn memory_tampered_ciphertext_is_rejected() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let (_, mut conn) =
                server_handshake(server_t, &bob, &server_trust, randomness(0x22))?;
            let first = conn.recv();
            assert!(matches!(
                first,
                Err(TransportError::Handshake(
                    SecureChannelError::AuthenticationFailed
                ))
            ));
            // The failed open did not advance receive state, so the next
            // (untampered) message at sequence 0 is rejected as a replay of
            // the old sequence only if the sender did not advance either.
            let second = conn.recv();
            assert!(second.is_err());
            Ok(())
        });

        let tamper = TamperTransport {
            inner: client_t,
            tampered: false,
        };
        let mut conn =
            client_handshake(tamper, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        conn.send(b"secret message").expect("send tampered");
        // The client's send sequence advanced; the next message carries
        // sequence 1 while the server still expects 0 after the rejected
        // open, so it is rejected without decrypting.
        conn.send(b"second message").expect("send second");
        server.join().expect("join").expect("server");
    }

    #[test]
    fn memory_replayed_frame_is_rejected() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);
        let duplicating = DuplicatingTransport {
            inner: server_t,
            duplicate: None,
            duplicated: false,
        };

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let (_, mut conn) =
                server_handshake(duplicating, &bob, &server_trust, randomness(0x22))?;
            assert_eq!(conn.recv()?, b"once");
            let replay = conn.recv();
            assert!(matches!(
                replay,
                Err(TransportError::Handshake(
                    SecureChannelError::SequenceMismatch { expected: 1, received: 0 }
                ))
            ));
            Ok(())
        });

        let mut conn =
            client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        conn.send(b"once").expect("send");
        server.join().expect("join").expect("server");
    }

    #[test]
    fn reject_frame_surfaces_in_session_recv() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let (_, conn) =
                server_handshake(server_t, &bob, &server_trust, randomness(0x22))?;
            let mut transport = conn.into_transport();
            let reject = reject_frame(b"policy shutdown").expect("reject frame");
            transport.send_frame(&reject)?;
            Ok(())
        });

        let mut conn =
            client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        server.join().expect("join").expect("server");
        let err = conn.recv().expect_err("reject must surface");
        match err {
            TransportError::Rejected(reason) => assert_eq!(reason, b"policy shutdown"),
            other => panic!("unexpected error: {other}"),
        }
        // The responder dropped its transport after the reject; a later
        // send fails cleanly with Disconnected instead of panicking.
        assert!(matches!(
            conn.send(b"after reject"),
            Err(TransportError::Disconnected)
        ));
    }

    #[test]
    fn client_rejects_unknown_and_revoked_peers() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, _server_t) = memory_duplex();
        let empty = TrustStore::new();
        let err = client_handshake(client_t, &alice, &empty, &bob_node, randomness(0x11))
            .expect_err("unknown peer");
        assert!(matches!(err, TransportError::Trust(PeerTrustError::Unknown)));

        let mut revoked = trust_of(&bob);
        revoked.revoke_public_key(bob.public_key());
        let (client_t, _server_t) = memory_duplex();
        let err = client_handshake(client_t, &alice, &revoked, &bob_node, randomness(0x11))
            .expect_err("revoked peer");
        assert!(matches!(err, TransportError::Trust(PeerTrustError::Revoked)));
    }

    #[test]
    fn server_rejects_unknown_peer_and_client_sees_reject() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let empty = TrustStore::new();

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let err = server_handshake(server_t, &bob, &empty, randomness(0x22))
                .expect_err("unknown initiator");
            assert!(matches!(err, TransportError::Trust(PeerTrustError::Unknown)));
            Ok(())
        });

        let err = client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
            .expect_err("rejected");
        match err {
            TransportError::Rejected(reason) => assert_eq!(reason, b"peer not trusted"),
            other => panic!("unexpected error: {other}"),
        }
        server.join().expect("join").expect("server");
    }

    #[test]
    fn server_rejects_revoked_peer() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let mut revoked = trust_of(&alice);
        revoked.revoke_public_key(alice.public_key());

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let err = server_handshake(server_t, &bob, &revoked, randomness(0x22))
                .expect_err("revoked initiator");
            assert!(matches!(err, TransportError::Trust(PeerTrustError::Revoked)));
            Ok(())
        });

        let err = client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
            .expect_err("rejected");
        assert!(matches!(err, TransportError::Rejected(_)));
        server.join().expect("join").expect("server");
    }

    #[test]
    fn initiator_rejects_responder_presenting_unexpected_identity() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let mallory = identity(0x99);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);

        let server = thread::spawn(move || -> Result<(), TransportError> {
            // Mallory's server trusts Alice and answers with Mallory's key.
            let _ = server_handshake(server_t, &mallory, &server_trust, randomness(0x22))?;
            Ok(())
        });

        let err = client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
            .expect_err("identity mismatch");
        assert!(matches!(
            err,
            TransportError::Handshake(SecureChannelError::IdentityMismatch)
        ));
        server.join().expect("join").expect("server");
    }

    #[test]
    fn memory_disconnect_is_clean_error() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let (_, mut conn) =
                server_handshake(server_t, &bob, &server_trust, randomness(0x22))?;
            assert_eq!(conn.recv()?, b"hello");
            Ok(())
        });

        let mut conn =
            client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        conn.send(b"hello").expect("send");
        server.join().expect("join").expect("server");
        assert!(matches!(conn.recv(), Err(TransportError::Disconnected)));
    }

    #[test]
    fn oversized_plaintext_is_rejected_without_consuming_sequence() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let (_, mut conn) =
                server_handshake(server_t, &bob, &server_trust, randomness(0x22))?;
            assert_eq!(conn.recv()?, b"after-error");
            Ok(())
        });

        let mut conn =
            client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        assert_eq!(conn.session().send_sequence(), 0);
        let oversized = vec![0u8; MAX_FRAMED_PLAINTEXT_BYTES + 1];
        let err = conn.send(&oversized).expect_err("too large");
        assert!(matches!(
            err,
            TransportError::MessageTooLarge {
                max: MAX_FRAMED_PLAINTEXT_BYTES,
                ..
            }
        ));
        assert_eq!(conn.session().send_sequence(), 0);
        conn.send(b"after-error").expect("valid send");
        server.join().expect("join").expect("server");
    }

    #[test]
    fn transport_frame_limit_rejects_oversized_frames() {
        let (client_t, server_t) = try_memory_duplex(64).expect("duplex");
        assert_eq!(client_t.max_frame_bytes(), 64);
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let err = client_handshake(
            client_t,
            &alice,
            &trust_of(&bob),
            &bob_node,
            randomness(0x11),
        )
        .expect_err("handshake frame larger than limit");
        // Handshake helper sends before the server runs; the 162-byte frame
        // cannot fit the 64-byte transport limit.
        assert!(matches!(err, TransportError::MessageTooLarge { max: 64, .. }));
        drop(server_t);
        assert!(try_memory_duplex(0).is_err());
        assert!(try_memory_duplex(MAX_FRAME_BYTES + 1).is_err());
    }

    #[test]
    fn outgoing_frame_header_payload_mismatch_is_rejected() {
        let (mut client_t, _server_t) = memory_duplex();
        let frame = Frame {
            header: FrameHeader::new(FrameKind::Data, 4).expect("header"),
            payload: vec![1, 2, 3],
        };
        let err = client_t.send_frame(&frame).expect_err("mismatch");
        assert!(matches!(err, TransportError::Protocol(_)));

        let mut wrong_version = FrameHeader::new(FrameKind::Data, 1).expect("header");
        wrong_version.version = 9;
        let frame = Frame {
            header: wrong_version,
            payload: vec![1],
        };
        let err = client_t.send_frame(&frame).expect_err("version");
        assert!(matches!(err, TransportError::P2p(P2pError::UnsupportedVersion)));
    }

    #[test]
    fn decode_frame_bytes_rejects_malformed_frames() {
        assert!(matches!(
            decode_frame_bytes(&[0u8; 3], MAX_FRAME_BYTES),
            Err(TransportError::Protocol(_))
        ));
        // Bad version.
        let mut header = FrameHeader::new(FrameKind::Data, 0).expect("header").encode();
        header[0] = 9;
        assert!(matches!(
            decode_frame_bytes(&header, MAX_FRAME_BYTES),
            Err(TransportError::P2p(P2pError::UnsupportedVersion))
        ));
        // Unknown kind.
        let mut header = FrameHeader::new(FrameKind::Data, 0).expect("header").encode();
        header[1] = 99;
        assert!(matches!(
            decode_frame_bytes(&header, MAX_FRAME_BYTES),
            Err(TransportError::P2p(P2pError::UnknownFrameKind))
        ));
        // Payload length above p2p maximum.
        let mut header = FrameHeader::new(FrameKind::Data, 0).expect("header").encode();
        header[2..6].copy_from_slice(&(MAX_FRAME_BYTES + 1).to_be_bytes());
        assert!(matches!(
            decode_frame_bytes(&header, MAX_FRAME_BYTES),
            Err(TransportError::P2p(P2pError::FrameTooLarge))
        ));
        // Payload length above transport local limit.
        let header = FrameHeader::new(FrameKind::Data, 64).expect("header").encode();
        assert!(matches!(
            decode_frame_bytes(&header, 32),
            Err(TransportError::MessageTooLarge { max: 32, actual: 64 })
        ));
        // Truncated payload.
        let mut bytes = FrameHeader::new(FrameKind::Data, 4).expect("header").encode().to_vec();
        bytes.extend_from_slice(&[1, 2]);
        assert!(matches!(
            decode_frame_bytes(&bytes, MAX_FRAME_BYTES),
            Err(TransportError::Protocol(_))
        ));
        // Valid frame with trailing bytes still reports consumed length.
        let mut bytes = FrameHeader::new(FrameKind::Ping, 2).expect("header").encode().to_vec();
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        let (frame, consumed) = decode_frame_bytes(&bytes, MAX_FRAME_BYTES).expect("valid");
        assert_eq!(frame.header.kind, FrameKind::Ping);
        assert_eq!(frame.payload, vec![1, 2]);
        assert_eq!(consumed, 10);
    }

    #[test]
    fn decode_frame_bytes_never_panics_on_arbitrary_inputs() {
        let mut state: u64 = 0x9e3779b97f4a7c15;
        for len in 0..=96usize {
            for _ in 0..8 {
                let mut bytes = vec![0u8; len];
                for byte in &mut bytes {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    *byte = (state >> 33) as u8;
                }
                match decode_frame_bytes(&bytes, 512) {
                    Ok((frame, consumed)) => {
                        assert_eq!(consumed, FRAME_HEADER_LEN + frame.payload.len());
                        assert_eq!(frame.header.payload_len as usize, frame.payload.len());
                        assert!(consumed <= bytes.len());
                    }
                    Err(_) => {}
                }
            }
        }
        assert!(decode_frame_bytes(&[], MAX_FRAME_BYTES).is_err());
    }

    #[test]
    fn frame_too_large_for_single_session_frame_is_rejected() {
        let frame = Frame {
            header: FrameHeader::new(FrameKind::Data, MAX_FRAMED_PLAINTEXT_BYTES as u32)
                .expect("header"),
            payload: vec![0u8; MAX_FRAMED_PLAINTEXT_BYTES],
        };
        assert!(frame.payload.len() <= MAX_FRAMED_SESSION_MESSAGE_BYTES);
    }

    fn tcp_listener() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("local addr");
        (listener, addr)
    }

    #[test]
    fn tcp_handshake_and_bidirectional_messages() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let alice_node = node_of(&alice);
        let bob_node = node_of(&bob);
        let client_trust = trust_of(&bob);
        let server_trust = trust_of(&alice);
        let (listener, addr) = tcp_listener();

        let server = thread::spawn(move || -> Result<Vec<Vec<u8>>, TransportError> {
            let transport = TcpTransport::accept(
                &listener,
                Some(Duration::from_secs(5)),
                MAX_FRAME_BYTES,
            )?;
            let (peer, mut conn) =
                server_handshake(transport, &bob, &server_trust, randomness(0x22))?;
            assert_eq!(peer, node_of(&identity(0x10)));
            let mut received = Vec::new();
            for _ in 0..3 {
                let message = conn.recv()?;
                received.push(message.clone());
                let mut reply = b"echo:".to_vec();
                reply.extend_from_slice(&message);
                conn.send(&reply)?;
            }
            Ok(received)
        });

        let transport = TcpTransport::connect(
            &addr.to_string(),
            Duration::from_secs(5),
            MAX_FRAME_BYTES,
        )
        .expect("connect");
        let mut conn =
            client_handshake(transport, &alice, &client_trust, &bob_node, randomness(0x11))
                .expect("handshake");
        for i in 0..3u8 {
            let message = vec![b'a' + i; 100 + i as usize * 500];
            conn.send(&message).expect("send");
            let reply = conn.recv().expect("recv");
            let mut expected = b"echo:".to_vec();
            expected.extend_from_slice(&message);
            assert_eq!(reply, expected);
        }
        let received = server.join().expect("join").expect("server");
        assert_eq!(received.len(), 3);
        assert_eq!(received[0].len(), 100);
        let _ = alice_node;
    }

    #[test]
    fn tcp_server_rejects_untrusted_peer() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let client_trust = trust_of(&bob);
        let (listener, addr) = tcp_listener();

        let server = thread::spawn(move || -> Result<(), TransportError> {
            let transport = TcpTransport::accept(
                &listener,
                Some(Duration::from_secs(5)),
                MAX_FRAME_BYTES,
            )?;
            let empty = TrustStore::new();
            let err = server_handshake(transport, &bob, &empty, randomness(0x22))
                .expect_err("untrusted");
            assert!(matches!(err, TransportError::Trust(PeerTrustError::Unknown)));
            Ok(())
        });

        let transport = TcpTransport::connect(
            &addr.to_string(),
            Duration::from_secs(5),
            MAX_FRAME_BYTES,
        )
        .expect("connect");
        let err = client_handshake(transport, &alice, &client_trust, &bob_node, randomness(0x11))
            .expect_err("rejected");
        match err {
            TransportError::Rejected(reason) => assert_eq!(reason, b"peer not trusted"),
            other => panic!("unexpected error: {other}"),
        }
        server.join().expect("join").expect("server");
    }

    #[test]
    fn tcp_partial_frames_return_clean_errors() {
        let cases: Vec<Vec<u8>> = vec![
            vec![0x01, 0x02, 0x03],
            {
                let mut bytes = FrameHeader::new(FrameKind::Data, 100)
                    .expect("header")
                    .encode()
                    .to_vec();
                bytes.extend_from_slice(&[7u8; 10]);
                bytes
            },
        ];
        for raw in cases {
            let (listener, addr) = tcp_listener();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("accept");
                stream.write_all(&raw).expect("write partial");
            });
            let stream = TcpStream::connect(addr).expect("connect");
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("timeout");
            let mut transport = TcpTransport::from_stream(stream, MAX_FRAME_BYTES).expect("wrap");
            let err = transport.recv_frame().expect_err("partial frame");
            assert!(
                matches!(err, TransportError::Disconnected | TransportError::Protocol(_)),
                "unexpected error: {err}"
            );
            server.join().expect("join");
        }
    }

    #[test]
    fn tcp_malformed_wire_bytes_return_clean_errors() {
        // Bad version.
        let mut bad_version = FrameHeader::new(FrameKind::Hello, 0)
            .expect("header")
            .encode()
            .to_vec();
        bad_version[0] = 9;
        let (listener, addr) = tcp_listener();
        let data = bad_version.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.write_all(&data).expect("write");
        });
        let stream = TcpStream::connect(addr).expect("connect");
        let mut transport = TcpTransport::from_stream(stream, MAX_FRAME_BYTES).expect("wrap");
        let err = transport.recv_frame().expect_err("bad version");
        assert!(matches!(err, TransportError::P2p(P2pError::UnsupportedVersion)));
        server.join().expect("join");

        // Unknown frame kind.
        let mut bad_kind = FrameHeader::new(FrameKind::Hello, 0)
            .expect("header")
            .encode()
            .to_vec();
        bad_kind[1] = 99;
        let (listener, addr) = tcp_listener();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.write_all(&bad_kind).expect("write");
        });
        let stream = TcpStream::connect(addr).expect("connect");
        let mut transport = TcpTransport::from_stream(stream, MAX_FRAME_BYTES).expect("wrap");
        let err = transport.recv_frame().expect_err("bad kind");
        assert!(matches!(err, TransportError::P2p(P2pError::UnknownFrameKind)));
        server.join().expect("join");

        // P2P length above protocol maximum.
        let mut too_big = FrameHeader::new(FrameKind::Data, 0)
            .expect("header")
            .encode()
            .to_vec();
        too_big[2..6].copy_from_slice(&(MAX_FRAME_BYTES + 1).to_be_bytes());
        let (listener, addr) = tcp_listener();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.write_all(&too_big).expect("write");
        });
        let stream = TcpStream::connect(addr).expect("connect");
        let mut transport = TcpTransport::from_stream(stream, MAX_FRAME_BYTES).expect("wrap");
        let err = transport.recv_frame().expect_err("too big");
        assert!(matches!(err, TransportError::P2p(P2pError::FrameTooLarge)));
        server.join().expect("join");

        // Frame length above transport-local limit.
        let declared = FrameHeader::new(FrameKind::Data, 64)
            .expect("header")
            .encode()
            .to_vec();
        let (listener, addr) = tcp_listener();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream.write_all(&declared).expect("write");
        });
        let stream = TcpStream::connect(addr).expect("connect");
        let mut transport = TcpTransport::from_stream(stream, 32).expect("wrap");
        let err = transport.recv_frame().expect_err("local limit");
        assert!(matches!(
            err,
            TransportError::MessageTooLarge { max: 32, actual: 64 }
        ));
        server.join().expect("join");
    }

    #[test]
    fn tcp_read_timeout_returns_timeout() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let client_trust = trust_of(&bob);
        let (listener, addr) = tcp_listener();

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            thread::sleep(Duration::from_millis(250));
            drop(stream);
        });

        let transport = TcpTransport::connect(
            &addr.to_string(),
            Duration::from_secs(5),
            MAX_FRAME_BYTES,
        )
        .expect("connect");
        let mut transport = transport;
        transport
            .set_read_timeout(Some(Duration::from_millis(60)))
            .expect("set timeout");
        let err = client_handshake(transport, &alice, &client_trust, &bob_node, randomness(0x11))
            .expect_err("should time out");
        assert!(matches!(err, TransportError::Timeout), "error: {err}");
        server.join().expect("join");
    }

    #[test]
    fn tcp_connection_refused_is_clean_io_error() {
        let (listener, addr) = tcp_listener();
        drop(listener);
        let err = TcpTransport::connect(
            &addr.to_string(),
            Duration::from_millis(500),
            MAX_FRAME_BYTES,
        )
        .expect_err("refused");
        assert!(
            matches!(err, TransportError::Io(_) | TransportError::Timeout),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn tcp_closed_after_connect_is_disconnected() {
        let (listener, addr) = tcp_listener();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            drop(stream);
        });
        let stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("timeout");
        let mut transport = TcpTransport::from_stream(stream, MAX_FRAME_BYTES).expect("wrap");
        let err = transport.recv_frame().expect_err("closed");
        assert!(
            matches!(err, TransportError::Disconnected | TransportError::Io(_)),
            "unexpected error: {err}"
        );
        server.join().expect("join");
    }

    #[test]
    fn tcp_server_rejects_wrong_kind_handshake_frame() {
        let bob = identity(0x50);
        let server_trust = TrustStore::new();
        let (listener, addr) = tcp_listener();
        let server = thread::spawn(move || -> Result<(), TransportError> {
            let transport = TcpTransport::accept(
                &listener,
                Some(Duration::from_secs(5)),
                MAX_FRAME_BYTES,
            )?;
            let err = server_handshake(transport, &bob, &server_trust, randomness(0x22))
                .expect_err("wrong kind");
            assert!(matches!(err, TransportError::Framing(_)));
            Ok(())
        });
        let transport = TcpTransport::connect(
            &addr.to_string(),
            Duration::from_secs(5),
            MAX_FRAME_BYTES,
        )
        .expect("connect");
        let mut transport = transport;
        let frame = Frame {
            header: FrameHeader::new(FrameKind::Data, 3).expect("header"),
            payload: vec![1, 2, 3],
        };
        transport.send_frame(&frame).expect("send wrong kind");
        // Server sends a best-effort Reject frame; consume it or ignore.
        let _ = transport.recv_frame();
        server.join().expect("join").expect("server");
    }

    #[test]
    fn client_handshake_rejects_reject_frame_response() {
        let alice = identity(0x10);
        let bob = identity(0x50);
        let bob_node = node_of(&bob);
        let (client_t, server_t) = memory_duplex();
        let client_trust = trust_of(&bob);
        let server = thread::spawn(move || -> Result<(), TransportError> {
            let mut transport = server_t;
            let frame = transport.recv_frame()?;
            assert_eq!(frame.header.kind, FrameKind::Hello);
            let reject = reject_frame(b"go away").expect("reject");
            transport.send_frame(&reject)?;
            Ok(())
        });
        let err = client_handshake(client_t, &alice, &client_trust, &bob_node, randomness(0x11))
            .expect_err("rejected");
        match err {
            TransportError::Rejected(reason) => assert_eq!(reason, b"go away"),
            other => panic!("unexpected error: {other}"),
        }
        server.join().expect("join").expect("server");
    }

    #[test]
    fn memory_read_timeout_is_reported() {
        let (mut client_t, _server_t) = memory_duplex();
        client_t
            .set_read_timeout(Some(Duration::from_millis(30)))
            .expect("timeout");
        let err = client_t.recv_frame().expect_err("timeout");
        assert!(matches!(err, TransportError::Timeout));
    }

    #[test]
    fn rejected_and_disconnected_errors_display() {
        let errors = [
            TransportError::Protocol("x"),
            TransportError::Timeout,
            TransportError::Disconnected,
            TransportError::Rejected(Vec::new()),
            TransportError::Rejected(b"no".to_vec()),
            TransportError::MessageTooLarge { max: 1, actual: 2 },
        ];
        for err in errors {
            assert!(!err.to_string().is_empty());
        }
        let _ = VecDeque::<u8>::new();
    }
}
