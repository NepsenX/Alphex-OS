//! `alphex-p2p` frame mapping for secure-channel messages.
//!
//! This module wires the fixed-size secure-channel wire formats onto
//! bounded `alphex-p2p` frames so any p2p transport (TCP, in-memory,
//! ...) can carry a secure channel:
//!
//! | Secure-channel message   | [`FrameKind`]         | Payload                    |
//! |--------------------------|-----------------------|----------------------------|
//! | Handshake Init/Response  | [`FrameKind::Hello`]  | raw 162-byte message       |
//! | Encrypted session data   | [`FrameKind::Data`]   | raw session message bytes  |
//! | Protocol error notice    | [`FrameKind::Reject`] | free-form reason bytes     |
//!
//! The raw 162-byte handshake and `header(9) || ciphertext || tag(16)`
//! session wire formats from the crate root are carried **unchanged**
//! inside the frame payloads (version 1 wrapping; no extra headers), so
//! frame boundaries are purely a transport concern. Helpers here reject
//! wrong frame kinds, wrong handshake lengths, and payloads that do not
//! fit the p2p frame bounds ([`MAX_FRAME_BYTES`] = 65536), which caps a
//! framed session message at [`MAX_FRAMED_SESSION_MESSAGE_BYTES`] and a
//! framed plaintext at [`MAX_FRAMED_PLAINTEXT_BYTES`] = 65511 bytes.
//!
//! Frame *encoding* is not done here: use [`FrameHeader::encode`] plus
//! the payload, or [`alphex_p2p::FrameAssembler`] on the receiving side,
//! to move frames over a byte stream.

use std::fmt;

use alphex_p2p::{Frame, FrameHeader, FrameKind, P2pError, MAX_FRAME_BYTES};

use crate::{AEAD_TAG_LEN, HANDSHAKE_MESSAGE_LEN, SESSION_HEADER_LEN};

/// Frame kind that carries handshake (Init/Response) messages.
pub const HANDSHAKE_FRAME_KIND: FrameKind = FrameKind::Hello;

/// Frame kind that carries encrypted session messages.
pub const SESSION_FRAME_KIND: FrameKind = FrameKind::Data;

/// Frame kind that carries protocol error notices.
pub const REJECT_FRAME_KIND: FrameKind = FrameKind::Reject;

/// Largest session message that fits in a single p2p frame payload.
pub const MAX_FRAMED_SESSION_MESSAGE_BYTES: usize = MAX_FRAME_BYTES as usize;

/// Largest plaintext that fits in a single framed session message:
/// `MAX_FRAME_BYTES - SESSION_HEADER_LEN - AEAD_TAG_LEN` = 65511 bytes.
pub const MAX_FRAMED_PLAINTEXT_BYTES: usize =
    MAX_FRAME_BYTES as usize - SESSION_HEADER_LEN - AEAD_TAG_LEN;

/// Errors produced while wrapping or unwrapping secure-channel messages
/// in `alphex-p2p` frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FramingError {
    /// The frame kind does not match the expected secure-channel message
    /// type.
    UnexpectedFrameKind {
        /// Kind required by the requested operation.
        expected: FrameKind,
        /// Kind found in the frame header.
        found: FrameKind,
    },
    /// A handshake payload must be exactly
    /// [`HANDSHAKE_MESSAGE_LEN`](crate::HANDSHAKE_MESSAGE_LEN) bytes.
    InvalidHandshakeLength {
        /// Required fixed length in bytes.
        expected: usize,
        /// Actual payload length in bytes.
        actual: usize,
    },
    /// A session payload is shorter than the 9-byte header plus the
    /// 16-byte authentication tag.
    SessionMessageTooShort {
        /// Minimum accepted payload length in bytes.
        minimum: usize,
        /// Actual payload length in bytes.
        actual: usize,
    },
    /// A payload exceeds the largest frame payload size.
    PayloadTooLarge {
        /// Maximum accepted length in bytes.
        max: usize,
        /// Actual length in bytes.
        actual: usize,
    },
    /// Underlying `alphex-p2p` framing error (for example a payload
    /// length that cannot be declared in a frame header).
    P2p(P2pError),
}

