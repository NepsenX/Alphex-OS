//! Split virtqueue model for virtio (legacy/modern split rings).
//!
//! This module models the byte layouts and index rules of a split virtqueue:
//! descriptor table, available ring and used ring. It performs no device I/O,
//! no DMA and no MMIO. Callers provide raw byte slices representing the rings
//! and receive validated descriptors/elements or typed errors.
//!
//! Hardware-facing limits: indirect descriptor tables are parsed only enough
//! to reject them in chain walking ([`VirtioError::UnsupportedIndirect`]);
//! notification/suppression feature negotiation, endianness conversion beyond
//! little-endian, device status, feature bits, and packed rings are not
//! modeled.

/// Descriptor flag: next descriptor exists in the chain.
pub const VIRTQ_DESC_F_NEXT: u16 = 1;
/// Descriptor flag: buffer is device-writable.
pub const VIRTQ_DESC_F_WRITE: u16 = 2;
/// Descriptor flag: descriptor refers to an indirect table.
pub const VIRTQ_DESC_F_INDIRECT: u16 = 4;
/// All defined descriptor flag bits.
pub const VIRTQ_DESC_VALID_FLAGS: u16 = VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE | VIRTQ_DESC_F_INDIRECT;

/// Fixed size of a split virtqueue descriptor in bytes.
pub const DESCRIPTOR_SIZE: usize = 16;
/// Maximum queue size supported by the virtio split virtqueue model.
pub const MAX_QUEUE_SIZE: u16 = 32768;
/// Maximum number of descriptors walked in a single chain.
pub const MAX_CHAIN_LEN: usize = 64;

/// Required alignment of the descriptor table physical address.
pub const DESC_TABLE_ALIGN: u64 = 16;
/// Required alignment of the available ring physical address.
pub const AVAIL_RING_ALIGN: u64 = 2;
/// Required alignment of the used ring physical address.
pub const USED_RING_ALIGN: u64 = 4;

/// Bytes in the available ring header (flags + idx).
pub const AVAIL_HEADER_SIZE: u64 = 4;
/// Bytes in the used ring header (flags + idx).
pub const USED_HEADER_SIZE: u64 = 4;
/// Size of one available-ring element (u16 head index).
pub const AVAIL_ELEMENT_SIZE: u64 = 2;
/// Size of one used-ring element (u32 id + u32 len).
pub const USED_ELEMENT_SIZE: u64 = 8;
/// Optional event-suppression field trailing each ring.
pub const EVENT_FIELD_SIZE: u64 = 2;

/// Errors produced by virtqueue layout/ring/chain validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VirtioError {
    /// Queue size must not be zero.
    QueueSizeZero,
    /// Queue size must be a power of two.
    QueueSizeNotPowerOfTwo,
    /// Queue size exceeds [`MAX_QUEUE_SIZE`].
    QueueSizeTooLarge,
    /// Descriptor table address is not 16-byte aligned.
    MisalignedDescriptorTable,
    /// Available ring address is not 2-byte aligned.
    MisalignedAvailRing,
    /// Used ring address is not 4-byte aligned.
    MisalignedUsedRing,
    /// A ring/table region address calculation overflowed `u64` or `usize`.
    AddressOverflow,
    /// A descriptor buffer address + length overflowed `u64`.
    BufferOverflow,
    /// Descriptor contains reserved flag bits or forbidden flag combination.
    InvalidDescriptorFlags,
    /// Descriptor index is outside the queue size.
    DescriptorOutOfRange,
    /// Descriptor table byte slice is too short for the queue size.
    DescriptorTableTruncated,
    /// Available ring flags contain reserved bits.
    InvalidAvailFlags,
    /// Available ring byte slice is too short for the queue size.
    AvailRingTruncated,
    /// Available ring slot index is outside the queue size.
    AvailSlotOutOfRange,
    /// Available ring head index is outside the queue size.
    AvailHeadOutOfRange,
    /// Used ring flags contain reserved bits.
    InvalidUsedFlags,
    /// Used ring byte slice is too short for the queue size.
    UsedRingTruncated,
    /// Used ring slot index is outside the queue size.
    UsedSlotOutOfRange,
    /// Used ring element id is outside the queue size.
    UsedIdOutOfRange,
    /// Descriptor chain exceeds [`MAX_CHAIN_LEN`] descriptors.
    ChainTooDeep,
    /// Descriptor chain loops back to an already visited descriptor.
    ChainCycle,
    /// Descriptor `next` index is outside the queue size.
    ChainNextOutOfRange,
    /// A readable descriptor appears after a device-writable descriptor.
    ChainWriteOrder,
    /// Indirect descriptor chain is not supported by this model.
    UnsupportedIndirect,
}

/// Validates a split virtqueue size (`1..=32768`, power of two).
pub fn validate_queue_size(size: u16) -> Result<(), VirtioError> {
    if size == 0 {
        return Err(VirtioError::QueueSizeZero);
    }
    if size > MAX_QUEUE_SIZE {
        return Err(VirtioError::QueueSizeTooLarge);
    }
    if !size.is_power_of_two() {
        return Err(VirtioError::QueueSizeNotPowerOfTwo);
    }
    Ok(())
}

