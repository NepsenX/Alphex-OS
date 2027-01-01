//! Host-testable network packet parsing and validation core for Alphex OS.
//!
//! This crate is dependency-free and deliberately synchronous: it only parses,
//! validates, checksums and encodes raw packet bytes. It performs no socket,
//! async, routing or fragmentation-reassembly work.
//!
//! Scope:
//! - IPv4 header parsing/encoding and RFC 1071 header checksum verification.
//! - UDP header parsing/encoding with optional IPv4 pseudo-header checksum.
//! - TCP header parsing/encoding with IPv4 pseudo-header checksum verification.
//! - IPv6 base header parsing/encoding.
//! - MTU fit checks.
//!
//! All parsers use bounds-checked access and must never panic on truncated,
//! random or adversarial input. Options are accepted (and counted in header
//! lengths) but not parsed or preserved when re-encoding a canonical header.

use std::fmt;

/// Minimum IPv4 header length in bytes (IHL = 5).
pub const IPV4_MIN_HEADER_LEN: usize = 20;
/// Maximum IPv4 header length in bytes (IHL = 15).
pub const IPV4_MAX_HEADER_LEN: usize = 60;
/// Fixed IPv6 header length in bytes.
pub const IPV6_HEADER_LEN: usize = 40;
/// Fixed UDP header length in bytes.
pub const UDP_HEADER_LEN: usize = 8;
/// Minimum TCP header length in bytes (data offset = 5).
pub const TCP_MIN_HEADER_LEN: usize = 20;
/// IANA protocol number for TCP.
pub const IPPROTO_TCP: u8 = 6;
/// IANA protocol number for UDP.
pub const IPPROTO_UDP: u8 = 17;

/// Errors returned while parsing, validating or bounds-checking packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    /// Input ended before a required header or field was fully available.
    Truncated,
    /// Version nibble did not match the expected IP version.
    InvalidVersion,
    /// Header length field (IHL or TCP data offset) was below its minimum or invalid.
    InvalidHeaderLength,
    /// Total/length field was smaller than the header or larger than the buffer.
    InvalidTotalLength,
    /// A checksum field was nonzero and did not verify.
    InvalidChecksum,
    /// The protocol number is not supported by a transport helper.
    UnsupportedProtocol,
    /// The packet is a fragment (MF flag set or nonzero fragment offset).
    BadFragment,
    /// A size, offset or MTU constraint was violated.
    Bounds,
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Truncated => "packet is truncated",
            Self::InvalidVersion => "invalid IP version",
            Self::InvalidHeaderLength => "invalid header length",
            Self::InvalidTotalLength => "invalid total or payload length",
            Self::InvalidChecksum => "invalid checksum",
            Self::UnsupportedProtocol => "unsupported transport protocol",
            Self::BadFragment => "fragmented packet is not accepted here",
            Self::Bounds => "size or offset is out of bounds",
        };
        f.write_str(message)
    }
}

impl std::error::Error for NetError {}

/// Bounds-checked big-endian `u16` read.
fn read_u16(data: &[u8], offset: usize) -> Result<u16, NetError> {
    let end = offset.checked_add(2).ok_or(NetError::Bounds)?;
    let slice = data.get(offset..end).ok_or(NetError::Truncated)?;
    match slice {
        [a, b] => Ok(u16::from_be_bytes([*a, *b])),
        _ => Err(NetError::Truncated),
    }
}

/// Bounds-checked big-endian `u32` read.
fn read_u32(data: &[u8], offset: usize) -> Result<u32, NetError> {
    let end = offset.checked_add(4).ok_or(NetError::Bounds)?;
    let slice = data.get(offset..end).ok_or(NetError::Truncated)?;
    let bytes: [u8; 4] = slice.try_into().map_err(|_| NetError::Truncated)?;
    Ok(u32::from_be_bytes(bytes))
}

/// Bounds-checked fixed-size array read.
fn read_array<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N], NetError> {
    let end = offset.checked_add(N).ok_or(NetError::Bounds)?;
    let slice = data.get(offset..end).ok_or(NetError::Truncated)?;
    slice.try_into().map_err(|_| NetError::Truncated)
}

/// Folds the 16-bit big-endian words of one or more byte slices into a ones'
/// complement sum.
///
/// Every slice except the last must have even length so that word alignment is
/// preserved across slices. A trailing odd byte is padded on the right with a
/// zero byte, as required by RFC 1071.
fn fold_sum(parts: &[&[u8]]) -> u16 {
    let mut sum: u64 = 0;
    for part in parts {
        let mut chunks = part.chunks_exact(2);
        for chunk in &mut chunks {
            sum += u16::from_be_bytes([chunk[0], chunk[1]]) as u64;
        }
        if let Some(&last) = chunks.remainder().first() {
            sum += (last as u64) << 8;
        }
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum as u16
}

/// Returns `true` when the ones' complement sum of `parts` is all ones, which
/// means a buffer including its checksum field verifies correctly.
fn verify_parts(parts: &[&[u8]]) -> bool {
    fold_sum(parts) == 0xFFFF
}

/// Computes the RFC 1071 ones' complement checksum of `data`.
///
/// For an IPv4 header, pass the header bytes with the checksum field zeroed to
/// obtain the value to store. To verify a header, pass the header including the
/// stored checksum; a valid header produces `0x0000` (the folded sum is
/// `0xFFFF`).
pub fn ipv4_checksum(data: &[u8]) -> u16 {
    !fold_sum(&[data])
}

/// Builds the 12-byte IPv4 pseudo-header used for TCP/UDP checksums.
fn ipv4_pseudo_header(src: [u8; 4], dst: [u8; 4], protocol: u8, length: u16) -> [u8; 12] {
    let mut header = [0u8; 12];
    header[0..4].copy_from_slice(&src);
    header[4..8].copy_from_slice(&dst);
    header[8] = 0;
    header[9] = protocol;
    header[10..12].copy_from_slice(&length.to_be_bytes());
    header
}

/// Parsed IPv4 header (RFC 791).
///
/// IPv4 options are accepted during parsing (they count toward the IHL header
/// length and checksum) but are not stored or re-emitted. [`Self::to_bytes`]
/// always emits a canonical 20-byte header with IHL = 5 and a freshly computed
/// checksum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ipv4Header {
    /// Differentiated services / ECN byte (formerly TOS).
    pub dscp_ecn: u8,
    /// Total packet length in bytes, including header and payload.
    pub total_len: u16,
    /// Identification field.
    pub identification: u16,
    /// Three flag bits in the low bits of this byte: reserved (bit 2), DF (bit
    /// 1), MF (bit 0).
    pub flags: u8,
    /// Fragment offset in 8-byte units (13 bits).
    pub fragment_offset: u16,
    /// Time to live.
    pub ttl: u8,
    /// Upper-layer protocol number (for example [`IPPROTO_TCP`] or [`IPPROTO_UDP`]).
    pub protocol: u8,
    /// Verified header checksum as it appeared on the wire.
    pub checksum: u16,
    /// Source IPv4 address.
    pub src: [u8; 4],
    /// Destination IPv4 address.
    pub dst: [u8; 4],
}

impl Ipv4Header {
    /// Parses and validates an IPv4 header.
    ///
    /// Rejects fragments with [`NetError::BadFragment`]; use
    /// [`Self::parse_allow_fragments`] to accept them.
    pub fn parse(data: &[u8]) -> Result<Self, NetError> {
        Self::parse_inner(data, false)
    }

    /// Parses and validates an IPv4 header, accepting fragments.
    pub fn parse_allow_fragments(data: &[u8]) -> Result<Self, NetError> {
        Self::parse_inner(data, true)
    }