impl fmt::Display for FramingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedFrameKind { expected, found } => {
                write!(f, "expected frame kind {expected:?}, found {found:?}")
            }
            Self::InvalidHandshakeLength { expected, actual } => {
                write!(f, "handshake payload must be {expected} bytes, got {actual}")
            }
            Self::SessionMessageTooShort { minimum, actual } => {
                write!(f, "session payload must be at least {minimum} bytes, got {actual}")
            }
            Self::PayloadTooLarge { max, actual } => {
                write!(f, "payload of {actual} bytes exceeds the {max} byte frame limit")
            }
            Self::P2p(err) => write!(f, "p2p framing error: {err}"),
        }
    }
}

impl std::error::Error for FramingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::P2p(err) => Some(err),
            _ => None,
        }
    }
}

/// Wraps an encoded 162-byte handshake message (Init or Response) in a
/// [`FrameKind::Hello`] frame.
///
/// The payload is carried unchanged. Any other input length is
/// rejected with [`FramingError::InvalidHandshakeLength`].
#[must_use = "the frame is lost if the result is unused"]
pub fn handshake_frame(encoded: &[u8]) -> Result<Frame, FramingError> {
    if encoded.len() != HANDSHAKE_MESSAGE_LEN {
        return Err(FramingError::InvalidHandshakeLength {
            expected: HANDSHAKE_MESSAGE_LEN,
            actual: encoded.len(),
        });
    }
    let header = FrameHeader::new(HANDSHAKE_FRAME_KIND, encoded.len() as u32)
        .map_err(FramingError::P2p)?;
    Ok(Frame {
        header,
        payload: encoded.to_vec(),
    })
}

/// Wraps an encoded session message in a [`FrameKind::Data`] frame.
///
/// The payload is the raw `header(9) || ciphertext || tag(16)` message
/// and is carried unchanged. Payloads must be at least
/// `SESSION_HEADER_LEN + AEAD_TAG_LEN` bytes and at most
/// [`MAX_FRAMED_SESSION_MESSAGE_BYTES`] bytes.
#[must_use = "the frame is lost if the result is unused"]
pub fn session_frame(encoded: &[u8]) -> Result<Frame, FramingError> {
    let minimum = SESSION_HEADER_LEN + AEAD_TAG_LEN;
    if encoded.len() < minimum {
        return Err(FramingError::SessionMessageTooShort {
            minimum,
            actual: encoded.len(),
        });
    }
    if encoded.len() > MAX_FRAMED_SESSION_MESSAGE_BYTES {
        return Err(FramingError::PayloadTooLarge {
            max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
            actual: encoded.len(),
        });
    }
    let header = FrameHeader::new(SESSION_FRAME_KIND, encoded.len() as u32)
        .map_err(FramingError::P2p)?;
    Ok(Frame {
        header,
        payload: encoded.to_vec(),
    })
}

/// Wraps a free-form protocol error reason in a [`FrameKind::Reject`]
/// frame, for example to tell a peer that its handshake was refused.
///
/// Reasons longer than [`MAX_FRAMED_SESSION_MESSAGE_BYTES`] are
/// rejected; nothing about the local state should be leaked in the
/// reason.
#[must_use = "the frame is lost if the result is unused"]
pub fn reject_frame(reason: &[u8]) -> Result<Frame, FramingError> {
    if reason.len() > MAX_FRAMED_SESSION_MESSAGE_BYTES {
        return Err(FramingError::PayloadTooLarge {
            max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
            actual: reason.len(),
        });
    }
    let header = FrameHeader::new(REJECT_FRAME_KIND, reason.len() as u32)
        .map_err(FramingError::P2p)?;
    Ok(Frame {
        header,
        payload: reason.to_vec(),
    })
}

/// Extracts and validates the 162-byte handshake payload of a frame.
///
/// Rejects frames of any other kind and payloads whose length is not
/// exactly [`HANDSHAKE_MESSAGE_LEN`](crate::HANDSHAKE_MESSAGE_LEN).
pub fn decode_handshake_frame(
    frame: &Frame,
) -> Result<[u8; HANDSHAKE_MESSAGE_LEN], FramingError> {
    if frame.header.kind != HANDSHAKE_FRAME_KIND {
        return Err(FramingError::UnexpectedFrameKind {
            expected: HANDSHAKE_FRAME_KIND,
            found: frame.header.kind,
        });
    }
    if frame.payload.len() != HANDSHAKE_MESSAGE_LEN {
        return Err(FramingError::InvalidHandshakeLength {
            expected: HANDSHAKE_MESSAGE_LEN,
            actual: frame.payload.len(),
        });
    }
    let mut out = [0u8; HANDSHAKE_MESSAGE_LEN];
    out.copy_from_slice(&frame.payload);
    Ok(out)
}