/// Validated split virtqueue physical layout (sizes and alignments only).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueLayout {
    pub size: u16,
    pub desc_addr: u64,
    pub avail_addr: u64,
    pub used_addr: u64,
    pub desc_bytes: u64,
    pub avail_bytes: u64,
    pub used_bytes: u64,
}

impl QueueLayout {
    /// Descriptor table size in bytes (`16 * size`).
    pub fn desc_table_bytes(size: u16) -> Result<u64, VirtioError> {
        validate_queue_size(size)?;
        (size as u64)
            .checked_mul(DESCRIPTOR_SIZE as u64)
            .ok_or(VirtioError::AddressOverflow)
    }

    /// Available ring size in bytes (`4 + 2*size + 2` event field).
    pub fn avail_ring_bytes(size: u16) -> Result<u64, VirtioError> {
        validate_queue_size(size)?;
        (size as u64)
            .checked_mul(AVAIL_ELEMENT_SIZE)
            .and_then(|n| n.checked_add(AVAIL_HEADER_SIZE))
            .and_then(|n| n.checked_add(EVENT_FIELD_SIZE))
            .ok_or(VirtioError::AddressOverflow)
    }

    /// Used ring size in bytes (`4 + 8*size + 2` event field).
    pub fn used_ring_bytes(size: u16) -> Result<u64, VirtioError> {
        validate_queue_size(size)?;
        (size as u64)
            .checked_mul(USED_ELEMENT_SIZE)
            .and_then(|n| n.checked_add(USED_HEADER_SIZE))
            .and_then(|n| n.checked_add(EVENT_FIELD_SIZE))
            .ok_or(VirtioError::AddressOverflow)
    }

    /// Validates queue size, ring alignments and all region end addresses.
    pub fn new(
        size: u16,
        desc_addr: u64,
        avail_addr: u64,
        used_addr: u64,
    ) -> Result<Self, VirtioError> {
        let desc_bytes = Self::desc_table_bytes(size)?;
        let avail_bytes = Self::avail_ring_bytes(size)?;
        let used_bytes = Self::used_ring_bytes(size)?;
        if desc_addr % DESC_TABLE_ALIGN != 0 {
            return Err(VirtioError::MisalignedDescriptorTable);
        }
        if avail_addr % AVAIL_RING_ALIGN != 0 {
            return Err(VirtioError::MisalignedAvailRing);
        }
        if used_addr % USED_RING_ALIGN != 0 {
            return Err(VirtioError::MisalignedUsedRing);
        }
        desc_addr
            .checked_add(desc_bytes)
            .ok_or(VirtioError::AddressOverflow)?;
        avail_addr
            .checked_add(avail_bytes)
            .ok_or(VirtioError::AddressOverflow)?;
        used_addr
            .checked_add(used_bytes)
            .ok_or(VirtioError::AddressOverflow)?;
        Ok(QueueLayout {
            size,
            desc_addr,
            avail_addr,
            used_addr,
            desc_bytes,
            avail_bytes,
            used_bytes,
        })
    }

    /// Exclusive end address of the descriptor table.
    pub fn desc_end(&self) -> u64 {
        self.desc_addr.saturating_add(self.desc_bytes)
    }

    /// Exclusive end address of the available ring.
    pub fn avail_end(&self) -> u64 {
        self.avail_addr.saturating_add(self.avail_bytes)
    }

    /// Exclusive end address of the used ring.
    pub fn used_end(&self) -> u64 {
        self.used_addr.saturating_add(self.used_bytes)
    }
}

fn read_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let s = bytes.get(off..end)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let s = bytes.get(off..end)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(bytes: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    let s = bytes.get(off..end)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

/// A single validated split-virtqueue descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Descriptor {
    pub addr: u64,
    pub len: u32,
    pub flags: u16,
    pub next: u16,
}

impl Descriptor {
    /// Parses one 16-byte descriptor from the start of `bytes`.
    ///
    /// Rejects reserved flag bits, the forbidden `NEXT|INDIRECT` combination,
    /// and a buffer range (`addr + len`) that overflows `u64`.
    pub fn parse(bytes: &[u8]) -> Result<Self, VirtioError> {
        let b = bytes
            .get(0..DESCRIPTOR_SIZE)
            .ok_or(VirtioError::DescriptorTableTruncated)?;
        let addr = read_u64(b, 0).ok_or(VirtioError::DescriptorTableTruncated)?;
        let len = read_u32(b, 8).ok_or(VirtioError::DescriptorTableTruncated)?;
        let flags = read_u16(b, 12).ok_or(VirtioError::DescriptorTableTruncated)?;
        let next = read_u16(b, 14).ok_or(VirtioError::DescriptorTableTruncated)?;
        if flags & !VIRTQ_DESC_VALID_FLAGS != 0 {
            return Err(VirtioError::InvalidDescriptorFlags);
        }
        if flags & VIRTQ_DESC_F_INDIRECT != 0 && flags & VIRTQ_DESC_F_NEXT != 0 {
            return Err(VirtioError::InvalidDescriptorFlags);
        }
        addr.checked_add(len as u64)
            .ok_or(VirtioError::BufferOverflow)?;
        Ok(Descriptor {
            addr,
            len,
            flags,
            next,
        })
    }

