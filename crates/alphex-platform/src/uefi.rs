//! UEFI memory-map descriptor model.
//!
//! Decodes fixed-field UEFI memory descriptors from a raw byte buffer using
//! the firmware-reported descriptor stride, validates them and classifies
//! their memory types. This is a pure host-testable model: it does not call
//! UEFI boot services and does not implement a UEFI handoff.

/// UEFI memory descriptor type values (UEFI spec 2.x).
pub const MEMORY_TYPE_RESERVED: u32 = 0;
pub const MEMORY_TYPE_LOADER_CODE: u32 = 1;
pub const MEMORY_TYPE_LOADER_DATA: u32 = 2;
pub const MEMORY_TYPE_BOOT_SERVICES_CODE: u32 = 3;
pub const MEMORY_TYPE_BOOT_SERVICES_DATA: u32 = 4;
pub const MEMORY_TYPE_RUNTIME_SERVICES_CODE: u32 = 5;
pub const MEMORY_TYPE_RUNTIME_SERVICES_DATA: u32 = 6;
pub const MEMORY_TYPE_CONVENTIONAL: u32 = 7;
pub const MEMORY_TYPE_UNUSABLE: u32 = 8;
pub const MEMORY_TYPE_ACPI_RECLAIM: u32 = 9;
pub const MEMORY_TYPE_ACPI_NVS: u32 = 10;
pub const MEMORY_TYPE_MMIO: u32 = 11;
pub const MEMORY_TYPE_MMIO_PORT_SPACE: u32 = 12;
pub const MEMORY_TYPE_PAL_CODE: u32 = 13;
pub const MEMORY_TYPE_PERSISTENT: u32 = 14;
/// Largest defined standard memory type.
pub const MEMORY_TYPE_MAX: u32 = MEMORY_TYPE_PERSISTENT;

/// Size of the fixed portion of an EFI_MEMORY_DESCRIPTOR.
pub const DESCRIPTOR_MIN_SIZE: usize = 40;
/// UEFI page size (4 KiB).
pub const PAGE_SIZE: u64 = 4096;

/// Errors produced while parsing a UEFI memory map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryMapError {
    /// Stride is smaller than the 40-byte fixed descriptor layout.
    InvalidStride,
    /// Stride is not 8-byte aligned (the UEFI spec requires an aligned stride).
    MisalignedStride,
    /// Buffer length is zero or not a whole multiple of the stride.
    InvalidBufferLength,
    /// Descriptor type is outside the defined standard range.
    InvalidMemoryType,
    /// A descriptor has zero pages.
    ZeroPages,
    /// `physical_start + pages * PAGE_SIZE` overflowed `u64`.
    AddressOverflow,
}

/// Coarse classification of a UEFI memory type for kernel use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryClass {
    /// Conventional memory usable for general allocation.
    Usable,
    /// Boot-services/loader memory that becomes reclaimable after ExitBootServices.
    BootServices,
    /// Runtime-services memory that must stay mapped/untouched after handoff.
    Runtime,
    /// ACPI reclaimable memory (tables can be copied and then reused).
    AcpiReclaim,
    /// ACPI NVS memory that must be preserved across ACPI enable.
    AcpiNvs,
    /// Reserved, unusable, MMIO, PAL or persistent memory not used as ordinary RAM.
    Reserved,
}