/// Extracts and validates the session message payload of a frame.
///
/// Rejects frames of any other kind, payloads shorter than
/// `SESSION_HEADER_LEN + AEAD_TAG_LEN`, and payloads larger than
/// [`MAX_FRAMED_SESSION_MESSAGE_BYTES`]. The returned bytes are the raw
/// session message and are passed to
/// [`SecureSession::open`](crate::SecureSession::open) unchanged.
pub fn decode_session_frame(frame: &Frame) -> Result<Vec<u8>, FramingError> {
    if frame.header.kind != SESSION_FRAME_KIND {
        return Err(FramingError::UnexpectedFrameKind {
            expected: SESSION_FRAME_KIND,
            found: frame.header.kind,
        });
    }
    let minimum = SESSION_HEADER_LEN + AEAD_TAG_LEN;
    if frame.payload.len() < minimum {
        return Err(FramingError::SessionMessageTooShort {
            minimum,
            actual: frame.payload.len(),
        });
    }
    if frame.payload.len() > MAX_FRAMED_SESSION_MESSAGE_BYTES {
        return Err(FramingError::PayloadTooLarge {
            max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
            actual: frame.payload.len(),
        });
    }
    Ok(frame.payload.clone())
}

/// Extracts the free-form reason bytes of a [`FrameKind::Reject`] frame.
///
/// Rejects frames of any other kind and oversized payloads.
pub fn decode_reject_frame(frame: &Frame) -> Result<Vec<u8>, FramingError> {
    if frame.header.kind != REJECT_FRAME_KIND {
        return Err(FramingError::UnexpectedFrameKind {
            expected: REJECT_FRAME_KIND,
            found: frame.header.kind,
        });
    }
    if frame.payload.len() > MAX_FRAMED_SESSION_MESSAGE_BYTES {
        return Err(FramingError::PayloadTooLarge {
            max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
            actual: frame.payload.len(),
        });
    }
    Ok(frame.payload.clone())
}