    /// Returns `true` when [`VIRTQ_DESC_F_NEXT`] is set.
    pub fn has_next(&self) -> bool {
        self.flags & VIRTQ_DESC_F_NEXT != 0
    }

    /// Returns `true` when [`VIRTQ_DESC_F_WRITE`] is set.
    pub fn is_write(&self) -> bool {
        self.flags & VIRTQ_DESC_F_WRITE != 0
    }

    /// Returns `true` when [`VIRTQ_DESC_F_INDIRECT`] is set.
    pub fn is_indirect(&self) -> bool {
        self.flags & VIRTQ_DESC_F_INDIRECT != 0
    }

    /// Exclusive end address of the descriptor buffer, checked for overflow.
    pub fn buffer_end(&self) -> Result<u64, VirtioError> {
        self.addr
            .checked_add(self.len as u64)
            .ok_or(VirtioError::BufferOverflow)
    }
}

/// Validated descriptor table view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DescriptorTable<'a> {
    bytes: &'a [u8],
    size: u16,
}

impl<'a> DescriptorTable<'a> {
    /// Wraps a raw descriptor table for `size` descriptors.
    ///
    /// The slice must hold at least `16 * size` bytes and every descriptor's
    /// flags/buffer range are validated eagerly.
    pub fn new(bytes: &'a [u8], size: u16) -> Result<Self, VirtioError> {
        validate_queue_size(size)?;
        let needed = (size as usize)
            .checked_mul(DESCRIPTOR_SIZE)
            .ok_or(VirtioError::AddressOverflow)?;
        if bytes.len() < needed {
            return Err(VirtioError::DescriptorTableTruncated);
        }
        let table = DescriptorTable { bytes, size };
        for index in 0..size {
            table.get(index)?;
        }
        Ok(table)
    }

    /// Number of descriptors in the table.
    pub fn size(&self) -> u16 {
        self.size
    }

    /// Reads and validates the descriptor at `index`.
    pub fn get(&self, index: u16) -> Result<Descriptor, VirtioError> {
        if index >= self.size {
            return Err(VirtioError::DescriptorOutOfRange);
        }
        let off = (index as usize)
            .checked_mul(DESCRIPTOR_SIZE)
            .ok_or(VirtioError::AddressOverflow)?;
        let end = off
            .checked_add(DESCRIPTOR_SIZE)
            .ok_or(VirtioError::AddressOverflow)?;
        let chunk = self
            .bytes
            .get(off..end)
            .ok_or(VirtioError::DescriptorTableTruncated)?;
        Descriptor::parse(chunk)
    }
}

/// Validated, bounded descriptor chain summary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chain {
    pub head: u16,
    pub count: u16,
    /// Sum of all descriptor lengths in the chain.
    pub total_len: u64,
    /// Sum of lengths of device-readable descriptors.
    pub readable_bytes: u64,
    /// Sum of lengths of device-writable descriptors.
    pub writable_bytes: u64,
    indices: [u16; MAX_CHAIN_LEN],
}

impl Chain {
    /// Indices of the descriptors in visit order.
    pub fn indices(&self) -> &[u16] {
        &self.indices[..self.count as usize]
    }
}

/// Walks a descriptor chain starting at `head`.
///
/// Rejects out-of-range indices, indirect descriptors, chains longer than
/// [`MAX_CHAIN_LEN`], cycles, out-of-range `next` pointers, a device-writable
/// descriptor followed by a device-readable descriptor, and length-sum
/// overflow. The last descriptor must simply not carry `VIRTQ_DESC_F_NEXT`.
pub fn walk_chain(table: &DescriptorTable<'_>, head: u16) -> Result<Chain, VirtioError> {
    let mut chain = Chain {
        head,
        count: 0,
        total_len: 0,
        readable_bytes: 0,
        writable_bytes: 0,
        indices: [0; MAX_CHAIN_LEN],
    };
    let mut cursor = head;
    let mut saw_writable = false;
    loop {
        let count = chain.count as usize;
        if count >= MAX_CHAIN_LEN {
            return Err(VirtioError::ChainTooDeep);
        }
        if chain.indices[..count].contains(&cursor) {
            return Err(VirtioError::ChainCycle);
        }
        let desc = table.get(cursor)?;
        if desc.is_indirect() {
            return Err(VirtioError::UnsupportedIndirect);
        }
        if desc.is_write() {
            saw_writable = true;
        } else if saw_writable {
            return Err(VirtioError::ChainWriteOrder);
        }
        chain.total_len = chain
            .total_len
            .checked_add(desc.len as u64)
            .ok_or(VirtioError::BufferOverflow)?;
        if desc.is_write() {
            chain.writable_bytes = chain
                .writable_bytes
                .checked_add(desc.len as u64)
                .ok_or(VirtioError::BufferOverflow)?;
        } else {
            chain.readable_bytes = chain
                .readable_bytes
                .checked_add(desc.len as u64)
                .ok_or(VirtioError::BufferOverflow)?;
        }
        chain.indices[count] = cursor;
        chain.count += 1;
        if desc.has_next() {
            if desc.next >= table.size() {
                return Err(VirtioError::ChainNextOutOfRange);
            }
            cursor = desc.next;
        } else {
            break;
        }
    }
    Ok(chain)
}