    fn parse_inner(data: &[u8], allow_fragments: bool) -> Result<Self, NetError> {
        if data.len() < IPV4_MIN_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let first = *data.first().ok_or(NetError::Truncated)?;
        let version = first >> 4;
        if version != 4 {
            return Err(NetError::InvalidVersion);
        }
        let ihl = first & 0x0F;
        if ihl < 5 {
            return Err(NetError::InvalidHeaderLength);
        }
        let header_len = usize::from(ihl) * 4;
        if data.len() < header_len {
            return Err(NetError::Truncated);
        }
        let total_len = read_u16(data, 2)?;
        if usize::from(total_len) < header_len || usize::from(total_len) > data.len() {
            return Err(NetError::InvalidTotalLength);
        }

        let dscp_ecn = *data.get(1).ok_or(NetError::Truncated)?;
        let identification = read_u16(data, 4)?;
        let flags_frag = read_u16(data, 6)?;
        let flags = (flags_frag >> 13) as u8;
        let fragment_offset = flags_frag & 0x1FFF;
        let ttl = *data.get(8).ok_or(NetError::Truncated)?;
        let protocol = *data.get(9).ok_or(NetError::Truncated)?;
        let checksum = read_u16(data, 10)?;
        let src = read_array::<4>(data, 12)?;
        let dst = read_array::<4>(data, 16)?;

        // Skip options but include them in checksum verification.
        let header = data
            .get(..header_len)
            .ok_or(NetError::Truncated)?;
        if !verify_parts(&[header]) {
            return Err(NetError::InvalidChecksum);
        }

        if !allow_fragments && ((flags & 0x01) != 0 || fragment_offset != 0) {
            return Err(NetError::BadFragment);
        }

        Ok(Self {
            dscp_ecn,
            total_len,
            identification,
            flags,
            fragment_offset,
            ttl,
            protocol,
            checksum,
            src,
            dst,
        })
    }

    /// Returns `true` if the MF flag is set or the fragment offset is nonzero.
    pub fn is_fragment(&self) -> bool {
        (self.flags & 0x01) != 0 || self.fragment_offset != 0
    }

    /// Returns the upper-layer transport protocol if supported.
    pub fn transport(&self) -> Result<TransportProtocol, NetError> {
        TransportProtocol::from_ip_protocol(self.protocol)
    }

    /// Returns the payload slice for this header within `packet`.
    ///
    /// The header length is re-read from `packet` (IHL), and the returned slice
    /// spans from the end of the header to `total_len`.
    pub fn payload<'a>(&self, packet: &'a [u8]) -> Result<&'a [u8], NetError> {
        let first = *packet.first().ok_or(NetError::Truncated)?;
        let ihl = usize::from(first & 0x0F);
        if ihl < 5 {
            return Err(NetError::InvalidHeaderLength);
        }
        let header_len = ihl * 4;
        let total_len = usize::from(self.total_len);
        if total_len < header_len || total_len > packet.len() {
            return Err(NetError::InvalidTotalLength);
        }
        packet
            .get(header_len..total_len)
            .ok_or(NetError::Truncated)
    }

    /// Encodes a canonical 20-byte IPv4 header (IHL = 5, no options).
    ///
    /// The header checksum is recomputed over the encoded bytes and overwrites
    /// `self.checksum`.
    pub fn to_bytes(&self) -> [u8; IPV4_MIN_HEADER_LEN] {
        let mut out = [0u8; IPV4_MIN_HEADER_LEN];
        out[0] = 0x45;
        out[1] = self.dscp_ecn;
        out[2..4].copy_from_slice(&self.total_len.to_be_bytes());
        out[4..6].copy_from_slice(&self.identification.to_be_bytes());
        let flags_frag =
            (u16::from(self.flags & 0x07) << 13) | (self.fragment_offset & 0x1FFF);
        out[6..8].copy_from_slice(&flags_frag.to_be_bytes());
        out[8] = self.ttl;
        out[9] = self.protocol;
        out[12..16].copy_from_slice(&self.src);
        out[16..20].copy_from_slice(&self.dst);
        let checksum = ipv4_checksum(&out);
        out[10..12].copy_from_slice(&checksum.to_be_bytes());
        out
    }
}

/// Upper-layer transport protocols recognized by helper parsers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportProtocol {
    /// Transmission Control Protocol (IP protocol 6).
    Tcp,
    /// User Datagram Protocol (IP protocol 17).
    Udp,
}

impl TransportProtocol {
    /// Maps an IPv4/IPv6 protocol number to a supported transport protocol.
    pub fn from_ip_protocol(protocol: u8) -> Result<Self, NetError> {
        match protocol {
            IPPROTO_TCP => Ok(Self::Tcp),
            IPPROTO_UDP => Ok(Self::Udp),
            _ => Err(NetError::UnsupportedProtocol),
        }
    }

    /// Returns the IANA protocol number.
    pub fn number(self) -> u8 {
        match self {
            Self::Tcp => IPPROTO_TCP,
            Self::Udp => IPPROTO_UDP,
        }
    }
}

/// Parsed UDP header (RFC 768).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UdpHeader {
    /// Source port.
    pub src_port: u16,
    /// Destination port.
    pub dst_port: u16,
    /// Length of the UDP datagram (header plus payload) in bytes.
    pub length: u16,
    /// Checksum as it appeared on the wire (0 means "no checksum" in IPv4).
    pub checksum: u16,
}

impl UdpHeader {
    /// Creates a UDP header with a zero (unset) checksum.
    ///
    /// `payload_len` is the payload length excluding the 8-byte header.
    pub fn new(src_port: u16, dst_port: u16, payload_len: usize) -> Result<Self, NetError> {
        let total = UDP_HEADER_LEN
            .checked_add(payload_len)
            .ok_or(NetError::Bounds)?;
        if total > usize::from(u16::MAX) {
            return Err(NetError::InvalidTotalLength);
        }
        Ok(Self {
            src_port,
            dst_port,
            length: total as u16,
            checksum: 0,
        })
    }

    /// Parses and bounds-checks a UDP header against `data`.
    ///
    /// The declared UDP length must be at least 8 bytes and must not exceed
    /// `data.len()`. The checksum is not verified here because it requires IP
    /// addresses; use [`Self::parse_ipv4`] for full validation.
    pub fn parse(data: &[u8]) -> Result<Self, NetError> {
        if data.len() < UDP_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let src_port = read_u16(data, 0)?;
        let dst_port = read_u16(data, 2)?;
        let length = read_u16(data, 4)?;
        let checksum = read_u16(data, 6)?;
        if usize::from(length) < UDP_HEADER_LEN || usize::from(length) > data.len() {
            return Err(NetError::InvalidTotalLength);
        }
        Ok(Self {
            src_port,
            dst_port,
            length,
            checksum,
        })
    }

    /// Parses a UDP datagram and verifies its IPv4 pseudo-header checksum when
    /// nonzero. A zero checksum is accepted, as permitted for IPv4 UDP.
    pub fn parse_ipv4(data: &[u8], src: [u8; 4], dst: [u8; 4]) -> Result<Self, NetError> {
        let header = Self::parse(data)?;
        if header.checksum != 0 {
            let datagram = data
                .get(..usize::from(header.length))
                .ok_or(NetError::Truncated)?;
            let expected = udp_checksum_ipv4(src, dst, datagram)?;
            if expected != header.checksum {
                return Err(NetError::InvalidChecksum);
            }
        }
        Ok(header)
    }