/// Classifies a validated UEFI memory type.
pub fn classify_memory_type(memory_type: u32) -> Result<MemoryClass, MemoryMapError> {
    let class = match memory_type {
        MEMORY_TYPE_CONVENTIONAL => MemoryClass::Usable,
        MEMORY_TYPE_LOADER_CODE
        | MEMORY_TYPE_LOADER_DATA
        | MEMORY_TYPE_BOOT_SERVICES_CODE
        | MEMORY_TYPE_BOOT_SERVICES_DATA => MemoryClass::BootServices,
        MEMORY_TYPE_RUNTIME_SERVICES_CODE | MEMORY_TYPE_RUNTIME_SERVICES_DATA => {
            MemoryClass::Runtime
        }
        MEMORY_TYPE_ACPI_RECLAIM => MemoryClass::AcpiReclaim,
        MEMORY_TYPE_ACPI_NVS => MemoryClass::AcpiNvs,
        MEMORY_TYPE_RESERVED
        | MEMORY_TYPE_UNUSABLE
        | MEMORY_TYPE_MMIO
        | MEMORY_TYPE_MMIO_PORT_SPACE
        | MEMORY_TYPE_PAL_CODE
        | MEMORY_TYPE_PERSISTENT => MemoryClass::Reserved,
        _ => return Err(MemoryMapError::InvalidMemoryType),
    };
    Ok(class)
}

/// A validated UEFI memory descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryDescriptor {
    pub memory_type: u32,
    pub physical_start: u64,
    pub virtual_start: u64,
    pub number_of_pages: u64,
    pub attributes: u64,
}

impl MemoryDescriptor {
    /// Byte length covered by this descriptor (`pages * PAGE_SIZE`).
    pub fn byte_len(&self) -> Result<u64, MemoryMapError> {
        self.number_of_pages
            .checked_mul(PAGE_SIZE)
            .ok_or(MemoryMapError::AddressOverflow)
    }

    /// Exclusive end physical address, checked for overflow.
    pub fn physical_end(&self) -> Result<u64, MemoryMapError> {
        let len = self.byte_len()?;
        self.physical_start
            .checked_add(len)
            .ok_or(MemoryMapError::AddressOverflow)
    }

    /// Classification of `memory_type`.
    pub fn class(&self) -> Result<MemoryClass, MemoryMapError> {
        classify_memory_type(self.memory_type)
    }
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

fn decode_descriptor(chunk: &[u8], stride: usize) -> Result<MemoryDescriptor, MemoryMapError> {
    if chunk.len() < DESCRIPTOR_MIN_SIZE || stride < DESCRIPTOR_MIN_SIZE {
        return Err(MemoryMapError::InvalidStride);
    }
    let memory_type = read_u32(chunk, 0).ok_or(MemoryMapError::InvalidBufferLength)?;
    // Bytes 4..8 are padding in EFI_MEMORY_DESCRIPTOR.
    let physical_start = read_u64(chunk, 8).ok_or(MemoryMapError::InvalidBufferLength)?;
    let virtual_start = read_u64(chunk, 16).ok_or(MemoryMapError::InvalidBufferLength)?;
    let number_of_pages = read_u64(chunk, 24).ok_or(MemoryMapError::InvalidBufferLength)?;
    let attributes = read_u64(chunk, 32).ok_or(MemoryMapError::InvalidBufferLength)?;
    if classify_memory_type(memory_type).is_err() {
        return Err(MemoryMapError::InvalidMemoryType);
    }
    if number_of_pages == 0 {
        return Err(MemoryMapError::ZeroPages);
    }
    let len = number_of_pages
        .checked_mul(PAGE_SIZE)
        .ok_or(MemoryMapError::AddressOverflow)?;
    physical_start
        .checked_add(len)
        .ok_or(MemoryMapError::AddressOverflow)?;
    Ok(MemoryDescriptor {
        memory_type,
        physical_start,
        virtual_start,
        number_of_pages,
        attributes,
    })
}

/// Validated UEFI memory map with an iterator over its descriptors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryMap<'a> {
    bytes: &'a [u8],
    stride: usize,
}

impl<'a> MemoryMap<'a> {
    /// Validates and exposes the descriptor byte stride.
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// Number of descriptors in the map.
    pub fn len(&self) -> usize {
        match self.stride {
            0 => 0,
            stride => self.bytes.len() / stride,
        }
    }

    /// Returns `true` when no descriptors are present (never true after parsing).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterates over all validated descriptors.
    pub fn iter(&self) -> MemoryMapIter<'a> {
        MemoryMapIter {
            bytes: self.bytes,
            stride: self.stride,
            offset: 0,
        }
    }
}