/// Validated available ring view (split virtqueue driver -> device ring).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AvailRing<'a> {
    bytes: &'a [u8],
    size: u16,
}

impl<'a> AvailRing<'a> {
    /// Validates an available ring buffer for `size` queue entries.
    ///
    /// Requires at least `4 + 2*size + 2` bytes (header, ring, event field)
    /// and rejects reserved flag bits.
    pub fn new(bytes: &'a [u8], size: u16) -> Result<Self, VirtioError> {
        validate_queue_size(size)?;
        let flags = read_u16(bytes, 0).ok_or(VirtioError::AvailRingTruncated)?;
        if flags & !1 != 0 {
            return Err(VirtioError::InvalidAvailFlags);
        }
        let _idx = read_u16(bytes, 2).ok_or(VirtioError::AvailRingTruncated)?;
        let needed = (size as usize)
            .checked_mul(AVAIL_ELEMENT_SIZE as usize)
            .and_then(|n| n.checked_add(AVAIL_HEADER_SIZE as usize))
            .and_then(|n| n.checked_add(EVENT_FIELD_SIZE as usize))
            .ok_or(VirtioError::AddressOverflow)?;
        if bytes.len() < needed {
            return Err(VirtioError::AvailRingTruncated);
        }
        Ok(AvailRing { bytes, size })
    }

    /// Available ring flags (bit 0 = no interrupt).
    pub fn flags(&self) -> u16 {
        read_u16(self.bytes, 0).unwrap_or(0)
    }

    /// Available ring index (`idx`, free-running 16-bit counter).
    pub fn idx(&self) -> u16 {
        read_u16(self.bytes, 2).unwrap_or(0)
    }

    /// Reads the raw head index stored in `slot` without range-validating it.
    pub fn head_at_slot(&self, slot: u16) -> Result<u16, VirtioError> {
        if slot >= self.size {
            return Err(VirtioError::AvailSlotOutOfRange);
        }
        let off = (slot as usize)
            .checked_mul(AVAIL_ELEMENT_SIZE as usize)
            .and_then(|n| n.checked_add(AVAIL_HEADER_SIZE as usize))
            .ok_or(VirtioError::AddressOverflow)?;
        read_u16(self.bytes, off).ok_or(VirtioError::AvailRingTruncated)
    }

    /// Resolves a free-running `avail_idx` modulo queue size and validates the
    /// resulting head descriptor index is `< size`.
    pub fn head_for(&self, avail_idx: u16) -> Result<u16, VirtioError> {
        let slot = avail_idx % self.size;
        let head = self.head_at_slot(slot)?;
        if head >= self.size {
            return Err(VirtioError::AvailHeadOutOfRange);
        }
        Ok(head)
    }
}

/// One validated used-ring element.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsedElement {
    pub id: u32,
    pub len: u32,
}

/// Validated used ring view (split virtqueue device -> driver ring).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsedRing<'a> {
    bytes: &'a [u8],
    size: u16,
}

impl<'a> UsedRing<'a> {
    /// Validates a used ring buffer for `size` queue entries.
    ///
    /// Requires at least `4 + 8*size + 2` bytes (header, ring, event field)
    /// and rejects reserved flag bits.
    pub fn new(bytes: &'a [u8], size: u16) -> Result<Self, VirtioError> {
        validate_queue_size(size)?;
        let flags = read_u16(bytes, 0).ok_or(VirtioError::UsedRingTruncated)?;
        if flags & !1 != 0 {
            return Err(VirtioError::InvalidUsedFlags);
        }
        let _idx = read_u16(bytes, 2).ok_or(VirtioError::UsedRingTruncated)?;
        let needed = (size as usize)
            .checked_mul(USED_ELEMENT_SIZE as usize)
            .and_then(|n| n.checked_add(USED_HEADER_SIZE as usize))
            .and_then(|n| n.checked_add(EVENT_FIELD_SIZE as usize))
            .ok_or(VirtioError::AddressOverflow)?;
        if bytes.len() < needed {
            return Err(VirtioError::UsedRingTruncated);
        }
        Ok(UsedRing { bytes, size })
    }

    /// Used ring flags (bit 0 = no notify).
    pub fn flags(&self) -> u16 {
        read_u16(self.bytes, 0).unwrap_or(0)
    }

    /// Used ring index (`idx`, free-running 16-bit counter).
    pub fn idx(&self) -> u16 {
        read_u16(self.bytes, 2).unwrap_or(0)
    }

