//! Bounded byte-stream frame reassembly.

use crate::{
    Frame, FrameHeader, FrameKind, P2pError, PeerLimits, FRAME_HEADER_LEN, MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
};

/// Upper bound accepted by `FrameAssembler::with_max_frame`, matching the
/// maximum `PeerLimits::new` allows for `max_message_bytes` (16 MiB).
pub const MAX_CONFIGURED_FRAME_BYTES: u32 = 16 * 1024 * 1024;

const MAX_BUFFERED_FRAMES: usize = 2;

/// Reassembles complete frames from arbitrary chunk boundaries.
///
/// The assembler is transport-agnostic and owns a bounded byte buffer.
/// `new(limits)` defaults the maximum single-frame payload to
/// `MAX_FRAME_BYTES`, capped by `limits.max_message_bytes`. Use
/// `with_max_frame` to raise the per-frame ceiling up to 16 MiB and up to
/// `limits.max_message_bytes`. The buffer holds at most two maximum-sized
/// frames; a `feed` call that would require more returns `CapacityExceeded`
/// without mutating the buffer.
#[derive(Clone, Debug)]
pub struct FrameAssembler {
    limits: PeerLimits,
    effective_max_frame_bytes: u32,
    max_buffer_bytes: usize,
    buffer: Vec<u8>,
}

impl FrameAssembler {
    pub fn new(limits: PeerLimits) -> Self {
        let effective_max_frame_bytes = MAX_FRAME_BYTES.min(limits.max_message_bytes);
        Self::build(limits, effective_max_frame_bytes)
    }

    pub fn with_max_frame(limits: PeerLimits, max_frame_bytes: u32) -> Result<Self, P2pError> {
        if max_frame_bytes == 0 {
            return Err(P2pError::InvalidLimits);
        }
        if max_frame_bytes > MAX_CONFIGURED_FRAME_BYTES {
            return Err(P2pError::FrameTooLarge);
        }
        let effective_max_frame_bytes = max_frame_bytes.min(limits.max_message_bytes);
        Ok(Self::build(limits, effective_max_frame_bytes))
    }

    fn build(limits: PeerLimits, effective_max_frame_bytes: u32) -> Self {
        let per_frame = FRAME_HEADER_LEN.saturating_add(effective_max_frame_bytes as usize);
        let max_buffer_bytes = per_frame.saturating_mul(MAX_BUFFERED_FRAMES);
        Self {
            limits,
            effective_max_frame_bytes,
            max_buffer_bytes,
            buffer: Vec::new(),
        }
    }

    pub fn pending_bytes(&self) -> usize {
        self.buffer.len()
    }

    pub fn max_frame_bytes(&self) -> u32 {
        self.effective_max_frame_bytes
    }

    pub fn limits(&self) -> PeerLimits {
        self.limits
    }

    /// Accept a chunk of stream bytes and return every frame completed by it.
    ///
    /// Header errors (`UnsupportedVersion`, `UnknownFrameKind`, `FrameTooLarge`)
    /// are reported as soon as a full header is buffered.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Frame>, P2pError> {
        let Some(total) = self.buffer.len().checked_add(bytes.len()) else {
            return Err(P2pError::CapacityExceeded);
        };
        if total > self.max_buffer_bytes {
            return Err(P2pError::CapacityExceeded);
        }
        self.buffer.extend_from_slice(bytes);