/// Serializes a frame to its wire bytes: `header(8) || payload`.
///
/// This is a convenience for raw transports; `alphex_p2p`'s
/// [`FrameHeader::encode`] defines the header layout and a
/// [`alphex_p2p::FrameAssembler`] reverses this on the receiving side.
#[must_use]
pub fn encode_frame_bytes(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::with_capacity(alphex_p2p::FRAME_HEADER_LEN + frame.payload.len());
    out.extend_from_slice(&frame.header.encode());
    out.extend_from_slice(&frame.payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        respond_handshake, start_handshake, Direction, Identity, SecureChannelError,
        MAX_PLAINTEXT_LEN,
    };
    use alphex_p2p::{FrameAssembler, PeerLimits, FRAME_HEADER_LEN};

    fn pattern(start: u8) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = start.wrapping_add(i as u8);
        }
        out
    }

    fn handshake_pair() -> ([u8; HANDSHAKE_MESSAGE_LEN], [u8; HANDSHAKE_MESSAGE_LEN]) {
        let alice = Identity::from_seed(pattern(0x10));
        let bob = Identity::from_seed(pattern(0x50));
        let (_, init) =
            start_handshake(&alice, bob.public_key(), pattern(0x31), pattern(0xa1)).unwrap();
        let (_, response) = respond_handshake(
            &bob,
            alice.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init,
        )
        .unwrap();
        (init, response)
    }

    fn frame_of(kind: FrameKind, payload: &[u8]) -> Frame {
        Frame {
            header: FrameHeader::new(kind, payload.len() as u32).unwrap(),
            payload: payload.to_vec(),
        }
    }

    #[test]
    fn handshake_frames_roundtrip_through_p2p_codec() {
        let (init, response) = handshake_pair();
        for message in [&init, &response] {
            let frame = handshake_frame(message).expect("wrap handshake");
            assert_eq!(frame.header.kind, FrameKind::Hello);
            assert_eq!(frame.header.payload_len as usize, HANDSHAKE_MESSAGE_LEN);
            // Frame header survives the p2p codec untouched.
            let decoded_header = FrameHeader::decode(&frame.header.encode()).unwrap();
            assert_eq!(decoded_header, frame.header);
            // Payload bytes are carried unchanged.
            assert_eq!(decode_handshake_frame(&frame).unwrap(), *message);
            assert_eq!(frame.payload, message.to_vec());
        }
    }

    #[test]
    fn handshake_frame_rejects_wrong_lengths() {
        let (init, _) = handshake_pair();
        for len in [0usize, 1, 97, 161] {
            let err = handshake_frame(&init[..len]).unwrap_err();
            assert_eq!(
                err,
                FramingError::InvalidHandshakeLength {
                    expected: HANDSHAKE_MESSAGE_LEN,
                    actual: len,
                }
            );
        }
        // Longer buffers are rejected without slicing out of range.
        let mut one_longer = init.to_vec();
        one_longer.push(0);
        assert_eq!(
            handshake_frame(&one_longer).unwrap_err(),
            FramingError::InvalidHandshakeLength {
                expected: HANDSHAKE_MESSAGE_LEN,
                actual: HANDSHAKE_MESSAGE_LEN + 1,
            }
        );
        for len in [512usize, 1 << 16] {
            let err = handshake_frame(&vec![0u8; len]).unwrap_err();
            assert_eq!(
                err,
                FramingError::InvalidHandshakeLength {
                    expected: HANDSHAKE_MESSAGE_LEN,
                    actual: len,
                }
            );
        }
    }

    #[test]
    fn session_frames_roundtrip_with_sealed_messages() {
        let alice = Identity::from_seed(pattern(0x10));
        let bob = Identity::from_seed(pattern(0x50));
        let (initiator, init) =
            start_handshake(&alice, bob.public_key(), pattern(0x31), pattern(0xa1)).unwrap();
        let (mut responder, response) = respond_handshake(
            &bob,
            alice.public_key(),
            pattern(0x71),
            pattern(0xb1),
            &init,
        )
        .unwrap();
        let mut initiator = initiator.finish(&response).unwrap();

        let sealed = initiator.seal(b"framed hello", b"aad").unwrap();
        let frame = session_frame(&sealed).expect("wrap session");
        assert_eq!(frame.header.kind, FrameKind::Data);
        let decoded = decode_session_frame(&frame).expect("unwrap session");
        assert_eq!(decoded, sealed);
        assert_eq!(responder.open(&decoded, b"aad").unwrap(), b"framed hello");
    }

    #[test]
    fn session_frame_rejects_short_and_oversized_payloads() {
        let minimum = SESSION_HEADER_LEN + AEAD_TAG_LEN;
        for len in [0usize, 1, minimum - 1] {
            assert_eq!(
                session_frame(&vec![0u8; len]).unwrap_err(),
                FramingError::SessionMessageTooShort {
                    minimum,
                    actual: len,
                }
            );
        }
        assert_eq!(
            session_frame(&vec![0u8; MAX_FRAMED_SESSION_MESSAGE_BYTES + 1]).unwrap_err(),
            FramingError::PayloadTooLarge {
                max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
                actual: MAX_FRAMED_SESSION_MESSAGE_BYTES + 1,
            }
        );
        // The exact bounds are accepted.
        assert!(session_frame(&vec![0u8; minimum]).is_ok());
        assert!(session_frame(&vec![0u8; MAX_FRAMED_SESSION_MESSAGE_BYTES]).is_ok());
        // And the plaintext bound follows from the frame bound.
        assert_eq!(MAX_FRAMED_PLAINTEXT_BYTES, 65536 - 25);
        assert!(MAX_FRAMED_PLAINTEXT_BYTES < MAX_PLAINTEXT_LEN);
    }

    #[test]
    fn decode_handshake_frame_rejects_wrong_kinds() {
        let (init, _) = handshake_pair();
        for kind in [FrameKind::Data, FrameKind::Ping, FrameKind::Reject] {
            let frame = frame_of(kind, &init);
            assert_eq!(
                decode_handshake_frame(&frame).unwrap_err(),
                FramingError::UnexpectedFrameKind {
                    expected: HANDSHAKE_FRAME_KIND,
                    found: kind,
                }
            );
        }
    }

    #[test]
    fn decode_session_frame_rejects_wrong_kinds_and_sizes() {
        let payload = vec![0u8; SESSION_HEADER_LEN + AEAD_TAG_LEN + 4];
        for kind in [FrameKind::Hello, FrameKind::Pong, FrameKind::Reject] {
            let frame = frame_of(kind, &payload);
            assert_eq!(
                decode_session_frame(&frame).unwrap_err(),
                FramingError::UnexpectedFrameKind {
                    expected: SESSION_FRAME_KIND,
                    found: kind,
                }
            );
        }
        // Hand-built frames with a too-short session payload are caught.
        let short = frame_of(FrameKind::Data, &[0u8; 8]);
        assert_eq!(
            decode_session_frame(&short).unwrap_err(),
            FramingError::SessionMessageTooShort {
                minimum: SESSION_HEADER_LEN + AEAD_TAG_LEN,
                actual: 8,
            }
        );
        // Hand-built frames whose payload exceeds the declared bounds
        // are caught without touching session state.
        let oversized = Frame {
            header: FrameHeader::new(FrameKind::Data, 8).unwrap(),
            payload: vec![0u8; MAX_FRAMED_SESSION_MESSAGE_BYTES + 1],
        };
        assert_eq!(
            decode_session_frame(&oversized).unwrap_err(),
            FramingError::PayloadTooLarge {
                max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
                actual: MAX_FRAMED_SESSION_MESSAGE_BYTES + 1,
            }
        );
    }

    #[test]
    fn reject_frames_roundtrip() {
        let frame = reject_frame(b"handshake refused: untrusted peer").unwrap();
        assert_eq!(frame.header.kind, FrameKind::Reject);
        assert_eq!(
            decode_reject_frame(&frame).unwrap(),
            b"handshake refused: untrusted peer".to_vec()
        );
        assert!(reject_frame(&vec![0u8; MAX_FRAMED_SESSION_MESSAGE_BYTES]).is_ok());
        assert_eq!(
            reject_frame(&vec![0u8; MAX_FRAMED_SESSION_MESSAGE_BYTES + 1]).unwrap_err(),
            FramingError::PayloadTooLarge {
                max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
                actual: MAX_FRAMED_SESSION_MESSAGE_BYTES + 1,
            }
        );
        let wrong_kind = frame_of(FrameKind::Data, b"nope");
        assert_eq!(
            decode_reject_frame(&wrong_kind).unwrap_err(),
            FramingError::UnexpectedFrameKind {
                expected: REJECT_FRAME_KIND,
                found: FrameKind::Data,
            }
        );
    }

    #[test]
    fn frames_survive_chunked_assembler_feed() {
        let (init, response) = handshake_pair();
        let mut wire = Vec::new();
        let hello = handshake_frame(&init).unwrap();
        let response_frame = handshake_frame(&response).unwrap();
        wire.extend_from_slice(&encode_frame_bytes(&hello));
        wire.extend_from_slice(&encode_frame_bytes(&response_frame));

        let mut assembler = FrameAssembler::new(PeerLimits::default());
        let mut frames = Vec::new();
        for byte in &wire {
            frames.extend(assembler.feed(std::slice::from_ref(byte)).unwrap());
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(decode_handshake_frame(&frames[0]).unwrap(), init);
        assert_eq!(decode_handshake_frame(&frames[1]).unwrap(), response);
        assert_eq!(assembler.pending_bytes(), 0);
    }

    #[test]
    fn encode_frame_bytes_matches_p2p_header_layout() {
        let (init, _) = handshake_pair();
        let frame = handshake_frame(&init).unwrap();
        let bytes = encode_frame_bytes(&frame);
        assert_eq!(bytes.len(), FRAME_HEADER_LEN + HANDSHAKE_MESSAGE_LEN);
        assert_eq!(
            FrameHeader::decode(&bytes[..FRAME_HEADER_LEN]).unwrap(),
            frame.header
        );
        assert_eq!(&bytes[FRAME_HEADER_LEN..], &init[..]);
    }

    #[test]
    fn framing_error_display_and_error_impls() {
        fn assert_error<E: std::error::Error>() {}
        assert_error::<FramingError>();
        assert_error::<P2pError>();

        let samples = [
            FramingError::UnexpectedFrameKind {
                expected: HANDSHAKE_FRAME_KIND,
                found: SESSION_FRAME_KIND,
            },
            FramingError::InvalidHandshakeLength {
                expected: HANDSHAKE_MESSAGE_LEN,
                actual: 3,
            },
            FramingError::SessionMessageTooShort {
                minimum: 25,
                actual: 8,
            },
            FramingError::PayloadTooLarge {
                max: MAX_FRAMED_SESSION_MESSAGE_BYTES,
                actual: 7,
            },
            FramingError::P2p(P2pError::FrameTooLarge),
        ];
        for err in samples {
            assert!(!err.to_string().is_empty());
            assert!(!format!("{err:?}").is_empty());
        }
        // The channel-level errors used alongside framing still impl Error.
        assert_error::<SecureChannelError>();
        let _ = Direction::InitiatorToResponder.wire_byte();
    }
}