    /// Reads and validates the used element in `slot`.
    ///
    /// The element's descriptor id must be `< size`; `len` is the number of
    /// bytes written by the device and is carried as-is.
    pub fn entry(&self, slot: u16) -> Result<UsedElement, VirtioError> {
        if slot >= self.size {
            return Err(VirtioError::UsedSlotOutOfRange);
        }
        let off = (slot as usize)
            .checked_mul(USED_ELEMENT_SIZE as usize)
            .and_then(|n| n.checked_add(USED_HEADER_SIZE as usize))
            .ok_or(VirtioError::AddressOverflow)?;
        let id = read_u32(self.bytes, off).ok_or(VirtioError::UsedRingTruncated)?;
        let len = read_u32(self.bytes, off + 4).ok_or(VirtioError::UsedRingTruncated)?;
        if id >= self.size as u32 {
            return Err(VirtioError::UsedIdOutOfRange);
        }
        Ok(UsedElement { id, len })
    }

    /// Resolves a free-running `used_idx` modulo queue size and validates the
    /// element in that slot.
    pub fn entry_for(&self, used_idx: u16) -> Result<UsedElement, VirtioError> {
        let slot = used_idx % self.size;
        self.entry(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_desc(addr: u64, len: u32, flags: u16, next: u16) -> [u8; DESCRIPTOR_SIZE] {
        let mut d = [0u8; DESCRIPTOR_SIZE];
        d[0..8].copy_from_slice(&addr.to_le_bytes());
        d[8..12].copy_from_slice(&len.to_le_bytes());
        d[12..14].copy_from_slice(&flags.to_le_bytes());
        d[14..16].copy_from_slice(&next.to_le_bytes());
        d
    }

    fn build_desc_table(descs: &[[u8; DESCRIPTOR_SIZE]]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(descs.len() * DESCRIPTOR_SIZE);
        for d in descs {
            bytes.extend_from_slice(d);
        }
        bytes
    }

    fn build_avail(size: u16, flags: u16, idx: u16, ring: &[u16]) -> Vec<u8> {
        let mut bytes = vec![0u8; 6 + 2 * size as usize];
        bytes[0..2].copy_from_slice(&flags.to_le_bytes());
        bytes[2..4].copy_from_slice(&idx.to_le_bytes());
        for (slot, &head) in ring.iter().enumerate() {
            let off = 4 + slot * 2;
            bytes[off..off + 2].copy_from_slice(&head.to_le_bytes());
        }
        bytes
    }

    fn build_used(size: u16, flags: u16, idx: u16, elems: &[(u32, u32)]) -> Vec<u8> {
        let mut bytes = vec![0u8; 6 + 8 * size as usize];
        bytes[0..2].copy_from_slice(&flags.to_le_bytes());
        bytes[2..4].copy_from_slice(&idx.to_le_bytes());
        for (slot, &(id, len)) in elems.iter().enumerate() {
            let off = 4 + slot * 8;
            bytes[off..off + 4].copy_from_slice(&id.to_le_bytes());
            bytes[off + 4..off + 8].copy_from_slice(&len.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn queue_layout_valid_and_sizes() {
        let layout = QueueLayout::new(256, 0x1000, 0x2000, 0x3000).unwrap();
        assert_eq!(layout.size, 256);
        assert_eq!(layout.desc_bytes, 4096);
        assert_eq!(layout.avail_bytes, 4 + 512 + 2);
        assert_eq!(layout.used_bytes, 4 + 2048 + 2);
        assert_eq!(layout.desc_end(), 0x2000);
        assert_eq!(layout.avail_end(), 0x2206);
        assert_eq!(layout.used_end(), 0x3806);
        assert_eq!(QueueLayout::desc_table_bytes(1), Ok(16));
        assert_eq!(QueueLayout::avail_ring_bytes(1), Ok(8));
        assert_eq!(QueueLayout::used_ring_bytes(1), Ok(14));
    }

    #[test]
    fn queue_size_validation_rejects_zero_non_power_and_large() {
        assert_eq!(
            QueueLayout::new(0, 0x1000, 0x2000, 0x3000),
            Err(VirtioError::QueueSizeZero)
        );
        assert_eq!(
            QueueLayout::new(3, 0x1000, 0x2000, 0x3000),
            Err(VirtioError::QueueSizeNotPowerOfTwo)
        );
        assert_eq!(
            QueueLayout::new(1000, 0x1000, 0x2000, 0x3000),
            Err(VirtioError::QueueSizeNotPowerOfTwo)
        );
        assert_eq!(
            validate_queue_size(1),
            Ok(())
        );
        assert_eq!(
            validate_queue_size(MAX_QUEUE_SIZE),
            Ok(())
        );
        assert_eq!(
            validate_queue_size(65535),
            Err(VirtioError::QueueSizeTooLarge)
        );
        assert_eq!(
            validate_queue_size(40000),
            Err(VirtioError::QueueSizeTooLarge)
        );
        assert_eq!(
            validate_queue_size(0),
            Err(VirtioError::QueueSizeZero)
        );
    }

    #[test]
    fn queue_layout_rejects_misaligned_rings() {
        assert_eq!(
            QueueLayout::new(16, 0x1008, 0x2000, 0x3000),
            Err(VirtioError::MisalignedDescriptorTable)
        );
        assert_eq!(
            QueueLayout::new(16, 0x1000, 0x2001, 0x3000),
            Err(VirtioError::MisalignedAvailRing)
        );
        assert_eq!(
            QueueLayout::new(16, 0x1000, 0x2000, 0x3002),
            Err(VirtioError::MisalignedUsedRing)
        );
        // Alignments accepted.
        assert!(QueueLayout::new(16, 0x10, 0x2, 0x4).is_ok());
    }

    #[test]
    fn queue_layout_rejects_region_address_overflow() {
        assert_eq!(
            QueueLayout::new(256, u64::MAX - 15, 0x2000, 0x3000),
            Err(VirtioError::AddressOverflow)
        );
        assert_eq!(
            QueueLayout::new(256, 0x1000, u64::MAX - 3, 0x3000),
            Err(VirtioError::AddressOverflow)
        );
        assert_eq!(
            QueueLayout::new(256, 0x1000, 0x2000, u64::MAX - 7),
            Err(VirtioError::AddressOverflow)
        );
    }

    #[test]
    fn descriptor_parse_and_flags() {
        let bytes = encode_desc(0xDEAD_BEE0, 512, VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE, 3);
        let d = Descriptor::parse(&bytes).unwrap();
        assert_eq!(d.addr, 0xDEAD_BEE0);
        assert_eq!(d.len, 512);
        assert_eq!(d.flags, 3);
        assert_eq!(d.next, 3);
        assert!(d.has_next());
        assert!(d.is_write());
        assert!(!d.is_indirect());
        assert_eq!(d.buffer_end(), Ok(0xDEAD_BEE0 + 512));

        let reserved = encode_desc(0x1000, 8, 0x0008, 0);
        assert_eq!(
            Descriptor::parse(&reserved),
            Err(VirtioError::InvalidDescriptorFlags)
        );
        let indirect_next = encode_desc(0x1000, 16, VIRTQ_DESC_F_INDIRECT | VIRTQ_DESC_F_NEXT, 1);
        assert_eq!(
            Descriptor::parse(&indirect_next),
            Err(VirtioError::InvalidDescriptorFlags)
        );
        assert_eq!(
            Descriptor::parse(&bytes[..15]),
            Err(VirtioError::DescriptorTableTruncated)
        );
    }

    #[test]
    fn descriptor_buffer_overflow_rejected() {
        let bytes = encode_desc(u64::MAX - 3, 4, 0, 0);
        assert_eq!(
            Descriptor::parse(&bytes),
            Err(VirtioError::BufferOverflow)
        );
        let bytes = encode_desc(u64::MAX, 1, 0, 0);
        assert_eq!(
            Descriptor::parse(&bytes),
            Err(VirtioError::BufferOverflow)
        );
        let ok = encode_desc(u64::MAX - 3, 3, 0, 0);
        let d = Descriptor::parse(&ok).unwrap();
        assert_eq!(d.buffer_end(), Ok(u64::MAX));
    }

    #[test]
    fn descriptor_table_validation_and_bounds() {
        let descs = [
            encode_desc(0x1000, 16, VIRTQ_DESC_F_NEXT, 1),
            encode_desc(0x2000, 32, VIRTQ_DESC_F_WRITE, 0),
        ];
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 2).unwrap();
        assert_eq!(table.size(), 2);
        assert!(table.get(0).unwrap().has_next());
        assert_eq!(table.get(1).unwrap().addr, 0x2000);
        assert_eq!(
            table.get(2),
            Err(VirtioError::DescriptorOutOfRange)
        );
        assert_eq!(
            DescriptorTable::new(&bytes[..31], 2),
            Err(VirtioError::DescriptorTableTruncated)
        );
        // Invalid descriptor anywhere in the table is rejected eagerly.
        let bad = [descs[0], encode_desc(0x2000, 32, 0x8000, 0)];
        let bad_bytes = build_desc_table(&bad);
        assert_eq!(
            DescriptorTable::new(&bad_bytes, 2),
            Err(VirtioError::InvalidDescriptorFlags)
        );
    }

    #[test]
    fn chain_walk_valid_multi_descriptor() {
        let descs = [
            encode_desc(0x1000, 10, VIRTQ_DESC_F_NEXT, 1),
            encode_desc(0x2000, 20, VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE, 2),
            encode_desc(0x3000, 30, VIRTQ_DESC_F_WRITE, 0),
            encode_desc(0, 0, 0, 0),
        ];
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 4).unwrap();
        let chain = walk_chain(&table, 0).unwrap();
        assert_eq!(chain.head, 0);
        assert_eq!(chain.count, 3);
        assert_eq!(chain.indices(), &[0, 1, 2]);
        assert_eq!(chain.total_len, 60);
        assert_eq!(chain.readable_bytes, 10);
        assert_eq!(chain.writable_bytes, 50);
    }

    #[test]
    fn chain_walk_single_descriptor_and_nonzero_head() {
        let descs = [
            encode_desc(0x1000, 8, 0, 0),
            encode_desc(0x5000, 64, VIRTQ_DESC_F_WRITE, 0),
        ];
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 2).unwrap();
        let single = walk_chain(&table, 0).unwrap();
        assert_eq!(single.count, 1);
        assert_eq!(single.readable_bytes, 8);
        assert_eq!(single.writable_bytes, 0);
        let write_only = walk_chain(&table, 1).unwrap();
        assert_eq!(write_only.count, 1);
        assert_eq!(write_only.readable_bytes, 0);
        assert_eq!(write_only.writable_bytes, 64);
        assert_eq!(
            walk_chain(&table, 2),
            Err(VirtioError::DescriptorOutOfRange)
        );
    }

    #[test]
    fn chain_walk_rejects_cycle() {
        // Self loop.
        let self_loop = build_desc_table(&[encode_desc(0x1000, 8, VIRTQ_DESC_F_NEXT, 0)]);
        let table = DescriptorTable::new(&self_loop, 1).unwrap();
        assert_eq!(walk_chain(&table, 0), Err(VirtioError::ChainCycle));

        // Two-node loop 0 -> 1 -> 0.
        let two_loop = build_desc_table(&[
            encode_desc(0x1000, 8, VIRTQ_DESC_F_NEXT, 1),
            encode_desc(0x2000, 8, VIRTQ_DESC_F_NEXT, 0),
        ]);
        let table = DescriptorTable::new(&two_loop, 2).unwrap();
        assert_eq!(walk_chain(&table, 0), Err(VirtioError::ChainCycle));
    }

    #[test]
    fn chain_walk_rejects_too_deep_and_accepts_exact_bound() {
        // Exactly MAX_CHAIN_LEN descriptors must succeed.
        let mut exact = Vec::new();
        for i in 0..MAX_CHAIN_LEN {
            let is_last = i + 1 == MAX_CHAIN_LEN;
            let flags = if is_last { 0 } else { VIRTQ_DESC_F_NEXT };
            let next = if is_last { 0 } else { (i + 1) as u16 };
            exact.push(encode_desc(0x1000 + i as u64 * 16, 1, flags, next));
        }
        let bytes = build_desc_table(&exact);
        let table = DescriptorTable::new(&bytes, MAX_CHAIN_LEN as u16).unwrap();
        let ok = walk_chain(&table, 0).unwrap();
        assert_eq!(ok.count as usize, MAX_CHAIN_LEN);
        assert_eq!(ok.total_len, MAX_CHAIN_LEN as u64);

        // A 65-descriptor chain in a 128-entry table is too deep.
        let mut descs = vec![encode_desc(0, 0, 0, 0); 128];
        for i in 0..=MAX_CHAIN_LEN {
            let flags = if i == MAX_CHAIN_LEN { 0 } else { VIRTQ_DESC_F_NEXT };
            let next = if i == MAX_CHAIN_LEN { 0 } else { (i + 1) as u16 };
            descs[i] = encode_desc(0x1000 + i as u64 * 16, 1, flags, next);
        }
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 128).unwrap();
        assert_eq!(walk_chain(&table, 0), Err(VirtioError::ChainTooDeep));
    }

    #[test]
    fn chain_walk_rejects_next_out_of_range() {
        let descs = [encode_desc(0x1000, 8, VIRTQ_DESC_F_NEXT, 2)];
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 1).unwrap();
        assert_eq!(
            walk_chain(&table, 0),
            Err(VirtioError::ChainNextOutOfRange)
        );
    }