    /// Returns the payload slice following the 8-byte UDP header.
    pub fn payload<'a>(&self, data: &'a [u8]) -> Result<&'a [u8], NetError> {
        let length = usize::from(self.length);
        if length < UDP_HEADER_LEN || length > data.len() {
            return Err(NetError::InvalidTotalLength);
        }
        data.get(UDP_HEADER_LEN..length)
            .ok_or(NetError::Truncated)
    }

    /// Encodes the 8-byte UDP header with its stored `checksum` field.
    pub fn to_bytes(&self) -> [u8; UDP_HEADER_LEN] {
        let mut out = [0u8; UDP_HEADER_LEN];
        out[0..2].copy_from_slice(&self.src_port.to_be_bytes());
        out[2..4].copy_from_slice(&self.dst_port.to_be_bytes());
        out[4..6].copy_from_slice(&self.length.to_be_bytes());
        out[6..8].copy_from_slice(&self.checksum.to_be_bytes());
        out
    }

    /// Encodes a complete IPv4 UDP datagram (header plus `payload`).
    ///
    /// The length field is derived from `8 + payload.len()` and the checksum is
    /// recomputed using the IPv4 pseudo-header. `self.length` and
    /// `self.checksum` are ignored.
    pub fn encode_ipv4(
        &self,
        payload: &[u8],
        src: [u8; 4],
        dst: [u8; 4],
    ) -> Result<Vec<u8>, NetError> {
        let total = UDP_HEADER_LEN
            .checked_add(payload.len())
            .ok_or(NetError::Bounds)?;
        if total > usize::from(u16::MAX) {
            return Err(NetError::InvalidTotalLength);
        }
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.src_port.to_be_bytes());
        out.extend_from_slice(&self.dst_port.to_be_bytes());
        out.extend_from_slice(&(total as u16).to_be_bytes());
        out.extend_from_slice(&[0u8, 0u8]);
        out.extend_from_slice(payload);
        let checksum = udp_checksum_ipv4(src, dst, &out)?;
        let checksum_field = out.get_mut(6..8).ok_or(NetError::Bounds)?;
        checksum_field.copy_from_slice(&checksum.to_be_bytes());
        Ok(out)
    }
}

/// Computes the IPv4 UDP checksum for a complete datagram (header + payload).
///
/// The checksum field (bytes 6..8) is treated as zero regardless of input. A
/// zero result is returned as `0xFFFF` for transmission, as required by RFC 768
/// (0x0000 on the wire is reserved to mean "no checksum").
pub fn udp_checksum_ipv4(
    src: [u8; 4],
    dst: [u8; 4],
    datagram: &[u8],
) -> Result<u16, NetError> {
    if datagram.len() < UDP_HEADER_LEN {
        return Err(NetError::Truncated);
    }
    if datagram.len() > usize::from(u16::MAX) {
        return Err(NetError::InvalidTotalLength);
    }
    let length = datagram.len() as u16;
    let pseudo = ipv4_pseudo_header(src, dst, IPPROTO_UDP, length);
    let before = datagram
        .get(0..6)
        .ok_or(NetError::Truncated)?;
    let after = datagram.get(8..).ok_or(NetError::Truncated)?;
    let zero = [0u8, 0u8];
    let checksum = !fold_sum(&[&pseudo, before, &zero, after]);
    Ok(if checksum == 0 { 0xFFFF } else { checksum })
}

/// Parsed TCP header (RFC 9293).
///
/// Options are accepted during parsing (via the data offset) but are not
/// stored. [`Self::to_bytes`] and [`Self::encode_ipv4`] emit a canonical 20-byte
/// header with data offset = 5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcpHeader {
    /// Source port.
    pub src_port: u16,
    /// Destination port.
    pub dst_port: u16,
    /// Sequence number.
    pub seq: u32,
    /// Acknowledgment number.
    pub ack: u32,
    /// Data offset in 32-bit words (minimum 5).
    pub data_offset: u8,
    /// Control flag bits (CWR..FIN as present in byte 13).
    pub flags: u8,
    /// Receive window size.
    pub window: u16,
    /// Checksum as it appeared on the wire.
    pub checksum: u16,
    /// Urgent pointer.
    pub urgent_ptr: u16,
}

impl TcpHeader {
    /// Parses and bounds-checks a TCP header.
    ///
    /// The data offset must be at least 5, and the entire declared header
    /// (including any options) must be present in `data`. The checksum is not
    /// verified here; use [`Self::parse_ipv4`] for full validation.
    pub fn parse(data: &[u8]) -> Result<Self, NetError> {
        if data.len() < TCP_MIN_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let src_port = read_u16(data, 0)?;
        let dst_port = read_u16(data, 2)?;
        let seq = read_u32(data, 4)?;
        let ack = read_u32(data, 8)?;
        let offset_byte = *data.get(12).ok_or(NetError::Truncated)?;
        let data_offset = offset_byte >> 4;
        let flags = *data.get(13).ok_or(NetError::Truncated)?;
        if data_offset < 5 {
            return Err(NetError::InvalidHeaderLength);
        }
        let header_len = usize::from(data_offset) * 4;
        if header_len > data.len() {
            return Err(NetError::Truncated);
        }
        let window = read_u16(data, 14)?;
        let checksum = read_u16(data, 16)?;
        let urgent_ptr = read_u16(data, 18)?;
        Ok(Self {
            src_port,
            dst_port,
            seq,
            ack,
            data_offset,
            flags,
            window,
            checksum,
            urgent_ptr,
        })
    }

    /// Returns the TCP header length in bytes, including options.
    pub fn header_len(&self) -> usize {
        usize::from(self.data_offset) * 4
    }

    /// Parses a TCP segment and verifies its mandatory IPv4 pseudo-header
    /// checksum. A zero checksum field is rejected.
    pub fn parse_ipv4(data: &[u8], src: [u8; 4], dst: [u8; 4]) -> Result<Self, NetError> {
        let header = Self::parse(data)?;
        if header.checksum == 0 {
            return Err(NetError::InvalidChecksum);
        }
        let expected = tcp_checksum_ipv4(src, dst, data)?;
        if expected != header.checksum {
            return Err(NetError::InvalidChecksum);
        }
        Ok(header)
    }

    /// Encodes a canonical 20-byte TCP header (data offset = 5, no options)
    /// with the stored `checksum` field.
    pub fn to_bytes(&self) -> [u8; TCP_MIN_HEADER_LEN] {
        let mut out = [0u8; TCP_MIN_HEADER_LEN];
        out[0..2].copy_from_slice(&self.src_port.to_be_bytes());
        out[2..4].copy_from_slice(&self.dst_port.to_be_bytes());
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[8..12].copy_from_slice(&self.ack.to_be_bytes());
        out[12] = 5 << 4;
        out[13] = self.flags;
        out[14..16].copy_from_slice(&self.window.to_be_bytes());
        out[16..18].copy_from_slice(&self.checksum.to_be_bytes());
        out[18..20].copy_from_slice(&self.urgent_ptr.to_be_bytes());
        out
    }

    /// Encodes a complete IPv4 TCP segment (canonical 20-byte header plus
    /// `payload`).
    ///
    /// The checksum is recomputed over the pseudo-header and segment; `self.data_offset`
    /// and `self.checksum` are ignored.
    pub fn encode_ipv4(
        &self,
        payload: &[u8],
        src: [u8; 4],
        dst: [u8; 4],
    ) -> Result<Vec<u8>, NetError> {
        let total = TCP_MIN_HEADER_LEN
            .checked_add(payload.len())
            .ok_or(NetError::Bounds)?;
        if total > usize::from(u16::MAX) {
            return Err(NetError::InvalidTotalLength);
        }
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.to_bytes());
        out.extend_from_slice(payload);
        let checksum = tcp_checksum_ipv4(src, dst, &out)?;
        let checksum_field = out.get_mut(16..18).ok_or(NetError::Bounds)?;
        checksum_field.copy_from_slice(&checksum.to_be_bytes());
        Ok(out)
    }
}