/// Iterator over validated UEFI memory descriptors.
#[derive(Clone, Copy, Debug)]
pub struct MemoryMapIter<'a> {
    bytes: &'a [u8],
    stride: usize,
    offset: usize,
}

impl Iterator for MemoryMapIter<'_> {
    type Item = MemoryDescriptor;

    fn next(&mut self) -> Option<MemoryDescriptor> {
        let end = self.offset.checked_add(self.stride)?;
        let chunk = self.bytes.get(self.offset..end)?;
        let desc = decode_descriptor(chunk, self.stride).ok()?;
        self.offset = end;
        Some(desc)
    }
}

/// Parses and validates a UEFI memory map from raw bytes and descriptor stride.
///
/// The stride must be at least [`DESCRIPTOR_MIN_SIZE`] (40 bytes) and a
/// multiple of 8 bytes. The buffer length must be non-zero and an exact
/// multiple of the stride. Every descriptor is decoded and validated:
/// memory type must be in `0..=14`, page count must be non-zero, and both
/// `pages * 4096` and `physical_start + pages * 4096` must not overflow.
/// Bytes beyond the 40-byte fixed layout (up to `stride`) are ignored, which
/// models firmware-specific descriptor padding.
pub fn parse_memory_map(bytes: &[u8], stride: usize) -> Result<MemoryMap<'_>, MemoryMapError> {
    if stride < DESCRIPTOR_MIN_SIZE {
        return Err(MemoryMapError::InvalidStride);
    }
    if stride % 8 != 0 {
        return Err(MemoryMapError::MisalignedStride);
    }
    if bytes.is_empty() || bytes.len() % stride != 0 {
        return Err(MemoryMapError::InvalidBufferLength);
    }
    let mut offset = 0usize;
    while offset < bytes.len() {
        let end = offset
            .checked_add(stride)
            .ok_or(MemoryMapError::InvalidBufferLength)?;
        let chunk = bytes
            .get(offset..end)
            .ok_or(MemoryMapError::InvalidBufferLength)?;
        decode_descriptor(chunk, stride)?;
        offset = end;
    }
    Ok(MemoryMap { bytes, stride })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_descriptor(
        memory_type: u32,
        physical_start: u64,
        virtual_start: u64,
        pages: u64,
        attributes: u64,
    ) -> [u8; DESCRIPTOR_MIN_SIZE] {
        let mut d = [0u8; DESCRIPTOR_MIN_SIZE];
        d[0..4].copy_from_slice(&memory_type.to_le_bytes());
        d[8..16].copy_from_slice(&physical_start.to_le_bytes());
        d[16..24].copy_from_slice(&virtual_start.to_le_bytes());
        d[24..32].copy_from_slice(&pages.to_le_bytes());
        d[32..40].copy_from_slice(&attributes.to_le_bytes());
        d
    }

    fn build_map(descs: &[[u8; DESCRIPTOR_MIN_SIZE]], stride: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(descs.len() * stride);
        for d in descs {
            bytes.extend_from_slice(d);
            bytes.resize(bytes.len() + (stride - DESCRIPTOR_MIN_SIZE), 0xCC);
        }
        bytes
    }

    #[test]
    fn valid_map_parses_all_fields() {
        let d0 = encode_descriptor(
            MEMORY_TYPE_CONVENTIONAL,
            0x1000,
            0xFFFF_8000_0000_1000,
            4,
            0xF,
        );
        let d1 = encode_descriptor(MEMORY_TYPE_ACPI_RECLAIM, 0x10000, 0, 1, 0x8000_0000_0000_0001);
        let bytes = build_map(&[d0, d1], 40);
        let map = parse_memory_map(&bytes, 40).unwrap();
        assert_eq!(map.stride(), 40);
        assert_eq!(map.len(), 2);
        assert!(!map.is_empty());
        let descs: Vec<MemoryDescriptor> = map.iter().collect();
        assert_eq!(descs.len(), 2);
        assert_eq!(descs[0].memory_type, MEMORY_TYPE_CONVENTIONAL);
        assert_eq!(descs[0].physical_start, 0x1000);
        assert_eq!(descs[0].virtual_start, 0xFFFF_8000_0000_1000);
        assert_eq!(descs[0].number_of_pages, 4);
        assert_eq!(descs[0].attributes, 0xF);
        assert_eq!(descs[0].byte_len(), Ok(0x4000));
        assert_eq!(descs[0].physical_end(), Ok(0x5000));
        assert_eq!(descs[0].class(), Ok(MemoryClass::Usable));
        assert_eq!(descs[1].class(), Ok(MemoryClass::AcpiReclaim));
    }

    #[test]
    fn padded_stride_48_is_accepted_and_padding_ignored() {
        let d = encode_descriptor(MEMORY_TYPE_RUNTIME_SERVICES_DATA, 0x1000, 0, 2, 1);
        let bytes = build_map(&[d], 48);
        let map = parse_memory_map(&bytes, 48).unwrap();
        assert_eq!(map.len(), 1);
        let desc = map.iter().next().unwrap();
        assert_eq!(desc.memory_type, MEMORY_TYPE_RUNTIME_SERVICES_DATA);
        assert_eq!(desc.class(), Ok(MemoryClass::Runtime));
    }

    #[test]
    fn invalid_stride_rejected() {
        let d = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, 0x1000, 0, 1, 0);
        let bytes = build_map(&[d], 40);
        assert_eq!(parse_memory_map(&bytes, 32), Err(MemoryMapError::InvalidStride));
        assert_eq!(parse_memory_map(&bytes, 0), Err(MemoryMapError::InvalidStride));
        assert_eq!(parse_memory_map(&bytes, 39), Err(MemoryMapError::InvalidStride));
    }

    #[test]
    fn misaligned_stride_rejected() {
        let d = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, 0x1000, 0, 1, 0);
        let bytes = build_map(&[d], 48);
        assert_eq!(
            parse_memory_map(&bytes, 44),
            Err(MemoryMapError::MisalignedStride)
        );
        assert_eq!(
            parse_memory_map(&bytes, 41),
            Err(MemoryMapError::MisalignedStride)
        );
    }

    #[test]
    fn empty_and_truncated_buffers_rejected() {
        assert_eq!(
            parse_memory_map(&[], 40),
            Err(MemoryMapError::InvalidBufferLength)
        );
        let d = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, 0x1000, 0, 1, 0);
        let bytes = build_map(&[d, d], 40);
        assert_eq!(
            parse_memory_map(&bytes[..79], 40),
            Err(MemoryMapError::InvalidBufferLength)
        );
        assert_eq!(
            parse_memory_map(&bytes[..72], 40),
            Err(MemoryMapError::InvalidBufferLength)
        );
    }

    #[test]
    fn address_overflow_rejected() {
        // pages * 4096 overflows u64.
        let d = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, 0, 0, u64::MAX, 0);
        let bytes = build_map(&[d], 40);
        assert_eq!(
            parse_memory_map(&bytes, 40),
            Err(MemoryMapError::AddressOverflow)
        );

        // pages * 4096 is fine, physical_start + len overflows u64.
        let d = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, u64::MAX - 0xFFF, 0, 1, 0);
        let bytes = build_map(&[d], 40);
        assert_eq!(
            parse_memory_map(&bytes, 40),
            Err(MemoryMapError::AddressOverflow)
        );
    }

    #[test]
    fn zero_pages_rejected() {
        let d = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, 0x1000, 0, 0, 0);
        let bytes = build_map(&[d], 40);
        assert_eq!(parse_memory_map(&bytes, 40), Err(MemoryMapError::ZeroPages));
    }

    #[test]
    fn invalid_memory_type_rejected() {
        let d = encode_descriptor(MEMORY_TYPE_MAX + 1, 0x1000, 0, 1, 0);
        let bytes = build_map(&[d], 40);
        assert_eq!(
            parse_memory_map(&bytes, 40),
            Err(MemoryMapError::InvalidMemoryType)
        );
        let d = encode_descriptor(0xFFFF_FFFF, 0x1000, 0, 1, 0);
        let bytes = build_map(&[d], 40);
        assert_eq!(
            parse_memory_map(&bytes, 40),
            Err(MemoryMapError::InvalidMemoryType)
        );
    }

    #[test]
    fn classification_covers_all_standard_types() {
        assert_eq!(classify_memory_type(0), Ok(MemoryClass::Reserved));
        assert_eq!(classify_memory_type(1), Ok(MemoryClass::BootServices));
        assert_eq!(classify_memory_type(2), Ok(MemoryClass::BootServices));
        assert_eq!(classify_memory_type(3), Ok(MemoryClass::BootServices));
        assert_eq!(classify_memory_type(4), Ok(MemoryClass::BootServices));
        assert_eq!(classify_memory_type(5), Ok(MemoryClass::Runtime));
        assert_eq!(classify_memory_type(6), Ok(MemoryClass::Runtime));
        assert_eq!(classify_memory_type(7), Ok(MemoryClass::Usable));
        assert_eq!(classify_memory_type(8), Ok(MemoryClass::Reserved));
        assert_eq!(classify_memory_type(9), Ok(MemoryClass::AcpiReclaim));
        assert_eq!(classify_memory_type(10), Ok(MemoryClass::AcpiNvs));
        assert_eq!(classify_memory_type(11), Ok(MemoryClass::Reserved));
        assert_eq!(classify_memory_type(12), Ok(MemoryClass::Reserved));
        assert_eq!(classify_memory_type(13), Ok(MemoryClass::Reserved));
        assert_eq!(classify_memory_type(14), Ok(MemoryClass::Reserved));
        assert_eq!(classify_memory_type(15), Err(MemoryMapError::InvalidMemoryType));
    }

    #[test]
    fn second_descriptor_invalid_is_rejected_eagerly() {
        let good = encode_descriptor(MEMORY_TYPE_CONVENTIONAL, 0x1000, 0, 1, 0);
        let bad = encode_descriptor(MEMORY_TYPE_MMIO, 0x2000, 0, 0, 0);
        let bytes = build_map(&[good, bad], 40);
        assert_eq!(parse_memory_map(&bytes, 40), Err(MemoryMapError::ZeroPages));
    }

    #[test]
    fn physical_end_arithmetic_handles_large_values() {
        let d = encode_descriptor(
            MEMORY_TYPE_CONVENTIONAL,
            u64::MAX - 0xFFFF,
            0,
            15,
            0,
        );
        let bytes = build_map(&[d], 40);
        let map = parse_memory_map(&bytes, 40).unwrap();
        let desc = map.iter().next().unwrap();
        assert_eq!(desc.byte_len(), Ok(0xF000));
        assert_eq!(desc.physical_end(), Ok(u64::MAX - 0xFFF));
    }

    #[test]
    fn map_iteration_is_exhaustive_and_exact() {
        let descs: Vec<[u8; DESCRIPTOR_MIN_SIZE]> = (0..8)
            .map(|i| {
                encode_descriptor(
                    MEMORY_TYPE_CONVENTIONAL,
                    0x1000 + i as u64 * 0x1000,
                    0,
                    1,
                    i,
                )
            })
            .collect();
        let bytes = build_map(&descs, 48);
        let map = parse_memory_map(&bytes, 48).unwrap();
        assert_eq!(map.len(), 8);
        let count = map.iter().count();
        assert_eq!(count, 8);
        let attributes: Vec<u64> = map.iter().map(|d| d.attributes).collect();
        assert_eq!(attributes, (0..8).collect::<Vec<u64>>());
    }
}