        // Parse everything before mutating the buffer so a malformed header
        // following valid frames cannot discard those completed frames.
        let mut frames = Vec::new();
        let mut consumed = 0usize;
        loop {
            if self.buffer.len() - consumed < FRAME_HEADER_LEN {
                break;
            }
            let header = self.parse_header_at(consumed)?;
            let frame_len = FRAME_HEADER_LEN.saturating_add(header.payload_len as usize);
            if self.buffer.len() - consumed < frame_len {
                break;
            }
            let payload_start = consumed + FRAME_HEADER_LEN;
            let payload_end = consumed + frame_len;
            let payload = self.buffer[payload_start..payload_end].to_vec();
            frames.push(Frame { header, payload });
            consumed = payload_end;
        }
        if consumed > 0 {
            self.buffer.drain(..consumed);
        }
        Ok(frames)
    }

    fn parse_header_at(&self, offset: usize) -> Result<FrameHeader, P2pError> {
        let bytes = &self.buffer[offset..offset + FRAME_HEADER_LEN];
        if bytes[0] != PROTOCOL_VERSION {
            return Err(P2pError::UnsupportedVersion);
        }
        let kind = FrameKind::from_u8(bytes[1]).ok_or(P2pError::UnknownFrameKind)?;
        let payload_len = u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        if payload_len > self.effective_max_frame_bytes {
            return Err(P2pError::FrameTooLarge);
        }
        Ok(FrameHeader {
            version: bytes[0],
            kind,
            payload_len,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_frame(kind: FrameKind, payload: &[u8]) -> Vec<u8> {
        let header = FrameHeader::new(kind, payload.len() as u32).unwrap();
        let mut out = Vec::with_capacity(FRAME_HEADER_LEN + payload.len());
        out.extend_from_slice(&header.encode());
        out.extend_from_slice(payload);
        out
    }

    fn raw_header(version: u8, kind: u8, payload_len: u32) -> [u8; FRAME_HEADER_LEN] {
        let mut out = [0_u8; FRAME_HEADER_LEN];
        out[0] = version;
        out[1] = kind;
        out[2..6].copy_from_slice(&payload_len.to_be_bytes());
        out
    }

    #[test]
    fn assembler_parses_single_frame() {
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let bytes = encode_frame(FrameKind::Data, b"hello world");
        let frames = asm.feed(&bytes).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].header.kind, FrameKind::Data);
        assert_eq!(frames[0].header.payload_len, 11);
        assert_eq!(frames[0].payload, b"hello world");
        assert_eq!(asm.pending_bytes(), 0);
    }

    #[test]
    fn assembler_reassembles_frame_split_across_chunks() {
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let payload: Vec<u8> = (0..=255_u8).cycle().take(300).collect();
        let bytes = encode_frame(FrameKind::Manifest, &payload);

        let mut collected = Vec::new();
        for chunk in bytes.chunks(7) {
            collected.extend(asm.feed(chunk).unwrap());
        }
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].payload, payload);
        assert_eq!(asm.pending_bytes(), 0);

        // Byte-at-a-time reassembly must also preserve exact bytes.
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let mut collected = Vec::new();
        for byte in &bytes {
            collected.extend(asm.feed(std::slice::from_ref(byte)).unwrap());
        }
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].payload, payload);
    }

    #[test]
    fn assembler_parses_multiple_frames_in_one_chunk() {
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let mut stream = Vec::new();
        stream.extend_from_slice(&encode_frame(FrameKind::Hello, b"hi"));
        stream.extend_from_slice(&encode_frame(FrameKind::Ping, b""));
        stream.extend_from_slice(&encode_frame(FrameKind::Policy, b"allow"));

        let frames = asm.feed(&stream).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].header.kind, FrameKind::Hello);
        assert_eq!(frames[0].payload, b"hi");
        assert_eq!(frames[1].header.kind, FrameKind::Ping);
        assert!(frames[1].payload.is_empty());
        assert_eq!(frames[2].header.kind, FrameKind::Policy);
        assert_eq!(frames[2].payload, b"allow");
        assert_eq!(asm.pending_bytes(), 0);
    }

    #[test]
    fn assembler_accepts_zero_length_payload() {
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let bytes = encode_frame(FrameKind::Pong, b"");
        let frames = asm.feed(&bytes[..4]).unwrap();
        assert!(frames.is_empty());
        assert_eq!(asm.pending_bytes(), 4);
        let frames = asm.feed(&bytes[4..]).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].header.payload_len, 0);
        assert!(frames[0].payload.is_empty());
    }

    #[test]
    fn assembler_rejects_frame_exceeding_configured_max() {
        let limits = PeerLimits::default();
        let mut asm = FrameAssembler::with_max_frame(limits, 16).unwrap();
        assert_eq!(asm.max_frame_bytes(), 16);
        let header = raw_header(PROTOCOL_VERSION, FrameKind::Data as u8, 17);
        assert_eq!(asm.feed(&header), Err(P2pError::FrameTooLarge));
        assert_eq!(asm.pending_bytes(), 8);

        // Default assembler rejects payloads above MAX_FRAME_BYTES.
        let mut default_asm = FrameAssembler::new(PeerLimits::default());
        let too_large = raw_header(PROTOCOL_VERSION, FrameKind::Data as u8, MAX_FRAME_BYTES + 1);
        assert_eq!(default_asm.feed(&too_large), Err(P2pError::FrameTooLarge));

        // PeerLimits.max_message_bytes also caps accepted frames.
        let small_limits = PeerLimits::new(4, 32).unwrap();
        let mut small_asm = FrameAssembler::new(small_limits);
        assert_eq!(small_asm.max_frame_bytes(), 32);
        let header = raw_header(PROTOCOL_VERSION, FrameKind::Data as u8, 33);
        assert_eq!(small_asm.feed(&header), Err(P2pError::FrameTooLarge));
    }

    #[test]
    fn assembler_propagates_bad_header_errors() {
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let wrong_version = raw_header(9, FrameKind::Data as u8, 0);
        assert_eq!(asm.feed(&wrong_version), Err(P2pError::UnsupportedVersion));

        let mut asm = FrameAssembler::new(PeerLimits::default());
        let wrong_kind = raw_header(PROTOCOL_VERSION, 99, 0);
        assert_eq!(asm.feed(&wrong_kind), Err(P2pError::UnknownFrameKind));
    }

    #[test]
    fn assembler_does_not_discard_frames_before_bad_header() {
        let mut asm = FrameAssembler::new(PeerLimits::default());
        let valid = encode_frame(FrameKind::Data, b"keep-me");
        let bad = raw_header(PROTOCOL_VERSION, 99, 0);
        let mut chunk = valid.clone();
        chunk.extend_from_slice(&bad);

        assert_eq!(asm.feed(&chunk), Err(P2pError::UnknownFrameKind));
        // Neither the valid frame nor the offending header is consumed when
        // the call fails.
        assert_eq!(asm.pending_bytes(), chunk.len());

        // The same holds for a too-large header after a complete frame.
        let mut asm = FrameAssembler::with_max_frame(PeerLimits::default(), 16).unwrap();
        let valid = encode_frame(FrameKind::Ping, b"ok");
        let too_large = raw_header(PROTOCOL_VERSION, FrameKind::Data as u8, 17);
        let mut chunk = valid.clone();
        chunk.extend_from_slice(&too_large);
        assert_eq!(asm.feed(&chunk), Err(P2pError::FrameTooLarge));
        assert_eq!(asm.pending_bytes(), chunk.len());
    }

    #[test]
    fn assembler_rejects_buffer_capacity_overflow() {
        let limits = PeerLimits::default();
        let mut asm = FrameAssembler::with_max_frame(limits, 16).unwrap();
        // Capacity is 2 * (8 + 16) = 48 bytes.
        assert_eq!(asm.feed(&[0_u8; 49]), Err(P2pError::CapacityExceeded));
        assert_eq!(asm.pending_bytes(), 0);

        // Two max-size frames fit exactly and are returned in one call.
        let frame = encode_frame(FrameKind::Data, &[7_u8; 16]);
        let mut two_frames = Vec::new();
        two_frames.extend_from_slice(&frame);
        two_frames.extend_from_slice(&frame);
        assert_eq!(two_frames.len(), 48);
        let frames = asm.feed(&two_frames).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(asm.pending_bytes(), 0);

        // A partial frame plus enough new bytes to exceed capacity is rejected.
        let mut pending = Vec::new();
        pending.extend_from_slice(&frame[..20]);
        assert!(asm.feed(&pending).unwrap().is_empty());
        assert_eq!(asm.pending_bytes(), 20);
        assert_eq!(asm.feed(&[0_u8; 29]), Err(P2pError::CapacityExceeded));
        assert_eq!(asm.pending_bytes(), 20);
    }

    #[test]
    fn assembler_rejects_invalid_max_frame_configuration() {
        let limits = PeerLimits::default();
        assert_eq!(
            FrameAssembler::with_max_frame(limits, 0).unwrap_err(),
            P2pError::InvalidLimits
        );
        assert_eq!(
            FrameAssembler::with_max_frame(limits, MAX_CONFIGURED_FRAME_BYTES + 1).unwrap_err(),
            P2pError::FrameTooLarge
        );
    }

    #[test]
    fn assembler_supports_configured_frame_above_default_limit() {
        let limits = PeerLimits::new(2, 1_000_000).unwrap();
        let mut asm = FrameAssembler::with_max_frame(limits, 200_000).unwrap();
        assert_eq!(asm.max_frame_bytes(), 200_000);
        let payload = vec![0xAB_u8; 100_000];
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&raw_header(PROTOCOL_VERSION, FrameKind::Data as u8, 100_000));
        bytes.extend_from_slice(&payload);
        let frames = asm.feed(&bytes).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].payload, payload);
    }
}