/// Computes the IPv4 TCP checksum for a complete TCP segment (header with any
/// options, plus payload). Bytes 16..18 (the checksum field) are treated as
/// zero regardless of input. A zero result is returned as `0xFFFF`.
pub fn tcp_checksum_ipv4(
    src: [u8; 4],
    dst: [u8; 4],
    segment: &[u8],
) -> Result<u16, NetError> {
    if segment.len() < TCP_MIN_HEADER_LEN {
        return Err(NetError::Truncated);
    }
    if segment.len() > usize::from(u16::MAX) {
        return Err(NetError::InvalidTotalLength);
    }
    let length = segment.len() as u16;
    let pseudo = ipv4_pseudo_header(src, dst, IPPROTO_TCP, length);
    let before = segment
        .get(0..16)
        .ok_or(NetError::Truncated)?;
    let after = segment.get(18..).ok_or(NetError::Truncated)?;
    let zero = [0u8, 0u8];
    let checksum = !fold_sum(&[&pseudo, before, &zero, after]);
    Ok(if checksum == 0 { 0xFFFF } else { checksum })
}

/// Parsed IPv6 base header (RFC 8200), fixed 40 bytes.
///
/// Extension headers are not parsed; `next_header` is reported as-is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ipv6Header {
    /// Traffic class (8 bits).
    pub traffic_class: u8,
    /// Flow label (20 bits).
    pub flow_label: u32,
    /// Length of the payload following the 40-byte base header.
    pub payload_len: u16,
    /// Next header / first upper-layer protocol number.
    pub next_header: u8,
    /// Hop limit (TTL equivalent).
    pub hop_limit: u8,
    /// Source IPv6 address.
    pub src: [u8; 16],
    /// Destination IPv6 address.
    pub dst: [u8; 16],
}

impl Ipv6Header {
    /// Parses and bounds-checks an IPv6 base header.
    ///
    /// Requires at least 40 bytes, checks the version nibble equals 6, and does
    /// not inspect or validate any payload bytes.
    pub fn parse(data: &[u8]) -> Result<Self, NetError> {
        if data.len() < IPV6_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let first = read_u32(data, 0)?;
        let version = first >> 28;
        if version != 6 {
            return Err(NetError::InvalidVersion);
        }
        let traffic_class = ((first >> 20) & 0xFF) as u8;
        let flow_label = first & 0x000F_FFFF;
        let payload_len = read_u16(data, 4)?;
        let next_header = *data.get(6).ok_or(NetError::Truncated)?;
        let hop_limit = *data.get(7).ok_or(NetError::Truncated)?;
        let src = read_array::<16>(data, 8)?;
        let dst = read_array::<16>(data, 24)?;
        Ok(Self {
            traffic_class,
            flow_label,
            payload_len,
            next_header,
            hop_limit,
            src,
            dst,
        })
    }

    /// Encodes the 40-byte IPv6 base header.
    pub fn to_bytes(&self) -> [u8; IPV6_HEADER_LEN] {
        let first = (6u32 << 28)
            | (u32::from(self.traffic_class) << 20)
            | (self.flow_label & 0x000F_FFFF);
        let mut out = [0u8; IPV6_HEADER_LEN];
        out[0..4].copy_from_slice(&first.to_be_bytes());
        out[4..6].copy_from_slice(&self.payload_len.to_be_bytes());
        out[6] = self.next_header;
        out[7] = self.hop_limit;
        out[8..24].copy_from_slice(&self.src);
        out[24..40].copy_from_slice(&self.dst);
        out
    }
}

/// Result of comparing a frame length against an MTU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MtuCheck {
    /// Frame length in bytes.
    pub len: usize,
    /// MTU in bytes.
    pub mtu: usize,
}

impl MtuCheck {
    /// Creates a new MTU check.
    pub fn new(len: usize, mtu: usize) -> Self {
        Self { len, mtu }
    }

    /// Returns `true` when `len <= mtu`.
    pub fn fits(&self) -> bool {
        self.len <= self.mtu
    }

    /// Returns `Ok(())` when the frame fits, otherwise [`NetError::Bounds`].
    pub fn check(&self) -> Result<(), NetError> {
        if self.fits() {
            Ok(())
        } else {
            Err(NetError::Bounds)
        }
    }

    /// Returns remaining MTU headroom in bytes, saturating at zero when the
    /// frame exceeds the MTU.
    pub fn remaining(&self) -> usize {
        self.mtu.saturating_sub(self.len)
    }
}

