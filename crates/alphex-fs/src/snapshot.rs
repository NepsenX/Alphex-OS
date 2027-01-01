//! Bounded, checksummed, versioned binary snapshot serialization for [`Vfs`].
//!
//! Wire layout (all integers little-endian):
//!
//! ```text
//! header (26 bytes):
//!   magic          [u8; 8] = b"ALPHEXFS"
//!   version        u16     = 1
//!   node_count     u32     = number of node slots serialized (1..=MAX_NODES)
//!   total_bytes    u32     = sum of file data lengths in the snapshot
//!   payload_len    u32     = byte length of the payload
//!   checksum       u32     = CRC-32/IEEE of the payload
//! payload:
//!   node_count records in ascending node id order (ids start at 1):
//!     kind         u8      = 0 empty slot, 1 directory, 2 file
//!     if kind != 0:
//!       parent     u32     = parent node id (0 for root)
//!       name_len   u16     + name bytes (empty for root)
//!       if kind == 2:
//!         data_len u32     + data bytes
//! ```
//!
//! Empty records represent freed slots so that decoding restores the exact
//! slot layout and node ids of the original [`Vfs`].

use crate::{
    MAX_FILE_BYTES, MAX_NAME_LEN, MAX_NODES, MAX_TOTAL_BYTES, Node, NodeId, NodeKind, Vfs,
    validate_name,
};
use std::collections::BTreeMap;
use std::fmt;

/// Magic bytes at the start of every snapshot.
pub const SNAPSHOT_MAGIC: &[u8; 8] = b"ALPHEXFS";
/// Current snapshot wire format version.
pub const SNAPSHOT_VERSION: u16 = 1;
/// Hard upper bound on both encoded and accepted snapshot sizes in bytes.
pub const MAX_SNAPSHOT_BYTES: usize = 2 * 1024 * 1024;

const HEADER_SIZE: usize = 8 + 2 + 4 + 4 + 4 + 4;

/// Errors returned by snapshot encoding and decoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotError {
    BadMagic,
    UnsupportedVersion,
    TooLarge,
    Truncated,
    BadChecksum,
    InvalidPayload,
    InvalidNode,
    TooManyNodes,
    QuotaExceeded,
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::BadMagic => "invalid snapshot magic",
            Self::UnsupportedVersion => "unsupported snapshot version",
            Self::TooLarge => "snapshot too large",
            Self::Truncated => "truncated snapshot",
            Self::BadChecksum => "snapshot checksum mismatch",
            Self::InvalidPayload => "invalid snapshot payload",
            Self::InvalidNode => "invalid snapshot node",
            Self::TooManyNodes => "too many nodes in snapshot",
            Self::QuotaExceeded => "snapshot exceeds storage quota",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for SnapshotError {}

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = crc32_table();

/// Computes CRC-32/IEEE (polynomial `0xEDB88320`, reflected) of `data`.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