    #[test]
    fn chain_walk_rejects_write_then_read() {
        let descs = [
            encode_desc(0x1000, 8, VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE, 1),
            encode_desc(0x2000, 8, 0, 0),
        ];
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 2).unwrap();
        assert_eq!(
            walk_chain(&table, 0),
            Err(VirtioError::ChainWriteOrder)
        );
    }

    #[test]
    fn chain_walk_rejects_indirect_descriptor() {
        let descs = [encode_desc(0x1000, 16, VIRTQ_DESC_F_INDIRECT, 0)];
        let bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&bytes, 1).unwrap();
        assert_eq!(
            walk_chain(&table, 0),
            Err(VirtioError::UnsupportedIndirect)
        );
    }

    #[test]
    fn avail_ring_parses_and_resolves_wrapped_index() {
        let bytes = build_avail(4, 1, 0x0005, &[9, 2, 0, 3]);
        let ring = AvailRing::new(&bytes, 4).unwrap();
        assert_eq!(ring.flags(), 1);
        assert_eq!(ring.idx(), 5);
        assert_eq!(ring.head_at_slot(0), Ok(9));
        assert_eq!(ring.head_at_slot(3), Ok(3));
        // 5 % 4 = slot 1 -> head 2; 4 % 4 = slot 0 -> head 9 (out of range).
        assert_eq!(ring.head_for(5), Ok(2));
        assert_eq!(
            ring.head_for(4),
            Err(VirtioError::AvailHeadOutOfRange)
        );
        assert_eq!(
            ring.head_at_slot(4),
            Err(VirtioError::AvailSlotOutOfRange)
        );
    }

    #[test]
    fn avail_ring_rejects_bad_flags_and_truncation() {
        let bad_flags = build_avail(4, 0x0002, 0, &[0, 0, 0, 0]);
        assert_eq!(
            AvailRing::new(&bad_flags, 4),
            Err(VirtioError::InvalidAvailFlags)
        );
        let good = build_avail(4, 0, 0, &[0, 0, 0, 0]);
        let truncated = &good[..good.len() - 1];
        assert_eq!(
            AvailRing::new(truncated, 4),
            Err(VirtioError::AvailRingTruncated)
        );
        assert_eq!(
            AvailRing::new(&good[..3], 4),
            Err(VirtioError::AvailRingTruncated)
        );
        assert_eq!(
            AvailRing::new(&good, 3),
            Err(VirtioError::QueueSizeNotPowerOfTwo)
        );
    }

    #[test]
    fn used_ring_parses_and_validates_ids() {
        let bytes = build_used(4, 1, 0x0007, &[(0, 12), (1, 0), (2, 4096), (3, 7)]);
        let ring = UsedRing::new(&bytes, 4).unwrap();
        assert_eq!(ring.flags(), 1);
        assert_eq!(ring.idx(), 7);
        assert_eq!(ring.entry(0), Ok(UsedElement { id: 0, len: 12 }));
        assert_eq!(ring.entry(3), Ok(UsedElement { id: 3, len: 7 }));
        assert_eq!(ring.entry_for(7), Ok(UsedElement { id: 3, len: 7 }));
        assert_eq!(
            ring.entry(4),
            Err(VirtioError::UsedSlotOutOfRange)
        );

        let bad_id = build_used(4, 0, 1, &[(4, 8)]);
        let ring = UsedRing::new(&bad_id, 4).unwrap();
        assert_eq!(ring.entry(0), Err(VirtioError::UsedIdOutOfRange));
    }

    #[test]
    fn used_ring_rejects_bad_flags_and_truncation() {
        let bad_flags = build_used(4, 0x8000, 0, &[(0, 0)]);
        assert_eq!(
            UsedRing::new(&bad_flags, 4),
            Err(VirtioError::InvalidUsedFlags)
        );
        let good = build_used(4, 0, 0, &[(0, 0)]);
        assert_eq!(
            UsedRing::new(&good[..good.len() - 1], 4),
            Err(VirtioError::UsedRingTruncated)
        );
        assert_eq!(
            UsedRing::new(&good[..2], 4),
            Err(VirtioError::UsedRingTruncated)
        );
        assert_eq!(
            UsedRing::new(&good, 0),
            Err(VirtioError::QueueSizeZero)
        );
    }

    #[test]
    fn synthetic_split_queue_end_to_end_validation() {
        let size = 8u16;
        let layout = QueueLayout::new(size, 0x10000, 0x14000, 0x15000).unwrap();
        assert_eq!(layout.desc_bytes, 128);

        // Two chains: chain A at head 1 (read 64 + write 32), chain B at head 5.
        let mut descs = vec![encode_desc(0, 0, 0, 0); size as usize];
        descs[1] = encode_desc(0x20000, 64, VIRTQ_DESC_F_NEXT, 2);
        descs[2] = encode_desc(0x30000, 32, VIRTQ_DESC_F_WRITE, 0);
        descs[5] = encode_desc(0x40000, 128, VIRTQ_DESC_F_WRITE, 0);
        let desc_bytes = build_desc_table(&descs);
        let table = DescriptorTable::new(&desc_bytes, size).unwrap();

        let chain_a = walk_chain(&table, 1).unwrap();
        assert_eq!(chain_a.indices(), &[1, 2]);
        assert_eq!(chain_a.readable_bytes, 64);
        assert_eq!(chain_a.writable_bytes, 32);
        let chain_b = walk_chain(&table, 5).unwrap();
        assert_eq!(chain_b.indices(), &[5]);
        assert_eq!(chain_b.writable_bytes, 128);

        let avail_bytes = build_avail(size, 0, 2, &[1, 5, 0, 0, 0, 0, 0, 0]);
        let avail = AvailRing::new(&avail_bytes, size).unwrap();
        assert_eq!(avail.head_for(0), Ok(1));
        assert_eq!(avail.head_for(1), Ok(5));

        let used_bytes = build_used(size, 0, 1, &[(1, 32)]);
        let used = UsedRing::new(&used_bytes, size).unwrap();
        let elem = used.entry_for(0).unwrap();
        assert_eq!(elem, UsedElement { id: 1, len: 32 });
        assert!(walk_chain(&table, elem.id as u16).is_ok());
    }
}