/// Returns `true` when a frame of `len` bytes fits within `mtu` bytes.
pub fn fits_mtu(len: usize, mtu: usize) -> bool {
    MtuCheck::new(len, mtu).fits()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: [u8; 4] = [192, 168, 0, 1];
    const DST: [u8; 4] = [192, 168, 0, 199];

    // 20-byte IPv4 header from the standard checksum example:
    // 45 00 00 73 00 00 40 00 40 11 [b8 61] c0 a8 00 01 c0 a8 00 c7
    const IPV4_KNOWN_HEADER: [u8; 20] = [
        0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11, 0xb8, 0x61, 0xc0, 0xa8, 0x00,
        0x01, 0xc0, 0xa8, 0x00, 0xc7,
    ];

    // Known IPv4 UDP datagram: 12345 -> 53, length 13, checksum 0x097b, "hello".
    const UDP_KNOWN_DATAGRAM: [u8; 13] = [
        0x30, 0x39, 0x00, 0x35, 0x00, 0x0d, 0x09, 0x7b, b'h', b'e', b'l', b'l', b'o',
    ];

    // Known IPv4 TCP SYN segment: 1234 -> 80, seq 1, ack 0, offset 5, SYN,
    // window 65535, checksum 0x28a7, urgent 0.
    const TCP_KNOWN_SEGMENT: [u8; 20] = [
        0x04, 0xd2, 0x00, 0x50, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x50, 0x02, 0xff,
        0xff, 0x28, 0xa7, 0x00, 0x00,
    ];

    fn build_ipv4_header(flags: u8, fragment_offset: u16, options: &[u8]) -> Vec<u8> {
        assert_eq!(options.len() % 4, 0);
        let ihl = 5 + options.len() / 4;
        let mut out = vec![0u8; ihl * 4];
        out[0] = 0x40 | (ihl as u8);
        out[1] = 0x2e;
        let total = out.len() as u16;
        out[2..4].copy_from_slice(&total.to_be_bytes());
        out[4..6].copy_from_slice(&0x1234u16.to_be_bytes());
        let flags_frag = (u16::from(flags & 0x07) << 13) | (fragment_offset & 0x1FFF);
        out[6..8].copy_from_slice(&flags_frag.to_be_bytes());
        out[8] = 64;
        out[9] = IPPROTO_UDP;
        out[12..16].copy_from_slice(&SRC);
        out[16..20].copy_from_slice(&DST);
        if let Some(dst) = out.get_mut(20..) {
            dst.copy_from_slice(options);
        }
        let checksum = ipv4_checksum(&out);
        out[10..12].copy_from_slice(&checksum.to_be_bytes());
        out
    }

    #[test]
    fn net_error_display_is_nonempty() {
        let errors = [
            NetError::Truncated,
            NetError::InvalidVersion,
            NetError::InvalidHeaderLength,
            NetError::InvalidTotalLength,
            NetError::InvalidChecksum,
            NetError::UnsupportedProtocol,
            NetError::BadFragment,
            NetError::Bounds,
        ];
        for error in errors {
            let text = error.to_string();
            assert!(!text.is_empty());
            assert_eq!(text, format!("{error}"));
        }
        assert_ne!(
            NetError::Truncated.to_string(),
            NetError::InvalidChecksum.to_string()
        );
    }

    #[test]
    fn ipv4_checksum_rfc1071_vectors() {
        // RFC 1071 example: 00 01 f2 03 f4 f5 f6 f7 -> 0x220d.
        assert_eq!(
            ipv4_checksum(&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]),
            0x220d
        );
        // Standard IPv4 header example with checksum field zeroed -> 0xb861.
        let mut header = IPV4_KNOWN_HEADER;
        header[10] = 0;
        header[11] = 0;
        assert_eq!(ipv4_checksum(&header), 0xb861);
        // Verifying the complete header including its checksum gives 0.
        assert_eq!(ipv4_checksum(&IPV4_KNOWN_HEADER), 0x0000);
    }

    #[test]
    fn ipv4_checksum_handles_odd_length_and_empty_input() {
        assert_eq!(ipv4_checksum(&[]), 0xffff);
        assert_eq!(ipv4_checksum(&[0x00]), 0xffff);
        // Odd-length vector (trailing 0xf4 padded with 0x00) -> 0x19fa.
        assert_eq!(
            ipv4_checksum(&[0x00, 0x01, 0xf2, 0x03, 0xf4]),
            0x19fa
        );
    }

    #[test]
    fn ipv4_parse_known_header() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet.extend_from_slice(&[0u8; 95]);
        assert_eq!(packet.len(), 115);

        let header = Ipv4Header::parse(&packet).expect("valid header");
        assert_eq!(header.dscp_ecn, 0);
        assert_eq!(header.total_len, 0x73);
        assert_eq!(header.identification, 0);
        assert_eq!(header.flags, 2); // DF set, MF clear
        assert_eq!(header.fragment_offset, 0);
        assert_eq!(header.ttl, 64);
        assert_eq!(header.protocol, IPPROTO_UDP);
        assert_eq!(header.checksum, 0xb861);
        assert_eq!(header.src, SRC);
        assert_eq!(header.dst, DST);
        assert!(!header.is_fragment());
        assert_eq!(header.transport(), Ok(TransportProtocol::Udp));
        let payload = header.payload(&packet).expect("payload");
        assert_eq!(payload.len(), 95);
        assert!(payload.iter().all(|&b| b == 0));
    }

    #[test]
    fn ipv4_parse_rejects_truncated_header() {
        assert_eq!(Ipv4Header::parse(&[]), Err(NetError::Truncated));
        assert_eq!(
            Ipv4Header::parse(&IPV4_KNOWN_HEADER[..19]),
            Err(NetError::Truncated)
        );
    }

    #[test]
    fn ipv4_parse_rejects_invalid_version() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet.extend_from_slice(&[0u8; 95]);
        packet[0] = 0x65; // version 6, IHL 5
        assert_eq!(Ipv4Header::parse(&packet), Err(NetError::InvalidVersion));

        packet[0] = 0x35; // version 3
        assert_eq!(Ipv4Header::parse(&packet), Err(NetError::InvalidVersion));
    }

    #[test]
    fn ipv4_parse_rejects_small_ihl() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet.extend_from_slice(&[0u8; 95]);
        packet[0] = 0x44; // IHL = 4 (< 5)
        assert_eq!(
            Ipv4Header::parse(&packet),
            Err(NetError::InvalidHeaderLength)
        );
        packet[0] = 0x40; // IHL = 0
        assert_eq!(
            Ipv4Header::parse(&packet),
            Err(NetError::InvalidHeaderLength)
        );
    }

    #[test]
    fn ipv4_parse_rejects_ihl_beyond_buffer() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet[0] = 0x4f; // IHL = 15 -> 60-byte header, only 20 bytes supplied
        assert_eq!(Ipv4Header::parse(&packet), Err(NetError::Truncated));

        packet[0] = 0x46; // IHL = 6 -> 24-byte header, only 20 bytes supplied
        assert_eq!(Ipv4Header::parse(&packet), Err(NetError::Truncated));
    }

    #[test]
    fn ipv4_parse_rejects_total_len_smaller_than_header() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet[2..4].copy_from_slice(&12u16.to_be_bytes());
        let checksum = ipv4_checksum(&{
            let mut tmp = packet.clone();
            tmp[10] = 0;
            tmp[11] = 0;
            tmp
        });
        packet[10..12].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            Ipv4Header::parse(&packet),
            Err(NetError::InvalidTotalLength)
        );

        packet[2..4].copy_from_slice(&19u16.to_be_bytes());
        assert_eq!(
            Ipv4Header::parse(&packet),
            Err(NetError::InvalidTotalLength)
        );
    }

    #[test]
    fn ipv4_parse_rejects_total_len_beyond_buffer() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet.extend_from_slice(&[0u8; 95]);
        packet[2..4].copy_from_slice(&116u16.to_be_bytes());
        let mut tmp = packet.clone();
        tmp[10] = 0;
        tmp[11] = 0;
        let checksum = ipv4_checksum(&tmp[..20]);
        packet[10..12].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            Ipv4Header::parse(&packet),
            Err(NetError::InvalidTotalLength)
        );
    }

    #[test]
    fn ipv4_parse_rejects_bad_checksum() {
        let mut packet = Vec::from(IPV4_KNOWN_HEADER);
        packet.extend_from_slice(&[0u8; 95]);
        packet[8] = 63; // change TTL without updating checksum
        assert_eq!(Ipv4Header::parse(&packet), Err(NetError::InvalidChecksum));

        packet[8] = 64;
        packet[10] ^= 0x01; // flip checksum bit
        assert_eq!(Ipv4Header::parse(&packet), Err(NetError::InvalidChecksum));
    }

    #[test]
    fn ipv4_fragments_rejected_unless_allowed() {
        // MF flag set.
        let mf = build_ipv4_header(0x01, 0, &[]);
        assert_eq!(Ipv4Header::parse(&mf), Err(NetError::BadFragment));
        let allowed = Ipv4Header::parse_allow_fragments(&mf).expect("allowed fragment");
        assert!(allowed.is_fragment());
        assert_eq!(allowed.flags, 0x01);
        assert_eq!(allowed.fragment_offset, 0);

        // Nonzero fragment offset without MF.
        let offset = build_ipv4_header(0x00, 3, &[]);
        assert_eq!(Ipv4Header::parse(&offset), Err(NetError::BadFragment));
        let allowed = Ipv4Header::parse_allow_fragments(&offset).expect("allowed fragment");
        assert!(allowed.is_fragment());
        assert_eq!(allowed.fragment_offset, 3);

        // DF flag alone is not a fragment.
        let df = build_ipv4_header(0x02, 0, &[]);
        let parsed = Ipv4Header::parse(&df).expect("DF is not fragmentation");
        assert!(!parsed.is_fragment());
        assert_eq!(parsed.flags, 0x02);
    }

    #[test]
    fn ipv4_options_are_skipped_but_checksummed() {
        let options = [0x01, 0x01, 0x01, 0x00]; // NOP, NOP, NOP, EOL
        let packet = build_ipv4_header(0x00, 0, &options);
        assert_eq!(packet.len(), 24);
        let header = Ipv4Header::parse(&packet).expect("header with options");
        assert_eq!(header.total_len, 24);
        assert_eq!(header.checksum, ipv4_checksum(&{
            let mut tmp = packet.clone();
            tmp[10] = 0;
            tmp[11] = 0;
            tmp
        }));
        assert!(header.payload(&packet).expect("empty payload").is_empty());

        // Corrupting an option byte must fail checksum verification.
        let mut corrupt = packet.clone();
        corrupt[21] = 0xff;
        assert_eq!(Ipv4Header::parse(&corrupt), Err(NetError::InvalidChecksum));
    }

    #[test]
    fn ipv4_to_bytes_roundtrips() {
        let header = Ipv4Header {
            dscp_ecn: 0x2e,
            total_len: 60,
            identification: 0x1234,
            flags: 0x02,
            fragment_offset: 0,
            ttl: 64,
            protocol: IPPROTO_TCP,
            checksum: 0, // recomputed by to_bytes
            src: SRC,
            dst: DST,
        };
        let bytes = header.to_bytes();
        assert_eq!(bytes[0], 0x45);
        assert_eq!(ipv4_checksum(&bytes), 0x0000);

        // total_len 60 exceeds the 20-byte standalone buffer, so parse needs a
        // buffer of at least 60 bytes.
        let standalone = Ipv4Header::parse(&bytes);
        assert_eq!(standalone, Err(NetError::InvalidTotalLength));
        let mut framed = bytes.to_vec();
        framed.resize(60, 0);
        let parsed = Ipv4Header::parse(&framed).expect("framed roundtrip parse");
        let mut expected = header.clone();
        let mut zeroed = bytes;
        zeroed[10] = 0;
        zeroed[11] = 0;
        expected.checksum = ipv4_checksum(&zeroed);
        assert_eq!(parsed, expected);

        // Canonical roundtrip at total_len == 20.
        let mut header20 = header.clone();
        header20.total_len = 20;
        let bytes20 = header20.to_bytes();
        let parsed20 = Ipv4Header::parse(&bytes20).expect("20-byte roundtrip");
        assert_eq!(parsed20.total_len, 20);
        assert_eq!(parsed20.src, SRC);
        assert_eq!(parsed20.dst, DST);
        assert_eq!(parsed20.protocol, IPPROTO_TCP);
        assert_eq!(parsed20.checksum, {
            let mut zeroed = bytes20;
            zeroed[10] = 0;
            zeroed[11] = 0;
            ipv4_checksum(&zeroed)
        });
    }

    #[test]
    fn ipv4_payload_respects_ihl_and_total_len() {
        let mut header = Ipv4Header {
            dscp_ecn: 0,
            total_len: 24,
            identification: 1,
            flags: 0,
            fragment_offset: 0,
            ttl: 64,
            protocol: IPPROTO_UDP,
            checksum: 0,
            src: SRC,
            dst: DST,
        };
        let packet = build_ipv4_header(0x00, 0, &[0, 0, 0, 0]);
        assert_eq!(header.payload(&packet).expect("payload"), &[] as &[u8]);
        header.total_len = 25;
        assert_eq!(
            header.payload(&packet),
            Err(NetError::InvalidTotalLength)
        );
        header.total_len = 23; // smaller than 24-byte header
        assert_eq!(
            header.payload(&packet),
            Err(NetError::InvalidTotalLength)
        );
        assert_eq!(header.payload(&[]), Err(NetError::Truncated));
    }

    #[test]
    fn udp_parse_known_vector() {
        let header = UdpHeader::parse_ipv4(&UDP_KNOWN_DATAGRAM, SRC, DST).expect("valid UDP");
        assert_eq!(
            header,
            UdpHeader {
                src_port: 12345,
                dst_port: 53,
                length: 13,
                checksum: 0x097b,
            }
        );
        assert_eq!(
            header
                .payload(&UDP_KNOWN_DATAGRAM)
                .expect("UDP payload"),
            b"hello"
        );
        let zeroed = {
            let mut d = UDP_KNOWN_DATAGRAM;
            d[6] = 0;
            d[7] = 0;
            d
        };
        assert_eq!(
            udp_checksum_ipv4(SRC, DST, &zeroed).expect("checksum"),
            0x097b
        );
        // Helper zeroes the checksum field itself, so the wire form works too.
        assert_eq!(
            udp_checksum_ipv4(SRC, DST, &UDP_KNOWN_DATAGRAM).expect("checksum"),
            0x097b
        );
    }

    #[test]
    fn udp_parse_rejects_truncated_and_bad_lengths() {
        assert_eq!(UdpHeader::parse(&[]), Err(NetError::Truncated));
        assert_eq!(
            UdpHeader::parse(&UDP_KNOWN_DATAGRAM[..7]),
            Err(NetError::Truncated)
        );
        assert_eq!(
            UdpHeader::parse(&UDP_KNOWN_DATAGRAM[..8]),
            Err(NetError::InvalidTotalLength) // declared length 13 > 8-byte buffer
        );

        let mut short_len = UDP_KNOWN_DATAGRAM;
        short_len[4..6].copy_from_slice(&7u16.to_be_bytes());
        assert_eq!(
            UdpHeader::parse(&short_len),
            Err(NetError::InvalidTotalLength)
        );

        let mut long_len = UDP_KNOWN_DATAGRAM;
        long_len[4..6].copy_from_slice(&14u16.to_be_bytes());
        assert_eq!(
            UdpHeader::parse(&long_len),
            Err(NetError::InvalidTotalLength)
        );

        // Header-only buffer with matching length 8 is valid.
        let mut empty = [0u8; 8];
        empty[0..2].copy_from_slice(&12345u16.to_be_bytes());
        empty[2..4].copy_from_slice(&53u16.to_be_bytes());
        empty[4..6].copy_from_slice(&8u16.to_be_bytes());
        let parsed = UdpHeader::parse(&empty).expect("empty UDP datagram");
        assert_eq!(parsed.length, 8);
        assert_eq!(parsed.payload(&empty).expect("empty payload"), &[] as &[u8]);
    }

    #[test]
    fn udp_zero_checksum_allowed_and_bad_checksum_rejected() {
        let mut zeroed = UDP_KNOWN_DATAGRAM;
        zeroed[6] = 0;
        zeroed[7] = 0;
        let parsed = UdpHeader::parse_ipv4(&zeroed, SRC, DST).expect("zero checksum allowed");
        assert_eq!(parsed.checksum, 0);

        let mut corrupt = UDP_KNOWN_DATAGRAM;
        corrupt[12] ^= 0x01; // flip payload byte
        assert_eq!(
            UdpHeader::parse_ipv4(&corrupt, SRC, DST),
            Err(NetError::InvalidChecksum)
        );

        // Wrong pseudo-header addresses must fail verification. Note that
        // swapping src and dst alone does not change a ones' complement sum.
        assert_eq!(
            UdpHeader::parse_ipv4(&UDP_KNOWN_DATAGRAM, [10, 0, 0, 1], [10, 0, 0, 2]),
            Err(NetError::InvalidChecksum)
        );

        // Flipping the checksum field itself must fail.
        let mut bad_field = UDP_KNOWN_DATAGRAM;
        bad_field[7] ^= 0x01;
        assert_eq!(
            UdpHeader::parse_ipv4(&bad_field, SRC, DST),
            Err(NetError::InvalidChecksum)
        );
    }

    #[test]
    fn udp_encode_ipv4_matches_known_vector() {
        let header = UdpHeader::new(12345, 53, 5).expect("header");
        assert_eq!(header.length, 13);
        assert_eq!(header.checksum, 0);
        let encoded = header
            .encode_ipv4(b"hello", SRC, DST)
            .expect("encoded datagram");
        assert_eq!(encoded.as_slice(), &UDP_KNOWN_DATAGRAM);

        let parsed = UdpHeader::parse_ipv4(&encoded, SRC, DST).expect("roundtrip");
        assert_eq!(parsed, header_with_checksum(&header, 0x097b));
        assert_eq!(parsed.payload(&encoded).expect("payload"), b"hello");

        // A header produced from a computed length must reject oversized payloads.
        assert_eq!(
            UdpHeader::new(1, 2, usize::from(u16::MAX)),
            Err(NetError::InvalidTotalLength)
        );
        let h = UdpHeader::new(1, 2, 0).expect("minimal header");
        let oversized = vec![0u8; usize::from(u16::MAX)];
        assert_eq!(
            h.encode_ipv4(&oversized, SRC, DST),
            Err(NetError::InvalidTotalLength)
        );
    }

    fn header_with_checksum(header: &UdpHeader, checksum: u16) -> UdpHeader {
        let mut out = *header;
        out.checksum = checksum;
        out
    }

    #[test]
    fn udp_header_to_bytes_roundtrip() {
        let header = UdpHeader {
            src_port: 1234,
            dst_port: 5678,
            length: 16,
            checksum: 0xabcd,
        };
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), 8);
        let mut buffer = bytes.to_vec();
        buffer.extend_from_slice(&[0u8; 8]); // declared length 16 requires 16 bytes
        let parsed = UdpHeader::parse(&buffer).expect("roundtrip");
        assert_eq!(parsed, header);
        assert_eq!(parsed.payload(&buffer).expect("payload"), &[0u8; 8]);
        assert_eq!(
            UdpHeader::parse(&bytes),
            Err(NetError::InvalidTotalLength)
        );
    }

    #[test]
    fn tcp_parse_known_vector() {
        let header = TcpHeader::parse_ipv4(&TCP_KNOWN_SEGMENT, SRC, DST).expect("valid TCP");
        assert_eq!(header.src_port, 1234);
        assert_eq!(header.dst_port, 80);
        assert_eq!(header.seq, 1);
        assert_eq!(header.ack, 0);
        assert_eq!(header.data_offset, 5);
        assert_eq!(header.header_len(), 20);
        assert_eq!(header.flags, 0x02);
        assert_eq!(header.window, 65535);
        assert_eq!(header.checksum, 0x28a7);
        assert_eq!(header.urgent_ptr, 0);
        let zeroed = {
            let mut s = TCP_KNOWN_SEGMENT;
            s[16] = 0;
            s[17] = 0;
            s
        };
        assert_eq!(
            tcp_checksum_ipv4(SRC, DST, &zeroed).expect("tcp checksum"),
            0x28a7
        );
        assert_eq!(
            tcp_checksum_ipv4(SRC, DST, &TCP_KNOWN_SEGMENT).expect("tcp checksum"),
            0x28a7
        );
    }

    #[test]
    fn tcp_parse_rejects_truncated_header() {
        assert_eq!(TcpHeader::parse(&[]), Err(NetError::Truncated));
        assert_eq!(
            TcpHeader::parse(&TCP_KNOWN_SEGMENT[..19]),
            Err(NetError::Truncated)
        );
        // data offset 6 requires 24 bytes, only 20 supplied.
        let mut short_options = TCP_KNOWN_SEGMENT;
        short_options[12] = 0x60;
        assert_eq!(TcpHeader::parse(&short_options), Err(NetError::Truncated));
    }

    #[test]
    fn tcp_parse_rejects_small_data_offset() {
        for offset in [0u8, 1, 2, 3, 4] {
            let mut segment = TCP_KNOWN_SEGMENT;
            segment[12] = offset << 4;
            assert_eq!(
                TcpHeader::parse(&segment),
                Err(NetError::InvalidHeaderLength)
            );
        }
    }

    #[test]
    fn tcp_checksum_validation_rejects_bad_and_zero_checksums() {
        let mut corrupt = TCP_KNOWN_SEGMENT;
        corrupt[4] ^= 0x01; // modify seq without updating checksum
        assert_eq!(
            TcpHeader::parse_ipv4(&corrupt, SRC, DST),
            Err(NetError::InvalidChecksum)
        );
        // Structural parse still succeeds; checksum is only checked by parse_ipv4.
        assert!(TcpHeader::parse(&corrupt).is_ok());

        let mut zero_checksum = TCP_KNOWN_SEGMENT;
        zero_checksum[16] = 0;
        zero_checksum[17] = 0;
        assert_eq!(
            TcpHeader::parse_ipv4(&zero_checksum, SRC, DST),
            Err(NetError::InvalidChecksum)
        );

        // Changing either pseudo-header address must fail verification
        // (swapping src and dst alone preserves a ones' complement sum).
        assert_eq!(
            TcpHeader::parse_ipv4(&TCP_KNOWN_SEGMENT, [10, 0, 0, 1], [10, 0, 0, 2]),
            Err(NetError::InvalidChecksum)
        );

        let mut bad_field = TCP_KNOWN_SEGMENT;
        bad_field[17] ^= 0x01;
        assert_eq!(
            TcpHeader::parse_ipv4(&bad_field, SRC, DST),
            Err(NetError::InvalidChecksum)
        );
    }

    #[test]
    fn tcp_encode_ipv4_matches_known_vector() {
        let header = TcpHeader {
            src_port: 1234,
            dst_port: 80,
            seq: 1,
            ack: 0,
            data_offset: 5,
            flags: 0x02,
            window: 65535,
            checksum: 0,
            urgent_ptr: 0,
        };
        let encoded = header.encode_ipv4(&[], SRC, DST).expect("encoded segment");
        assert_eq!(encoded.as_slice(), &TCP_KNOWN_SEGMENT);

        let parsed = TcpHeader::parse_ipv4(&encoded, SRC, DST).expect("roundtrip");
        assert_eq!(parsed.checksum, 0x28a7);
        assert_eq!(parsed.src_port, 1234);
        assert_eq!(parsed.flags, 0x02);

        let bytes = parsed.to_bytes();
        assert_eq!(bytes.as_slice(), &TCP_KNOWN_SEGMENT);
        assert_eq!(TcpHeader::parse(&bytes).expect("parse"), parsed);

        // Oversized payload is rejected.
        let oversized = vec![0u8; usize::from(u16::MAX)];
        assert_eq!(
            header.encode_ipv4(&oversized, SRC, DST),
            Err(NetError::InvalidTotalLength)
        );
    }

    #[test]
    fn tcp_options_are_skipped_for_checksum_and_payload() {
        let base = TcpHeader {
            src_port: 1234,
            dst_port: 80,
            seq: 7,
            ack: 9,
            data_offset: 5,
            flags: 0x10,
            window: 4096,
            checksum: 0,
            urgent_ptr: 0,
        };
        let options = [0x02, 0x04, 0x05, 0xb4]; // MSS option example
        let mut segment = base.to_bytes().to_vec();
        segment.extend_from_slice(&options);
        segment[12] = 6 << 4; // data offset = 6 (24-byte header)
        let checksum = tcp_checksum_ipv4(SRC, DST, &segment).expect("checksum");
        segment[16..18].copy_from_slice(&checksum.to_be_bytes());

        // Append odd-length payload to exercise checksum padding.
        segment.extend_from_slice(b"xyz");
        let checksum = tcp_checksum_ipv4(SRC, DST, &segment).expect("checksum");
        segment[16..18].copy_from_slice(&checksum.to_be_bytes());

        let parsed = TcpHeader::parse_ipv4(&segment, SRC, DST).expect("valid options segment");
        assert_eq!(parsed.data_offset, 6);
        assert_eq!(parsed.header_len(), 24);
        assert_eq!(parsed.checksum, checksum);
        assert_eq!(parsed.seq, 7);
        assert_eq!(parsed.ack, 9);
        assert_eq!(parsed.flags, 0x10);

        // Corrupting an option byte must fail checksum verification.
        let mut corrupt = segment.clone();
        corrupt[20] ^= 0x01;
        assert_eq!(
            TcpHeader::parse_ipv4(&corrupt, SRC, DST),
            Err(NetError::InvalidChecksum)
        );
    }

    #[test]
    fn tcp_odd_length_payload_roundtrip() {
        let header = TcpHeader {
            src_port: 443,
            dst_port: 50000,
            seq: 0xdead_beef,
            ack: 0x0102_0304,
            data_offset: 5,
            flags: 0x18, // PSH | ACK
            window: 1024,
            checksum: 0,
            urgent_ptr: 0,
        };
        for len in 0..=17usize {
            let payload: Vec<u8> = (0..len).map(|i| (i as u8).wrapping_mul(37)).collect();
            let encoded = header.encode_ipv4(&payload, SRC, DST).expect("encode");
            assert_eq!(encoded.len(), 20 + len);
            let parsed = TcpHeader::parse_ipv4(&encoded, SRC, DST).expect("decode");
            assert_eq!(parsed.seq, header.seq);
            assert_eq!(parsed.ack, header.ack);
            assert_eq!(parsed.flags, header.flags);
            assert_eq!(&encoded[20..], payload.as_slice());
        }
    }

    #[test]
    fn ipv6_parse_and_encode_roundtrip() {
        let src = [
            0x20, 0x01, 0x0d, 0xb8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x01,
        ];
        let dst = [
            0x20, 0x01, 0x0d, 0xb8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x02,
        ];
        let header = Ipv6Header {
            traffic_class: 0xab,
            flow_label: 0x12345,
            payload_len: 16,
            next_header: IPPROTO_UDP,
            hop_limit: 64,
            src,
            dst,
        };
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), 40);
        assert_eq!(bytes[0], 0x6a);
        assert_eq!(bytes[1], 0xb1);
        assert_eq!(bytes[2], 0x23);
        assert_eq!(bytes[3], 0x45);

        let parsed = Ipv6Header::parse(&bytes).expect("valid IPv6");
        assert_eq!(parsed, header);
        assert_eq!(parsed.payload_len, 16);
        assert_eq!(parsed.next_header, IPPROTO_UDP);
        assert_eq!(parsed.hop_limit, 64);
        assert_eq!(parsed.src, src);
        assert_eq!(parsed.dst, dst);
    }

    #[test]
    fn ipv6_parse_rejects_truncated_and_bad_version() {
        assert_eq!(Ipv6Header::parse(&[]), Err(NetError::Truncated));
        assert_eq!(Ipv6Header::parse(&[0u8; 39]), Err(NetError::Truncated));

        let mut bytes = [0u8; 40];
        bytes[0] = 0x60;
        assert!(Ipv6Header::parse(&bytes).is_ok());

        bytes[0] = 0x40; // version 4
        assert_eq!(Ipv6Header::parse(&bytes), Err(NetError::InvalidVersion));

        bytes[0] = 0x00;
        assert_eq!(Ipv6Header::parse(&bytes), Err(NetError::InvalidVersion));
    }

    #[test]
    fn mtu_checks_and_fits_mtu() {
        assert!(fits_mtu(0, 0));
        assert!(fits_mtu(0, 1500));
        assert!(fits_mtu(1500, 1500));
        assert!(fits_mtu(1499, 1500));
        assert!(!fits_mtu(1501, 1500));
        assert!(!fits_mtu(1, 0));

        let ok = MtuCheck::new(1400, 1500);
        assert!(ok.fits());
        assert_eq!(ok.remaining(), 100);
        assert_eq!(ok.check(), Ok(()));

        let over = MtuCheck::new(1600, 1500);
        assert!(!over.fits());
        assert_eq!(over.remaining(), 0);
        assert_eq!(over.check(), Err(NetError::Bounds));
    }

    #[test]
    fn transport_protocol_mapping_and_unsupported_protocol() {
        assert_eq!(
            TransportProtocol::from_ip_protocol(IPPROTO_TCP),
            Ok(TransportProtocol::Tcp)
        );
        assert_eq!(
            TransportProtocol::from_ip_protocol(IPPROTO_UDP),
            Ok(TransportProtocol::Udp)
        );
        assert_eq!(TransportProtocol::Tcp.number(), 6);
        assert_eq!(TransportProtocol::Udp.number(), 17);
        for proto in [0u8, 1, 2, 47, 58, 255] {
            assert_eq!(
                TransportProtocol::from_ip_protocol(proto),
                Err(NetError::UnsupportedProtocol)
            );
        }

        let mut header = build_ipv4_header(0, 0, &[]);
        // Change protocol to ICMP (1) and recompute checksum.
        header[9] = 1;
        header[10] = 0;
        header[11] = 0;
        let checksum = ipv4_checksum(&header);
        header[10..12].copy_from_slice(&checksum.to_be_bytes());
        let parsed = Ipv4Header::parse(&header).expect("ICMP header");
        assert_eq!(parsed.transport(), Err(NetError::UnsupportedProtocol));
    }

    #[test]
    fn deterministic_fuzz_parsers_never_panic() {
        let mut state: u32 = 0x1234_5678;
        let mut next_byte = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        };

        for len in 0..=96usize {
            for _ in 0..8 {
                let mut buf = vec![0u8; len];
                for byte in &mut buf {
                    *byte = next_byte();
                }
                let _ = Ipv4Header::parse(&buf);
                let _ = Ipv4Header::parse_allow_fragments(&buf);
                let _ = UdpHeader::parse(&buf);
                let _ = UdpHeader::parse_ipv4(&buf, SRC, DST);
                let _ = TcpHeader::parse(&buf);
                let _ = TcpHeader::parse_ipv4(&buf, SRC, DST);
                let _ = Ipv6Header::parse(&buf);
                let _ = ipv4_checksum(&buf);
                let _ = udp_checksum_ipv4(SRC, DST, &buf);
                let _ = tcp_checksum_ipv4(SRC, DST, &buf);
            }
        }

        // Structured near-valid inputs with single-byte mutations.
        let mut ipv4_packet = Vec::from(IPV4_KNOWN_HEADER);
        ipv4_packet.extend_from_slice(&[0u8; 95]);
        for i in 0..ipv4_packet.len() {
            let mut mutated = ipv4_packet.clone();
            mutated[i] = mutated[i].wrapping_add(0x5a);
            let _ = Ipv4Header::parse(&mutated);
            let _ = Ipv4Header::parse_allow_fragments(&mutated);
        }
        for i in 0..UDP_KNOWN_DATAGRAM.len() {
            let mut mutated = UDP_KNOWN_DATAGRAM;
            mutated[i] ^= 0x80;
            let _ = UdpHeader::parse(&mutated);
            let _ = UdpHeader::parse_ipv4(&mutated, SRC, DST);
            let _ = udp_checksum_ipv4(SRC, DST, &mutated);
        }
        for i in 0..TCP_KNOWN_SEGMENT.len() {
            let mut mutated = TCP_KNOWN_SEGMENT;
            mutated[i] ^= 0x40;
            let _ = TcpHeader::parse(&mutated);
            let _ = TcpHeader::parse_ipv4(&mutated, SRC, DST);
            let _ = tcp_checksum_ipv4(SRC, DST, &mutated);
        }
    }

    #[test]
    fn every_truncation_prefix_is_handled_without_panic() {
        let mut ipv4_packet = Vec::from(IPV4_KNOWN_HEADER);
        ipv4_packet.extend_from_slice(&[0u8; 95]);
        for cut in 0..ipv4_packet.len() {
            let prefix = &ipv4_packet[..cut];
            let parsed = Ipv4Header::parse(prefix);
            if cut < 115 {
                assert!(parsed.is_err(), "prefix {cut} should not parse");
            } else {
                assert!(parsed.is_ok());
            }
        }

        for cut in 0..UDP_KNOWN_DATAGRAM.len() {
            let prefix = &UDP_KNOWN_DATAGRAM[..cut];
            assert!(UdpHeader::parse(prefix).is_err());
            assert!(UdpHeader::parse_ipv4(prefix, SRC, DST).is_err());
        }

        for cut in 0..TCP_KNOWN_SEGMENT.len() {
            let prefix = &TCP_KNOWN_SEGMENT[..cut];
            assert!(TcpHeader::parse(prefix).is_err());
            assert!(TcpHeader::parse_ipv4(prefix, SRC, DST).is_err());
        }

        let mut ipv6 = [0u8; 40];
        ipv6[0] = 0x60;
        for cut in 0..ipv6.len() {
            assert_eq!(Ipv6Header::parse(&ipv6[..cut]), Err(NetError::Truncated));
        }
    }
}