/// Encodes `vfs` into a bounded, checksummed binary snapshot.
pub fn snapshot_encode(vfs: &Vfs) -> Result<Vec<u8>, SnapshotError> {
    let slot_count = vfs.slots.len();
    if slot_count > MAX_NODES {
        return Err(SnapshotError::TooManyNodes);
    }
    if slot_count == 0 || vfs.slots[0].is_none() {
        return Err(SnapshotError::InvalidNode);
    }
    if vfs.total_bytes > MAX_TOTAL_BYTES {
        return Err(SnapshotError::QuotaExceeded);
    }

    // First pass: validate nodes and compute the exact payload size using
    // checked arithmetic so an oversized snapshot is rejected before writing.
    let mut payload_len = 0usize;
    for (index, slot) in vfs.slots.iter().enumerate() {
        let id = (index + 1) as u32;
        let Some(node) = slot else {
            payload_len = payload_len.checked_add(1).ok_or(SnapshotError::TooLarge)?;
            continue;
        };

        let is_root = id == 1;
        if is_root {
            if node.kind != NodeKind::Directory || node.parent.is_some() {
                return Err(SnapshotError::InvalidNode);
            }
        } else {
            let Some(parent) = node.parent else {
                return Err(SnapshotError::InvalidNode);
            };
            let parent_id = parent.get();
            if parent_id == 0 || parent_id == id {
                return Err(SnapshotError::InvalidNode);
            }
            // Slot reuse can give a child a lower node id than its parent, so
            // validate that the parent slot exists and is a directory rather
            // than assuming parent id < child id.
            let parent_index = (parent_id as usize)
                .checked_sub(1)
                .ok_or(SnapshotError::InvalidNode)?;
            match vfs.slots.get(parent_index) {
                Some(Some(parent_node)) if parent_node.kind == NodeKind::Directory => {}
                _ => return Err(SnapshotError::InvalidNode),
            }
        }

        let name = if is_root { "" } else { node.name.as_str() };
        if name.len() > MAX_NAME_LEN || name.len() > u16::MAX as usize {
            return Err(SnapshotError::InvalidNode);
        }
        if !is_root {
            validate_name(name).map_err(|_| SnapshotError::InvalidNode)?;
        }

        let record_len = 1usize
            .checked_add(4)
            .and_then(|n| n.checked_add(2))
            .and_then(|n| n.checked_add(name.len()))
            .ok_or(SnapshotError::TooLarge)?;
        payload_len = payload_len
            .checked_add(record_len)
            .ok_or(SnapshotError::TooLarge)?;

        if node.kind == NodeKind::File {
            if node.data.len() > MAX_FILE_BYTES {
                return Err(SnapshotError::QuotaExceeded);
            }
            let data_len = u32::try_from(node.data.len()).map_err(|_| SnapshotError::TooLarge)?;
            let data_record = 4usize
                .checked_add(data_len as usize)
                .ok_or(SnapshotError::TooLarge)?;
            payload_len = payload_len
                .checked_add(data_record)
                .ok_or(SnapshotError::TooLarge)?;
        }
    }

    // Every non-root node must reach the root without a parent cycle so the
    // encoded snapshot is always decodable.
    for (index, slot) in vfs.slots.iter().enumerate() {
        if index == 0 || slot.is_none() {
            continue;
        }
        let mut current = (index + 1) as u32;
        let mut steps = 0usize;
        while current != 1 {
            steps += 1;
            if steps > vfs.slots.len() {
                return Err(SnapshotError::InvalidNode);
            }
            let Some(parent) = vfs
                .slots
                .get((current as usize).saturating_sub(1))
                .and_then(Option::as_ref)
                .and_then(|node| node.parent)
            else {
                return Err(SnapshotError::InvalidNode);
            };
            current = parent.get();
            if current == 0 {
                return Err(SnapshotError::InvalidNode);
            }
        }
    }

    let total_len = HEADER_SIZE
        .checked_add(payload_len)
        .ok_or(SnapshotError::TooLarge)?;
    if total_len > MAX_SNAPSHOT_BYTES {
        return Err(SnapshotError::TooLarge);
    }
    let payload_len_u32 = u32::try_from(payload_len).map_err(|_| SnapshotError::TooLarge)?;
    let node_count = u32::try_from(slot_count).map_err(|_| SnapshotError::TooManyNodes)?;
    let total_bytes = u32::try_from(vfs.total_bytes).map_err(|_| SnapshotError::QuotaExceeded)?;

    // Second pass: emit the payload in deterministic ascending node id order.
    let mut payload = Vec::with_capacity(payload_len);
    for (index, slot) in vfs.slots.iter().enumerate() {
        let id = (index + 1) as u32;
        let Some(node) = slot else {
            payload.push(0);
            continue;
        };

        match node.kind {
            NodeKind::Directory => payload.push(1),
            NodeKind::File => payload.push(2),
        }

        let parent_raw = if id == 1 {
            0
        } else {
            node.parent.map(NodeId::get).unwrap_or(0)
        };
        payload.extend_from_slice(&parent_raw.to_le_bytes());

        let name = if id == 1 { "" } else { node.name.as_str() };
        payload.extend_from_slice(&(name.len() as u16).to_le_bytes());
        payload.extend_from_slice(name.as_bytes());

        if node.kind == NodeKind::File {
            payload.extend_from_slice(&(node.data.len() as u32).to_le_bytes());
            payload.extend_from_slice(&node.data);
        }
    }
    debug_assert_eq!(payload.len(), payload_len);

    let checksum = crc32_ieee(&payload);
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(SNAPSHOT_MAGIC);
    out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
    out.extend_from_slice(&node_count.to_le_bytes());
    out.extend_from_slice(&total_bytes.to_le_bytes());
    out.extend_from_slice(&payload_len_u32.to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(&payload);
    debug_assert_eq!(out.len(), total_len);
    Ok(out)
}

/// Decodes a snapshot produced by [`snapshot_encode`], validating every bound.
///
/// Never panics on truncated, mutated, or arbitrary input.
pub fn snapshot_decode(bytes: &[u8]) -> Result<Vfs, SnapshotError> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(SnapshotError::TooLarge);
    }
    if bytes.len() < SNAPSHOT_MAGIC.len() {
        return Err(SnapshotError::Truncated);
    }
    if &bytes[..SNAPSHOT_MAGIC.len()] != SNAPSHOT_MAGIC.as_slice() {
        return Err(SnapshotError::BadMagic);
    }
    if bytes.len() < HEADER_SIZE {
        return Err(SnapshotError::Truncated);
    }

    let version = u16::from_le_bytes([bytes[8], bytes[9]]);
    if version != SNAPSHOT_VERSION {
        return Err(SnapshotError::UnsupportedVersion);
    }
    let node_count = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]);
    let total_bytes = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    let payload_len = u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let checksum = u32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);

    let payload_len_usize = usize::try_from(payload_len).map_err(|_| SnapshotError::TooLarge)?;
    let expected_total = HEADER_SIZE
        .checked_add(payload_len_usize)
        .ok_or(SnapshotError::TooLarge)?;
    if expected_total > MAX_SNAPSHOT_BYTES {
        return Err(SnapshotError::TooLarge);
    }

    let body = &bytes[HEADER_SIZE..];
    if body.len() < payload_len_usize {
        return Err(SnapshotError::Truncated);
    }
    if body.len() > payload_len_usize {
        return Err(SnapshotError::InvalidPayload);
    }
    let payload = &body[..payload_len_usize];

    if crc32_ieee(payload) != checksum {
        return Err(SnapshotError::BadChecksum);
    }
    if node_count == 0 {
        return Err(SnapshotError::InvalidPayload);
    }
    if node_count as usize > MAX_NODES {
        return Err(SnapshotError::TooManyNodes);
    }
    if total_bytes as usize > MAX_TOTAL_BYTES {
        return Err(SnapshotError::QuotaExceeded);
    }

    let mut reader = Reader::new(payload);
    let mut slots: Vec<Option<Node>> = Vec::with_capacity(node_count as usize);
    let mut seen_total = 0usize;
    let mut live_count = 0usize;

    for index in 0..node_count as usize {
        let id = (index + 1) as u32;
        let kind_byte = reader.read_u8()?;
        let kind = match kind_byte {
            0 => {
                slots.push(None);
                continue;
            }
            1 => NodeKind::Directory,
            2 => NodeKind::File,
            _ => return Err(SnapshotError::InvalidPayload),
        };

        let parent_raw = reader.read_u32()?;
        let name_len = reader.read_u16()? as usize;
        let name_bytes = reader.read_bytes(name_len)?;
        let name = std::str::from_utf8(name_bytes).map_err(|_| SnapshotError::InvalidNode)?;

        if id == 1 {
            if kind != NodeKind::Directory || parent_raw != 0 || !name.is_empty() {
                return Err(SnapshotError::InvalidNode);
            }
        } else {
            if name.len() > MAX_NAME_LEN {
                return Err(SnapshotError::InvalidNode);
            }
            validate_name(name).map_err(|_| SnapshotError::InvalidNode)?;
            if parent_raw == 0 || parent_raw == id {
                return Err(SnapshotError::InvalidNode);
            }
        }

        let data = if kind == NodeKind::File {
            let data_len = reader.read_u32()? as usize;
            if data_len > MAX_FILE_BYTES {
                return Err(SnapshotError::QuotaExceeded);
            }
            seen_total = seen_total
                .checked_add(data_len)
                .ok_or(SnapshotError::QuotaExceeded)?;
            if seen_total > MAX_TOTAL_BYTES {
                return Err(SnapshotError::QuotaExceeded);
            }
            reader.read_bytes(data_len)?.to_vec()
        } else {
            Vec::new()
        };

        let node = Node {
            kind,
            parent: if id == 1 {
                None
            } else {
                Some(NodeId(parent_raw))
            },
            name: if id == 1 {
                String::from("/")
            } else {
                name.to_owned()
            },
            children: BTreeMap::new(),
            data,
        };
        slots.push(Some(node));
        live_count += 1;
    }

    if reader.remaining() != 0 {
        return Err(SnapshotError::InvalidPayload);
    }
    if seen_total != total_bytes as usize {
        return Err(SnapshotError::InvalidPayload);
    }
    if !matches!(slots.first(), Some(Some(root)) if root.kind == NodeKind::Directory) {
        return Err(SnapshotError::InvalidNode);
    }

    // Resolve parent links after all records are parsed: a valid slot-reusing
    // Vfs may have a child with a lower node id than its parent.
    for index in 1..slots.len() {
        let Some(node) = slots[index].as_ref() else {
            continue;
        };
        let id = (index + 1) as u32;
        let parent_raw = node.parent.map(NodeId::get).ok_or(SnapshotError::InvalidNode)?;
        if parent_raw == 0 || parent_raw == id {
            return Err(SnapshotError::InvalidNode);
        }
        let child_name = node.name.clone();
        let parent_index = (parent_raw as usize)
            .checked_sub(1)
            .ok_or(SnapshotError::InvalidNode)?;
        let Some(Some(parent)) = slots.get_mut(parent_index) else {
            return Err(SnapshotError::InvalidNode);
        };
        if parent.kind != NodeKind::Directory || parent.children.contains_key(&child_name) {
            return Err(SnapshotError::InvalidNode);
        }
        parent.children.insert(child_name, NodeId(id));
    }

    // Reject parent cycles or disconnected nodes that do not reach the root.
    let mut seen = vec![false; slots.len()];
    let mut stack = vec![0usize];
    let mut reachable = 0usize;
    while let Some(index) = stack.pop() {
        if seen[index] {
            return Err(SnapshotError::InvalidNode);
        }
        seen[index] = true;
        let Some(node) = slots[index].as_ref() else {
            return Err(SnapshotError::InvalidNode);
        };
        reachable += 1;
        for child_id in node.children.values() {
            let child_index = (child_id.0 as usize)
                .checked_sub(1)
                .ok_or(SnapshotError::InvalidNode)?;
            if child_index >= slots.len() || slots[child_index].is_none() {
                return Err(SnapshotError::InvalidNode);
            }
            stack.push(child_index);
        }
    }
    if reachable != live_count {
        return Err(SnapshotError::InvalidNode);
    }

    Ok(Vfs {
        slots,
        used_nodes: live_count,
        total_bytes: seen_total,
    })
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], SnapshotError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(SnapshotError::InvalidPayload)?;
        if end > self.data.len() {
            return Err(SnapshotError::InvalidPayload);
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, SnapshotError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, SnapshotError> {
        let bytes = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, SnapshotError> {
        let bytes = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FsError, ROOT_ID};

    fn header(payload: &[u8], node_count: u32, total_bytes: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&node_count.to_le_bytes());
        out.extend_from_slice(&total_bytes.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32_ieee(payload).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn node_bytes(kind: u8, parent: u32, name: &str, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(kind);
        out.extend_from_slice(&parent.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        if kind == 2 {
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_ieee(b""), 0);
        // Flipping the final bit of a one-byte message must change the CRC.
        assert_ne!(crc32_ieee(b"a"), crc32_ieee(b"b"));
    }

    #[test]
    fn encode_decode_empty_fs_roundtrip() {
        let fs = Vfs::new();
        let bytes = snapshot_encode(&fs).unwrap();
        assert_eq!(&bytes[..8], SNAPSHOT_MAGIC);
        let decoded = snapshot_decode(&bytes).unwrap();
        assert_eq!(decoded.node_count(), 1);
        assert_eq!(decoded.total_bytes(), 0);
        assert_eq!(decoded.list(ROOT_ID).unwrap(), vec![]);
        assert_eq!(decoded.kind(ROOT_ID), Some(NodeKind::Directory));
        assert_eq!(decoded.parent(ROOT_ID).unwrap(), None);
        assert_eq!(snapshot_encode(&decoded).unwrap(), bytes);
    }

    #[test]
    fn roundtrip_nested_dirs_and_files_preserves_ids() {
        let mut fs = Vfs::new();
        let docs = fs.mkdir(ROOT_ID, "docs").unwrap();
        let sub = fs.mkdir(docs, "sub").unwrap();
        let hello = fs.create_file(docs, "hello.txt").unwrap();
        let empty = fs.create_file(sub, "empty.bin").unwrap();
        let root_file = fs.create_file(ROOT_ID, "root.dat").unwrap();
        fs.write_file(hello, 0, b"hello world").unwrap();
        fs.write_file(hello, 6, b"alphex").unwrap();
        fs.write_file(root_file, 2, &[1, 2, 3]).unwrap();

        let bytes = snapshot_encode(&fs).unwrap();
        let decoded = snapshot_decode(&bytes).unwrap();
        assert_eq!(decoded.node_count(), fs.node_count());
        assert_eq!(decoded.total_bytes(), fs.total_bytes());
        assert_eq!(decoded.kind(docs), Some(NodeKind::Directory));
        assert_eq!(decoded.kind(hello), Some(NodeKind::File));
        assert_eq!(decoded.parent(hello).unwrap(), Some(docs));
        assert_eq!(decoded.read_file(hello).unwrap(), b"hello alphex");
        assert_eq!(decoded.read_file(empty).unwrap(), b"");
        assert_eq!(decoded.read_file(root_file).unwrap(), &[0, 0, 1, 2, 3]);
        assert_eq!(decoded.parent(root_file).unwrap(), Some(ROOT_ID));
        assert_eq!(
            decoded.list(sub).unwrap(),
            vec![(String::from("empty.bin"), NodeKind::File)]
        );
        assert_eq!(
            decoded.list(docs).unwrap(),
            vec![
                (String::from("hello.txt"), NodeKind::File),
                (String::from("sub"), NodeKind::Directory),
            ]
        );
        // Deterministic output and encoding of decoded state match exactly.
        assert_eq!(snapshot_encode(&decoded).unwrap(), bytes);
    }

    #[test]
    fn roundtrip_preserves_holes_and_slot_reuse() {
        let mut fs = Vfs::new();
        let a = fs.mkdir(ROOT_ID, "a").unwrap();
        let b = fs.mkdir(a, "b").unwrap();
        // `c` takes id 4 while slot 3 is still occupied; removing the empty
        // directory `b` afterwards leaves a hole at id 3.
        let c = fs.mkdir(ROOT_ID, "c").unwrap();
        fs.remove(b).unwrap();
        assert_eq!(fs.node_count(), 3);
        assert_eq!(c, NodeId(4));

        let bytes = snapshot_encode(&fs).unwrap();
        let mut decoded = snapshot_decode(&bytes).unwrap();
        assert_eq!(decoded.node_count(), 3);
        assert_eq!(decoded.kind(NodeId(3)), None);
        assert_eq!(decoded.kind(c), Some(NodeKind::Directory));
        assert_eq!(decoded.parent(c).unwrap(), Some(ROOT_ID));
        // The freed id 3 slot is still reused after decoding.
        let reused = decoded.create_file(a, "reused").unwrap();
        assert_eq!(reused, NodeId(3));
    }

    #[test]
    fn decoded_total_bytes_and_mutation_still_work() {
        let mut fs = Vfs::new();
        let f = fs.create_file(ROOT_ID, "f").unwrap();
        fs.write_file(f, 0, b"abcdef").unwrap();
        let bytes = snapshot_encode(&fs).unwrap();
        let mut decoded = snapshot_decode(&bytes).unwrap();
        assert_eq!(decoded.total_bytes(), 6);

        decoded.write_file(f, 6, b"gh").unwrap();
        assert_eq!(decoded.read_file(f).unwrap(), b"abcdefgh");
        assert_eq!(decoded.total_bytes(), 8);

        decoded.write_file(f, 0, b"Z").unwrap();
        assert_eq!(decoded.read_file(f).unwrap(), b"Zbcdefgh");
        assert_eq!(decoded.total_bytes(), 8);

        decoded.remove(f).unwrap();
        assert_eq!(decoded.total_bytes(), 0);
        assert_eq!(decoded.node_count(), 1);
        assert_eq!(decoded.read_file(f), Err(FsError::NotFound));

        // Quota is still enforced after decode.
        let g = decoded.create_file(ROOT_ID, "g").unwrap();
        assert_eq!(
            decoded.write_file(g, MAX_FILE_BYTES, b"x"),
            Err(FsError::QuotaExceeded)
        );
    }

    #[test]
    fn bad_magic_rejected() {
        let mut bytes = snapshot_encode(&Vfs::new()).unwrap();
        bytes[0] ^= 0xFF;
        assert_eq!(snapshot_decode(&bytes).err(), Some(SnapshotError::BadMagic));
    }

    #[test]
    fn bad_version_rejected() {
        let mut bytes = snapshot_encode(&Vfs::new()).unwrap();
        bytes[8..10].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            snapshot_decode(&bytes).err(),
            Some(SnapshotError::UnsupportedVersion)
        );
    }

    #[test]
    fn truncated_at_every_prefix_length_is_rejected_without_panic() {
        let mut fs = Vfs::new();
        let d = fs.mkdir(ROOT_ID, "dir").unwrap();
        let f = fs.create_file(d, "file").unwrap();
        fs.write_file(f, 0, b"payload").unwrap();
        let bytes = snapshot_encode(&fs).unwrap();
        assert!(bytes.len() > HEADER_SIZE);

        for len in 0..bytes.len() {
            assert!(
                snapshot_decode(&bytes[..len]).is_err(),
                "prefix of length {len} must be rejected"
            );
        }
        assert!(snapshot_decode(&bytes).is_ok());
    }

    #[test]
    fn bad_checksum_rejected_on_payload_flip() {
        let mut fs = Vfs::new();
        let f = fs.create_file(ROOT_ID, "f").unwrap();
        fs.write_file(f, 0, b"hello").unwrap();
        let bytes = snapshot_encode(&fs).unwrap();

        let mut flipped = bytes.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 0x01;
        assert_eq!(snapshot_decode(&flipped).err(), Some(SnapshotError::BadChecksum));

        let mut flipped_header = bytes.clone();
        flipped_header[22] ^= 0x80;
        assert_eq!(
            snapshot_decode(&flipped_header).err(),
            Some(SnapshotError::BadChecksum)
        );
    }

    #[test]
    fn trailing_and_missing_bytes_rejected() {
        let bytes = snapshot_encode(&Vfs::new()).unwrap();

        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(
            snapshot_decode(&trailing).err(),
            Some(SnapshotError::InvalidPayload)
        );

        let mut missing = bytes.clone();
        missing.pop();
        assert_eq!(snapshot_decode(&missing).err(), Some(SnapshotError::Truncated));

        // Header claims a larger payload than present.
        let mut bad_len = bytes.clone();
        bad_len[18..22].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        assert!(snapshot_decode(&bad_len).is_err());
    }

    #[test]
    fn oversize_input_and_header_rejected() {
        let huge = vec![0u8; MAX_SNAPSHOT_BYTES + 1];
        assert_eq!(snapshot_decode(&huge).err(), Some(SnapshotError::TooLarge));

        let mut bytes = snapshot_encode(&Vfs::new()).unwrap();
        bytes[18..22].copy_from_slice(&(MAX_SNAPSHOT_BYTES as u32).to_le_bytes());
        assert_eq!(snapshot_decode(&bytes).err(), Some(SnapshotError::TooLarge));

        let mut payload = vec![0u8; MAX_SNAPSHOT_BYTES];
        payload[0] = 1;
        let bytes = header(&payload, 1, 0);
        assert_eq!(snapshot_decode(&bytes).err(), Some(SnapshotError::TooLarge));
    }

    #[test]
    fn node_count_bounds_enforced() {
        let mut payload = Vec::new();
        payload.push(1);
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&0u16.to_le_bytes());

        let zero = header(&payload, 0, 0);
        assert_eq!(snapshot_decode(&zero).err(), Some(SnapshotError::InvalidPayload));

        let too_many = header(&payload, (MAX_NODES + 1) as u32, 0);
        assert_eq!(snapshot_decode(&too_many).err(), Some(SnapshotError::TooManyNodes));
    }

    #[test]
    fn invalid_node_semantics_rejected() {
        // Wrong kind byte.
        let mut payload = vec![9u8];
        assert_eq!(
            snapshot_decode(&header(&payload, 1, 0)).err(),
            Some(SnapshotError::InvalidPayload)
        );

        // Root must be a directory with parent 0 and empty name.
        payload = node_bytes(2, 0, "", b"");
        assert_eq!(
            snapshot_decode(&header(&payload, 1, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );
        payload = node_bytes(1, 0, "/", b"");
        assert_eq!(
            snapshot_decode(&header(&payload, 1, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );

        // Parent must exist as a directory and have a smaller id.
        let mut p = node_bytes(1, 0, "", b"");
        p.extend_from_slice(&node_bytes(2, 1, "file", b""));
        p.extend_from_slice(&node_bytes(1, 2, "child", b""));
        assert_eq!(
            snapshot_decode(&header(&p, 3, 0)).err(),
            Some(SnapshotError::InvalidNode),
            "file cannot be a parent"
        );

        let mut bad_parent = node_bytes(1, 0, "", b"");
        bad_parent.extend_from_slice(&node_bytes(1, 2, "child", b""));
        assert_eq!(
            snapshot_decode(&header(&bad_parent, 2, 0)).err(),
            Some(SnapshotError::InvalidNode),
            "forward/self parent reference must fail"
        );

        let mut bad_name = node_bytes(1, 0, "", b"");
        bad_name.extend_from_slice(&node_bytes(1, 1, "..", b""));
        assert_eq!(
            snapshot_decode(&header(&bad_name, 2, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );

        let mut slash_name = node_bytes(1, 0, "", b"");
        slash_name.extend_from_slice(&node_bytes(1, 1, "a/b", b""));
        assert_eq!(
            snapshot_decode(&header(&slash_name, 2, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );

        let mut dup = node_bytes(1, 0, "", b"");
        dup.extend_from_slice(&node_bytes(2, 1, "same", b""));
        dup.extend_from_slice(&node_bytes(2, 1, "same", b""));
        assert_eq!(
            snapshot_decode(&header(&dup, 3, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );

        // Invalid UTF-8 in a name.
        let mut bad_utf8 = vec![1u8];
        bad_utf8.extend_from_slice(&0u32.to_le_bytes());
        bad_utf8.extend_from_slice(&1u16.to_le_bytes());
        bad_utf8.push(0xFF);
        assert_eq!(
            snapshot_decode(&header(&bad_utf8, 1, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );
    }

    #[test]
    fn quotas_and_total_bytes_validated_on_decode() {
        // File data length above per-file cap.
        let mut payload = node_bytes(1, 0, "", b"");
        payload.push(2);
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&1u16.to_le_bytes());
        payload.push(b'f');
        payload.extend_from_slice(&((MAX_FILE_BYTES + 1) as u32).to_le_bytes());
        assert_eq!(
            snapshot_decode(&header(&payload, 2, 0)).err(),
            Some(SnapshotError::QuotaExceeded)
        );

        // Header total_bytes above total quota.
        let mut root = node_bytes(1, 0, "", b"");
        root.extend_from_slice(&node_bytes(2, 1, "f", b"ab"));
        assert_eq!(
            snapshot_decode(&header(&root, 2, (MAX_TOTAL_BYTES + 1) as u32)).err(),
            Some(SnapshotError::QuotaExceeded)
        );

        // Header total_bytes does not match payload file lengths.
        assert_eq!(
            snapshot_decode(&header(&root, 2, 1)).err(),
            Some(SnapshotError::InvalidPayload)
        );
        let decoded = snapshot_decode(&header(&root, 2, 2)).unwrap();
        assert_eq!(decoded.total_bytes(), 2);
        assert_eq!(decoded.read_file(NodeId(2)).unwrap(), b"ab");
    }

    #[test]
    fn deterministic_fuzz_never_panics() {
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as u32
        };

        for _ in 0..500 {
            let len = (next() % 300) as usize;
            let mut buf = Vec::with_capacity(len);
            for _ in 0..len {
                buf.push((next() & 0xFF) as u8);
            }
            let _ = snapshot_decode(&buf);
        }

        // Mutate a valid snapshot across many positions and bit flips.
        let mut fs = Vfs::new();
        let d = fs.mkdir(ROOT_ID, "d").unwrap();
        let f = fs.create_file(d, "f").unwrap();
        fs.write_file(f, 0, b"mutation target").unwrap();
        let valid = snapshot_encode(&fs).unwrap();
        for _ in 0..500 {
            let mut buf = valid.clone();
            let pos = (next() as usize) % buf.len();
            buf[pos] ^= 1u8 << (next() % 8);
            let _ = snapshot_decode(&buf);
        }

        // Random bytes with a valid magic prefix must also be handled.
        for _ in 0..200 {
            let mut buf = SNAPSHOT_MAGIC.to_vec();
            let extra = (next() % 80) as usize;
            for _ in 0..extra {
                buf.push((next() & 0xFF) as u8);
            }
            let _ = snapshot_decode(&buf);
        }
    }

    #[test]
    fn maximal_legal_fs_encodes_within_snapshot_bound() {
        let mut fs = Vfs::new();
        let chunk = vec![0xAAu8; MAX_FILE_BYTES];
        for i in 0..(MAX_TOTAL_BYTES / MAX_FILE_BYTES) {
            let f = fs.create_file(ROOT_ID, &format!("f{i}")).unwrap();
            fs.write_file(f, 0, &chunk).unwrap();
        }
        assert_eq!(fs.total_bytes(), MAX_TOTAL_BYTES);
        let bytes = snapshot_encode(&fs).unwrap();
        assert!(bytes.len() <= MAX_SNAPSHOT_BYTES);
        assert_eq!(snapshot_decode(&bytes).unwrap().total_bytes(), MAX_TOTAL_BYTES);

        // The public API cannot exceed MAX_SNAPSHOT_BYTES because quotas cap
        // file data at 256 KiB and node names at 128 * 255 bytes, while a
        // single file is capped at 64 KiB. Exercise the encoder's guard using
        // an inconsistent in-crate Vfs (40 x 64 KiB files, total_bytes = 0) so
        // that the per-file cap passes and only the snapshot size cap triggers.
        let mut oversized = Vfs::new();
        for i in 0..40 {
            let name = format!("big{i}");
            let id = NodeId((i + 2) as u32);
            oversized.slots[0]
                .as_mut()
                .unwrap()
                .children
                .insert(name.clone(), id);
            oversized.slots.push(Some(Node {
                kind: NodeKind::File,
                parent: Some(ROOT_ID),
                name,
                children: BTreeMap::new(),
                data: vec![0x55; MAX_FILE_BYTES],
            }));
        }
        oversized.used_nodes = oversized.slots.len();
        oversized.total_bytes = 0;
        assert_eq!(snapshot_encode(&oversized), Err(SnapshotError::TooLarge));
    }

    #[test]
    fn roundtrip_parent_id_greater_than_child_after_slot_reuse() {
        let mut fs = Vfs::new();
        let early = fs.mkdir(ROOT_ID, "early").unwrap();
        assert_eq!(early, NodeId(2));
        let parent = fs.mkdir(ROOT_ID, "parent").unwrap();
        assert_eq!(parent, NodeId(3));
        // Free slot 2 so a new child of id-3 `parent` reuses id 2.
        fs.remove(early).unwrap();
        let child = fs.create_file(parent, "child").unwrap();
        assert_eq!(child, NodeId(2));
        assert!(child.0 < parent.0);
        fs.write_file(child, 0, b"payload").unwrap();

        let bytes = snapshot_encode(&fs).unwrap();
        let mut decoded = snapshot_decode(&bytes).unwrap();
        assert_eq!(decoded.node_count(), fs.node_count());
        assert_eq!(decoded.total_bytes(), fs.total_bytes());
        assert_eq!(decoded.parent(child).unwrap(), Some(parent));
        assert_eq!(decoded.parent(parent).unwrap(), Some(ROOT_ID));
        assert_eq!(decoded.read_file(child).unwrap(), b"payload");
        assert_eq!(
            decoded.list(parent).unwrap(),
            vec![(String::from("child"), NodeKind::File)]
        );
        assert_eq!(snapshot_encode(&decoded).unwrap(), bytes);

        // The decoded filesystem remains fully mutable with the reused layout.
        let sibling = decoded.create_file(parent, "sibling").unwrap();
        assert_eq!(sibling, NodeId(4));
        assert_eq!(decoded.list(parent).unwrap().len(), 2);
    }

    #[test]
    fn forward_parent_links_must_form_a_single_rooted_tree() {
        // Two directories referencing each other but disconnected from root.
        let mut cycle = node_bytes(1, 0, "", b"");
        cycle.extend_from_slice(&node_bytes(1, 3, "a", b""));
        cycle.extend_from_slice(&node_bytes(1, 2, "b", b""));
        assert_eq!(
            snapshot_decode(&header(&cycle, 3, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );

        // Parent reference to a missing/out-of-range node id.
        let mut missing = node_bytes(1, 0, "", b"");
        missing.extend_from_slice(&node_bytes(1, 99, "orphan", b""));
        assert_eq!(
            snapshot_decode(&header(&missing, 2, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );

        // Parent reference to a freed (empty) slot.
        let mut empty_parent = node_bytes(1, 0, "", b"");
        empty_parent.push(0); // id 2 is an empty slot
        empty_parent.extend_from_slice(&node_bytes(2, 2, "orphan", b""));
        assert_eq!(
            snapshot_decode(&header(&empty_parent, 3, 0)).err(),
            Some(SnapshotError::InvalidNode)
        );
    }

    #[test]
    fn snapshot_error_display_and_error_trait() {
        let errors = [
            SnapshotError::BadMagic,
            SnapshotError::UnsupportedVersion,
            SnapshotError::TooLarge,
            SnapshotError::Truncated,
            SnapshotError::BadChecksum,
            SnapshotError::InvalidPayload,
            SnapshotError::InvalidNode,
            SnapshotError::TooManyNodes,
            SnapshotError::QuotaExceeded,
        ];
        for err in errors {
            assert!(!err.to_string().is_empty());
            let dyn_err: &dyn std::error::Error = &err;
            assert!(!dyn_err.to_string().is_empty());
        }
    }
}
