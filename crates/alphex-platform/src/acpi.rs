//! Bounded ACPI table models: RSDP, RSDT/XSDT and MADT.
//!
//! All parsers operate on raw byte slices, validate checksums over the
//! declared table length, reject truncated tables and entries, reject invalid
//! or overflowing lengths and reject duplicate MADT identifiers. No table
//! pointer is dereferenced; physical addresses are only carried as data.

/// ACPI error type shared by the table parsers in this module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpiError {
    /// The input slice is shorter than the fixed header being read.
    TooShort,
    /// A signature did not match the expected table type.
    BadSignature,
    /// The ACPI checksum did not sum to zero (modulo 256).
    BadChecksum,
    /// RSDP revision is not 0 (v1) or 2 (v2).
    UnsupportedRevision,
    /// A declared table length is structurally invalid.
    InvalidLength,
    /// A physical address is zero where a valid table/device address is required.
    InvalidAddress,
    /// An entry is shorter than its type requires.
    InvalidEntryLength,
    /// An entry or table extends past the end of its enclosing table/slice.
    EntryOutOfBounds,
    /// A table or entry field was truncated by the input buffer.
    Truncated,
    /// A MADT entry has reserved fields set or an otherwise malformed payload.
    MalformedEntry,
    /// Two entries carried the same identifier where uniqueness is required.
    DuplicateEntry,
    /// A length or offset calculation overflowed.
    Overflow,
}

pub const RSDP_SIG: &[u8; 8] = b"RSD PTR ";
/// Fixed size of an ACPI 1.0 RSDP.
pub const RSDP_V1_LEN: usize = 20;
/// Fixed size of an ACPI 2.0+ RSDP.
pub const RSDP_V2_LEN: usize = 36;
/// Common ACPI System Description Table header length.
pub const SDT_HEADER_LEN: usize = 36;
/// MADT fixed header length (SDT header plus LAPIC address and flags).
pub const MADT_HEADER_LEN: usize = 44;

pub const SIG_RSDT: &[u8; 4] = b"RSDT";
pub const SIG_XSDT: &[u8; 4] = b"XSDT";
pub const SIG_MADT: &[u8; 4] = b"APIC";

/// Returns `true` when the wrapping byte sum of `bytes` is zero.
///
/// This is the ACPI checksum rule: the checksum byte is chosen so that the
/// sum of all bytes in the table, including the checksum, is 0 modulo 256.
pub fn checksum_ok(bytes: &[u8]) -> bool {
    let mut sum = 0u8;
    for &byte in bytes {
        sum = sum.wrapping_add(byte);
    }
    sum == 0
}

fn read_u8(bytes: &[u8], off: usize) -> Option<u8> {
    bytes.get(off).copied()
}

fn read_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let slice = bytes.get(off..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let slice = bytes.get(off..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    let slice = bytes.get(off..end)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn signature_matches(bytes: &[u8], sig: &[u8; 4]) -> bool {
    matches!(bytes.get(0..4), Some(found) if found == sig)
}

/// Validated Root System Description Pointer (ACPI 1.0 or 2.0+).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rsdp {
    pub revision: u8,
    /// 32-bit RSDT physical address (present in both v1 and v2).
    pub rsdt_address: u32,
    /// 64-bit XSDT physical address (present only in v2).
    pub xsdt_address: Option<u64>,
}

/// Parses and validates an RSDP from raw bytes.
///
/// Revision 0 is the 20-byte ACPI 1.0 form (one checksum, RSDT address only).
/// Revision 2 is the 36-byte ACPI 2.0+ form (first 20 bytes checksummed with
/// the v1 checksum, then the full 36 bytes with the extended checksum).
/// Any revision other than 0 or 2 is rejected.
pub fn parse_rsdp(bytes: &[u8]) -> Result<Rsdp, AcpiError> {
    let base = bytes.get(0..RSDP_V1_LEN).ok_or(AcpiError::TooShort)?;
    match base.get(0..8) {
        Some(sig) if sig == RSDP_SIG.as_slice() => {}
        _ => return Err(AcpiError::BadSignature),
    }
    if !checksum_ok(base) {
        return Err(AcpiError::BadChecksum);
    }
    let revision = read_u8(base, 15).ok_or(AcpiError::TooShort)?;
    let rsdt_address = read_u32(base, 16).ok_or(AcpiError::TooShort)?;

    match revision {
        0 => {
            if rsdt_address == 0 {
                return Err(AcpiError::InvalidAddress);
            }
            Ok(Rsdp {
                revision,
                rsdt_address,
                xsdt_address: None,
            })
        }
        2 => {
            let full = bytes.get(0..RSDP_V2_LEN).ok_or(AcpiError::Truncated)?;
            let length = read_u32(full, 20).ok_or(AcpiError::TooShort)?;
            if length != RSDP_V2_LEN as u32 {
                return Err(AcpiError::InvalidLength);
            }
            if !checksum_ok(full) {
                return Err(AcpiError::BadChecksum);
            }
            let xsdt_address = read_u64(full, 24).ok_or(AcpiError::Truncated)?;
            if rsdt_address == 0 || xsdt_address == 0 {
                return Err(AcpiError::InvalidAddress);
            }
            Ok(Rsdp {
                revision,
                rsdt_address,
                xsdt_address: Some(xsdt_address),
            })
        }
        _ => Err(AcpiError::UnsupportedRevision),
    }
}

/// Validated RSDT or XSDT with an iterator over its physical table addresses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SdtTable<'a> {
    signature: [u8; 4],
    length: u32,
    revision: u8,
    entry_size: u8,
    entries: &'a [u8],
}

impl<'a> SdtTable<'a> {
    /// Table signature (`RSDT` or `XSDT`).
    pub fn signature(&self) -> [u8; 4] {
        self.signature
    }

    /// Declared table length in bytes (validated to fit the input slice).
    pub fn length(&self) -> u32 {
        self.length
    }

    /// Table header revision byte.
    pub fn revision(&self) -> u8 {
        self.revision
    }

    /// Number of physical table pointers in the table body.
    pub fn entry_count(&self) -> usize {
        match self.entry_size {
            4 => self.entries.len() / 4,
            8 => self.entries.len() / 8,
            _ => 0,
        }
    }

    /// Iterates over validated, non-zero table physical addresses.
    pub fn addresses(&self) -> SdtAddresses<'a> {
        SdtAddresses {
            entries: self.entries,
            entry_size: self.entry_size,
            offset: 0,
        }
    }
}

/// Iterator over the table pointers of an [`SdtTable`].
#[derive(Clone, Copy, Debug)]
pub struct SdtAddresses<'a> {
    entries: &'a [u8],
    entry_size: u8,
    offset: usize,
}

impl Iterator for SdtAddresses<'_> {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        let size = self.entry_size as usize;
        let end = self.offset.checked_add(size)?;
        let chunk = self.entries.get(self.offset..end)?;
        let address = match size {
            4 => read_u32(chunk, 0)? as u64,
            8 => read_u64(chunk, 0)?,
            _ => return None,
        };
        self.offset = end;
        if address == 0 { None } else { Some(address) }
    }
}

fn parse_sdt<'a>(
    bytes: &'a [u8],
    expected_sig: &[u8; 4],
    entry_size: usize,
) -> Result<SdtTable<'a>, AcpiError> {
    let header = bytes
        .get(0..SDT_HEADER_LEN)
        .ok_or(AcpiError::TooShort)?;
    if !signature_matches(header, expected_sig) {
        return Err(AcpiError::BadSignature);
    }
    let length = read_u32(header, 4).ok_or(AcpiError::TooShort)?;
    if (length as usize) < SDT_HEADER_LEN {
        return Err(AcpiError::InvalidLength);
    }
    let table = bytes
        .get(0..length as usize)
        .ok_or(AcpiError::Truncated)?;
    if !checksum_ok(table) {
        return Err(AcpiError::BadChecksum);
    }
    let body = table
        .get(SDT_HEADER_LEN..)
        .ok_or(AcpiError::TooShort)?;
    if body.len() % entry_size != 0 {
        return Err(AcpiError::InvalidLength);
    }
    let revision = read_u8(header, 8).ok_or(AcpiError::TooShort)?;

    // Validate every pointer eagerly so callers never observe a zero address.
    let mut off = 0usize;
    while off < body.len() {
        let end = off.checked_add(entry_size).ok_or(AcpiError::Overflow)?;
        let chunk = body.get(off..end).ok_or(AcpiError::Truncated)?;
        let address = match entry_size {
            4 => read_u32(chunk, 0).ok_or(AcpiError::Truncated)? as u64,
            8 => read_u64(chunk, 0).ok_or(AcpiError::Truncated)?,
            _ => return Err(AcpiError::InvalidLength),
        };
        if address == 0 {
            return Err(AcpiError::InvalidAddress);
        }
        off = end;
    }

    let mut signature = [0u8; 4];
    signature.copy_from_slice(&header[0..4]);
    Ok(SdtTable {
        signature,
        length,
        revision,
        entry_size: entry_size as u8,
        entries: body,
    })
}

/// Parses an RSDT (32-bit table pointer entries).
pub fn parse_rsdt(bytes: &[u8]) -> Result<SdtTable<'_>, AcpiError> {
    parse_sdt(bytes, SIG_RSDT, 4)
}

/// Parses an XSDT (64-bit table pointer entries).
pub fn parse_xsdt(bytes: &[u8]) -> Result<SdtTable<'_>, AcpiError> {
    parse_sdt(bytes, SIG_XSDT, 8)
}

/// Fixed MADT header fields that follow the common SDT header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MadtHeader {
    pub lapic_address: u32,
    pub flags: u32,
    pub length: u32,
}

/// A single parsed MADT entry. Unknown entry types are preserved as [`MadtEntry::Other`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MadtEntry {
    /// Type 0: Processor Local APIC.
    Lapic {
        acpi_uid: u8,
        apic_id: u8,
        flags: u32,
    },
    /// Type 1: I/O APIC.
    IoApic {
        id: u8,
        gsi_base: u32,
        address: u32,
    },
    /// Type 2: Interrupt Source Override (ISA IRQ -> GSI).
    InterruptSourceOverride {
        bus: u8,
        source: u8,
        gsi: u32,
        flags: u16,
    },
    /// Type 5: Local APIC Address Override.
    LapicAddressOverride { address: u64 },
    /// Any other entry type (length >= 2 and fully within the table).
    Other { entry_type: u8, length: u8 },
}

impl MadtEntry {
    /// MADT entry type byte.
    pub fn entry_type(&self) -> u8 {
        match self {
            MadtEntry::Lapic { .. } => 0,
            MadtEntry::IoApic { .. } => 1,
            MadtEntry::InterruptSourceOverride { .. } => 2,
            MadtEntry::LapicAddressOverride { .. } => 5,
            MadtEntry::Other { entry_type, .. } => *entry_type,
        }
    }

    /// Entry length in bytes as stored in the entry header.
    pub fn entry_length(&self) -> u8 {
        match self {
            MadtEntry::Lapic { .. } => 8,
            MadtEntry::IoApic { .. } => 12,
            MadtEntry::InterruptSourceOverride { .. } => 10,
            MadtEntry::LapicAddressOverride { .. } => 12,
            MadtEntry::Other { length, .. } => *length,
        }
    }
}

/// Validated MADT (Multiple APIC Description Table).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Madt<'a> {
    header: MadtHeader,
    entries: &'a [u8],
}

impl<'a> Madt<'a> {
    /// Fixed MADT header fields.
    pub fn header(&self) -> MadtHeader {
        self.header
    }

    /// Iterates over all validated MADT entries.
    pub fn entries(&self) -> MadtEntries<'a> {
        MadtEntries {
            raw: self.entries,
            offset: 0,
        }
    }

    /// Iterates over `(acpi_uid, apic_id, flags)` for every LAPIC entry.
    pub fn processors(&self) -> impl Iterator<Item = (u8, u8, u32)> + 'a {
        self.entries().filter_map(|entry| match entry {
            MadtEntry::Lapic {
                acpi_uid,
                apic_id,
                flags,
            } => Some((acpi_uid, apic_id, flags)),
            _ => None,
        })
    }
}

/// Iterator over validated MADT entries.
#[derive(Clone, Copy, Debug)]
pub struct MadtEntries<'a> {
    raw: &'a [u8],
    offset: usize,
}

impl Iterator for MadtEntries<'_> {
    type Item = MadtEntry;

    fn next(&mut self) -> Option<MadtEntry> {
        let header = self.raw.get(self.offset..self.offset.checked_add(2)?)?;
        let entry_type = header[0];
        let length = header[1];
        let length_usize = length as usize;
        if length_usize < 2 {
            return None;
        }
        let end = self.offset.checked_add(length_usize)?;
        let chunk = self.raw.get(self.offset..end)?;
        self.offset = end;
        let entry = match entry_type {
            0 => {
                let acpi_uid = *chunk.get(2)?;
                let apic_id = *chunk.get(3)?;
                let flags = read_u32(chunk, 4)?;
                MadtEntry::Lapic {
                    acpi_uid,
                    apic_id,
                    flags,
                }
            }
            1 => {
                let id = *chunk.get(2)?;
                let address = read_u32(chunk, 4)?;
                let gsi_base = read_u32(chunk, 8)?;
                MadtEntry::IoApic {
                    id,
                    gsi_base,
                    address,
                }
            }
            2 => {
                let bus = *chunk.get(2)?;
                let source = *chunk.get(3)?;
                let gsi = read_u32(chunk, 4)?;
                let flags = read_u16(chunk, 8)?;
                MadtEntry::InterruptSourceOverride {
                    bus,
                    source,
                    gsi,
                    flags,
                }
            }
            5 => {
                let address = read_u64(chunk, 4)?;
                MadtEntry::LapicAddressOverride { address }
            }
            _ => MadtEntry::Other {
                entry_type,
                length,
            },
        };
        Some(entry)
    }
}

struct SeenBits {
    low: [u64; 4],
}

impl SeenBits {
    fn new() -> Self {
        SeenBits { low: [0; 4] }
    }

    fn insert(&mut self, value: u8) -> bool {
        let index = (value as usize) / 64;
        let bit = 1u64 << (value as u32 % 64);
        let slot = match self.low.get_mut(index) {
            Some(slot) => slot,
            None => return false,
        };
        let already = (*slot & bit) != 0;
        *slot |= bit;
        !already
    }
}

/// Parses and validates a MADT from raw bytes.
///
/// Validates the `APIC` signature, declared length (must be >= 44 and fit the
/// input slice), table checksum, every entry's bounds/length, fixed entry
/// layouts, reserved fields, non-zero I/O APIC addresses, and uniqueness of
/// LAPIC IDs, I/O APIC IDs, Interrupt Source Override sources and LAPIC
/// address override entries. Entry offset arithmetic is checked.
pub fn parse_madt(bytes: &[u8]) -> Result<Madt<'_>, AcpiError> {
    let header_bytes = bytes
        .get(0..SDT_HEADER_LEN)
        .ok_or(AcpiError::TooShort)?;
    if !signature_matches(header_bytes, SIG_MADT) {
        return Err(AcpiError::BadSignature);
    }
    let length = read_u32(header_bytes, 4).ok_or(AcpiError::TooShort)?;
    if (length as usize) < MADT_HEADER_LEN {
        return Err(AcpiError::InvalidLength);
    }
    let table = bytes
        .get(0..length as usize)
        .ok_or(AcpiError::Truncated)?;
    if !checksum_ok(table) {
        return Err(AcpiError::BadChecksum);
    }
    let lapic_address = read_u32(table, SDT_HEADER_LEN).ok_or(AcpiError::TooShort)?;
    let flags = read_u32(table, SDT_HEADER_LEN + 4).ok_or(AcpiError::TooShort)?;
    let entries = table
        .get(MADT_HEADER_LEN..)
        .ok_or(AcpiError::TooShort)?;

    let mut seen_lapic = SeenBits::new();
    let mut seen_ioapic = SeenBits::new();
    let mut seen_iso_source = SeenBits::new();
    let mut seen_lapic_override = false;

    let mut off = 0usize;
    while off < entries.len() {
        let remaining = entries.len() - off;
        if remaining < 2 {
            return Err(AcpiError::EntryOutOfBounds);
        }
        let entry_type = entries[off];
        let entry_length = entries[off + 1];
        if entry_length < 2 {
            return Err(AcpiError::InvalidEntryLength);
        }
        let end = off
            .checked_add(entry_length as usize)
            .ok_or(AcpiError::Overflow)?;
        let chunk = entries
            .get(off..end)
            .ok_or(AcpiError::EntryOutOfBounds)?;

        match entry_type {
            0 => {
                if entry_length != 8 {
                    return Err(AcpiError::InvalidEntryLength);
                }
                let apic_id = *chunk.get(3).ok_or(AcpiError::Truncated)?;
                let entry_flags = read_u32(chunk, 4).ok_or(AcpiError::Truncated)?;
                if entry_flags & !0x3 != 0 {
                    return Err(AcpiError::MalformedEntry);
                }
                if !seen_lapic.insert(apic_id) {
                    return Err(AcpiError::DuplicateEntry);
                }
            }
            1 => {
                if entry_length != 12 {
                    return Err(AcpiError::InvalidEntryLength);
                }
                let id = *chunk.get(2).ok_or(AcpiError::Truncated)?;
                let reserved = *chunk.get(3).ok_or(AcpiError::Truncated)?;
                let address = read_u32(chunk, 4).ok_or(AcpiError::Truncated)?;
                if reserved != 0 || address == 0 {
                    return Err(AcpiError::MalformedEntry);
                }
                if !seen_ioapic.insert(id) {
                    return Err(AcpiError::DuplicateEntry);
                }
            }
            2 => {
                if entry_length != 10 {
                    return Err(AcpiError::InvalidEntryLength);
                }
                let bus = *chunk.get(2).ok_or(AcpiError::Truncated)?;
                let source = *chunk.get(3).ok_or(AcpiError::Truncated)?;
                if bus != 0 {
                    return Err(AcpiError::MalformedEntry);
                }
                if !seen_iso_source.insert(source) {
                    return Err(AcpiError::DuplicateEntry);
                }
            }
            5 => {
                if entry_length != 12 {
                    return Err(AcpiError::InvalidEntryLength);
                }
                let reserved = read_u16(chunk, 2).ok_or(AcpiError::Truncated)?;
                let address = read_u64(chunk, 4).ok_or(AcpiError::Truncated)?;
                if reserved != 0 || address == 0 || address & 0xFFF != 0 {
                    return Err(AcpiError::MalformedEntry);
                }
                if seen_lapic_override {
                    return Err(AcpiError::DuplicateEntry);
                }
                seen_lapic_override = true;
            }
            _ => {
                // Unknown entries are skipped after length/bounds validation.
            }
        }

        off = end;
    }

    Ok(Madt {
        header: MadtHeader {
            lapic_address,
            flags,
            length,
        },
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix_checksum_at(bytes: &mut [u8], index: usize) {
        bytes[index] = 0;
        let mut sum = 0u8;
        for &b in bytes.iter() {
            sum = sum.wrapping_add(b);
        }
        bytes[index] = 0u8.wrapping_sub(sum);
    }

    fn fix_sdt_checksum(bytes: &mut [u8]) {
        fix_checksum_at(bytes, 9);
    }

    fn build_rsdp_v1() -> [u8; RSDP_V1_LEN] {
        let mut buf = [0u8; RSDP_V1_LEN];
        buf[0..8].copy_from_slice(RSDP_SIG);
        buf[9..15].copy_from_slice(b"ALPHEX");
        buf[15] = 0;
        buf[16..20].copy_from_slice(&0x1000u32.to_le_bytes());
        fix_checksum_at(&mut buf, 8);
        buf
    }

    fn build_rsdp_v2() -> [u8; RSDP_V2_LEN] {
        let mut buf = [0u8; RSDP_V2_LEN];
        buf[0..8].copy_from_slice(RSDP_SIG);
        buf[9..15].copy_from_slice(b"ALPHEX");
        buf[15] = 2;
        buf[16..20].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[20..24].copy_from_slice(&(RSDP_V2_LEN as u32).to_le_bytes());
        buf[24..32].copy_from_slice(&0x2000u64.to_le_bytes());
        fix_checksum_at(&mut buf[..20], 8);
        fix_checksum_at(&mut buf, 32);
        buf
    }

    fn build_sdt(sig: &[u8; 4], entry_size: usize, addresses: &[u64]) -> Vec<u8> {
        let length = SDT_HEADER_LEN + entry_size * addresses.len();
        let mut table = vec![0u8; length];
        table[0..4].copy_from_slice(sig);
        table[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        table[8] = 2;
        table[10..16].copy_from_slice(b"ALPHEX");
        table[16..24].copy_from_slice(b"PLATFORM");
        for (i, addr) in addresses.iter().enumerate() {
            let off = SDT_HEADER_LEN + i * entry_size;
            if entry_size == 4 {
                table[off..off + 4].copy_from_slice(&(*addr as u32).to_le_bytes());
            } else {
                table[off..off + 8].copy_from_slice(&addr.to_le_bytes());
            }
        }
        fix_sdt_checksum(&mut table);
        table
    }

    fn entry_lapic(uid: u8, apic_id: u8, flags: u32) -> Vec<u8> {
        let mut e = vec![0u8; 8];
        e[0] = 0;
        e[1] = 8;
        e[2] = uid;
        e[3] = apic_id;
        e[4..8].copy_from_slice(&flags.to_le_bytes());
        e
    }

    fn entry_ioapic(id: u8, gsi_base: u32, address: u32) -> Vec<u8> {
        let mut e = vec![0u8; 12];
        e[0] = 1;
        e[1] = 12;
        e[2] = id;
        e[3] = 0;
        e[4..8].copy_from_slice(&address.to_le_bytes());
        e[8..12].copy_from_slice(&gsi_base.to_le_bytes());
        e
    }

    fn entry_iso(bus: u8, source: u8, gsi: u32, flags: u16) -> Vec<u8> {
        let mut e = vec![0u8; 10];
        e[0] = 2;
        e[1] = 10;
        e[2] = bus;
        e[3] = source;
        e[4..8].copy_from_slice(&gsi.to_le_bytes());
        e[8..10].copy_from_slice(&flags.to_le_bytes());
        e
    }

    fn build_madt(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut table = vec![0u8; MADT_HEADER_LEN];
        table[0..4].copy_from_slice(SIG_MADT);
        table[8] = 3;
        table[10..16].copy_from_slice(b"ALPHEX");
        table[16..24].copy_from_slice(b"PLATFORM");
        table[36..40].copy_from_slice(&0xFEE0_0000u32.to_le_bytes());
        table[40..44].copy_from_slice(&1u32.to_le_bytes());
        for e in entries {
            table.extend_from_slice(e);
        }
        let length = table.len() as u32;
        table[4..8].copy_from_slice(&length.to_le_bytes());
        fix_sdt_checksum(&mut table);
        table
    }

    #[test]
    fn rsdp_v1_valid() {
        let buf = build_rsdp_v1();
        let rsdp = parse_rsdp(&buf).unwrap();
        assert_eq!(rsdp.revision, 0);
        assert_eq!(rsdp.rsdt_address, 0x1000);
        assert_eq!(rsdp.xsdt_address, None);
    }

    #[test]
    fn rsdp_v2_valid() {
        let buf = build_rsdp_v2();
        let rsdp = parse_rsdp(&buf).unwrap();
        assert_eq!(rsdp.revision, 2);
        assert_eq!(rsdp.rsdt_address, 0x1000);
        assert_eq!(rsdp.xsdt_address, Some(0x2000));
    }

    #[test]
    fn rsdp_bad_checksum_rejected() {
        let mut buf = build_rsdp_v1();
        buf[12] ^= 0x01;
        assert_eq!(parse_rsdp(&buf), Err(AcpiError::BadChecksum));
        let mut buf2 = build_rsdp_v2();
        buf2[30] ^= 0x01;
        assert_eq!(parse_rsdp(&buf2), Err(AcpiError::BadChecksum));
    }

    #[test]
    fn rsdp_truncated_rejected() {
        let v1 = build_rsdp_v1();
        assert_eq!(parse_rsdp(&v1[..19]), Err(AcpiError::TooShort));
        let v2 = build_rsdp_v2();
        assert_eq!(parse_rsdp(&v2[..35]), Err(AcpiError::Truncated));
        assert_eq!(parse_rsdp(&v2[..20]), Err(AcpiError::Truncated));
    }

    #[test]
    fn rsdp_bad_signature_and_revision_rejected() {
        let mut buf = build_rsdp_v1();
        buf[0] = b'X';
        assert_eq!(parse_rsdp(&buf), Err(AcpiError::BadSignature));

        let mut buf = build_rsdp_v1();
        buf[15] = 1;
        fix_checksum_at(&mut buf, 8);
        assert_eq!(parse_rsdp(&buf), Err(AcpiError::UnsupportedRevision));
    }

    #[test]
    fn rsdp_zero_addresses_rejected() {
        let mut buf = build_rsdp_v1();
        buf[16..20].copy_from_slice(&0u32.to_le_bytes());
        fix_checksum_at(&mut buf, 8);
        assert_eq!(parse_rsdp(&buf), Err(AcpiError::InvalidAddress));

        let mut buf = build_rsdp_v2();
        buf[24..32].copy_from_slice(&0u64.to_le_bytes());
        fix_checksum_at(&mut buf[..20], 8);
        fix_checksum_at(&mut buf, 32);
        assert_eq!(parse_rsdp(&buf), Err(AcpiError::InvalidAddress));
    }

    #[test]
    fn rsdp_v2_bad_extended_length_rejected() {
        let mut buf = build_rsdp_v2();
        buf[20..24].copy_from_slice(&40u32.to_le_bytes());
        assert_eq!(parse_rsdp(&buf), Err(AcpiError::InvalidLength));
    }

    #[test]
    fn rsdt_valid_entries() {
        let table = build_sdt(SIG_RSDT, 4, &[0x1000, 0x2000, 0x3000]);
        let sdt = parse_rsdt(&table).unwrap();
        assert_eq!(sdt.signature(), *SIG_RSDT);
        assert_eq!(sdt.entry_count(), 3);
        let addrs: Vec<u64> = sdt.addresses().collect();
        assert_eq!(addrs, vec![0x1000, 0x2000, 0x3000]);
    }

    #[test]
    fn xsdt_valid_entries() {
        let table = build_sdt(
            SIG_XSDT,
            8,
            &[0x1_0000_0000, 0x2_0000_0000, 0xFFFF_FFFF_0000_1000],
        );
        let sdt = parse_xsdt(&table).unwrap();
        assert_eq!(sdt.entry_count(), 3);
        let addrs: Vec<u64> = sdt.addresses().collect();
        assert_eq!(
            addrs,
            vec![0x1_0000_0000, 0x2_0000_0000, 0xFFFF_FFFF_0000_1000]
        );
    }

    #[test]
    fn sdt_bad_signature_and_checksum_rejected() {
        let mut table = build_sdt(SIG_RSDT, 4, &[0x1000]);
        let mut wrong = table.clone();
        parse_rsdt(&wrong).unwrap();
        wrong[0] = b'X';
        assert_eq!(parse_rsdt(&wrong), Err(AcpiError::BadSignature));

        table[SDT_HEADER_LEN] ^= 0x80;
        assert_eq!(parse_rsdt(&table), Err(AcpiError::BadChecksum));

        let xsdt = build_sdt(SIG_XSDT, 8, &[0x2000]);
        assert_eq!(parse_rsdt(&xsdt), Err(AcpiError::BadSignature));
    }

    #[test]
    fn sdt_truncated_and_bad_length_rejected() {
        let mut table = build_sdt(SIG_RSDT, 4, &[0x1000, 0x2000]);
        let short = table[..table.len() - 1].to_vec();
        assert_eq!(parse_rsdt(&short), Err(AcpiError::Truncated));
        assert_eq!(parse_rsdt(&table[..20]), Err(AcpiError::TooShort));

        table[4..8].copy_from_slice(&20u32.to_le_bytes());
        assert_eq!(parse_rsdt(&table), Err(AcpiError::InvalidLength));
    }

    #[test]
    fn sdt_entry_count_not_whole_entries_rejected() {
        let mut table = build_sdt(SIG_XSDT, 8, &[0x2000]);
        // Declared length ends in the middle of an 8-byte pointer entry.
        let odd_len = (table.len() - 3) as u32;
        table[4..8].copy_from_slice(&odd_len.to_le_bytes());
        fix_sdt_checksum(&mut table[..odd_len as usize]);
        assert_eq!(parse_xsdt(&table), Err(AcpiError::InvalidLength));
    }

    #[test]
    fn sdt_zero_entry_address_rejected() {
        let table = build_sdt(SIG_RSDT, 4, &[0x1000, 0x0000]);
        assert_eq!(parse_rsdt(&table), Err(AcpiError::InvalidAddress));
    }

    #[test]
    fn madt_valid_complete() {
        let mut entries = vec![
            entry_lapic(0, 0, 3),
            entry_lapic(1, 2, 1),
            entry_ioapic(8, 0, 0xFEC0_0000),
            entry_iso(0, 0, 2, 0),
        ];
        // An override and a skipped unknown entry (type 9, length 16).
        let mut override_entry = vec![0u8; 12];
        override_entry[0] = 5;
        override_entry[1] = 12;
        override_entry[4..12].copy_from_slice(&0xFEE0_1000u64.to_le_bytes());
        entries.push(override_entry);
        let mut unknown = vec![0u8; 16];
        unknown[0] = 9;
        unknown[1] = 16;
        entries.push(unknown);

        let table = build_madt(&entries);
        let madt = parse_madt(&table).unwrap();
        assert_eq!(madt.header().lapic_address, 0xFEE0_0000);
        assert_eq!(madt.header().flags, 1);
        assert_eq!(madt.header().length, table.len() as u32);

        let parsed: Vec<MadtEntry> = madt.entries().collect();
        assert_eq!(parsed.len(), 6);
        assert_eq!(
            parsed[0],
            MadtEntry::Lapic {
                acpi_uid: 0,
                apic_id: 0,
                flags: 3
            }
        );
        assert_eq!(
            parsed[1],
            MadtEntry::Lapic {
                acpi_uid: 1,
                apic_id: 2,
                flags: 1
            }
        );
        assert_eq!(
            parsed[2],
            MadtEntry::IoApic {
                id: 8,
                gsi_base: 0,
                address: 0xFEC0_0000
            }
        );
        assert_eq!(
            parsed[3],
            MadtEntry::InterruptSourceOverride {
                bus: 0,
                source: 0,
                gsi: 2,
                flags: 0
            }
        );
        assert_eq!(parsed[4], MadtEntry::LapicAddressOverride { address: 0xFEE0_1000 });
        assert_eq!(
            parsed[5],
            MadtEntry::Other {
                entry_type: 9,
                length: 16
            }
        );
        assert_eq!(parsed[5].entry_type(), 9);
        assert_eq!(parsed[5].entry_length(), 16);

        let processors: Vec<(u8, u8, u32)> = madt.processors().collect();
        assert_eq!(processors, vec![(0, 0, 3), (1, 2, 1)]);
    }

    #[test]
    fn madt_empty_entries_valid() {
        let table = build_madt(&[]);
        let madt = parse_madt(&table).unwrap();
        assert_eq!(madt.entries().count(), 0);
    }

    #[test]
    fn madt_bad_checksum_and_signature_rejected() {
        let mut table = build_madt(&[entry_lapic(0, 0, 1)]);
        table[10] ^= 0xFF;
        assert_eq!(parse_madt(&table), Err(AcpiError::BadChecksum));

        let mut wrong_sig = build_madt(&[entry_lapic(0, 0, 1)]);
        wrong_sig[0..4].copy_from_slice(b"XXXX");
        fix_sdt_checksum(&mut wrong_sig);
        assert_eq!(parse_madt(&wrong_sig), Err(AcpiError::BadSignature));
    }

    #[test]
    fn madt_truncated_header_and_table_rejected() {
        let table = build_madt(&[entry_lapic(0, 0, 1)]);
        assert_eq!(parse_madt(&table[..35]), Err(AcpiError::TooShort));
        assert_eq!(parse_madt(&table[..43]), Err(AcpiError::Truncated));
        assert_eq!(
            parse_madt(&table[..table.len() - 1]),
            Err(AcpiError::Truncated)
        );
    }

    #[test]
    fn madt_declared_length_too_small_rejected() {
        let mut table = build_madt(&[entry_lapic(0, 0, 1)]);
        table[4..8].copy_from_slice(&40u32.to_le_bytes());
        fix_sdt_checksum(&mut table);
        // Length < MADT header is rejected before checksum matters.
        assert_eq!(parse_madt(&table), Err(AcpiError::InvalidLength));
    }

    #[test]
    fn madt_truncated_entry_rejected() {
        let mut table = build_madt(&[entry_lapic(0, 0, 1), entry_lapic(1, 1, 1)]);
        // Make the second entry's length run past end of table, fix checksum.
        let start = MADT_HEADER_LEN + 8;
        table[start + 1] = 20;
        fix_sdt_checksum(&mut table);
        assert_eq!(parse_madt(&table), Err(AcpiError::EntryOutOfBounds));
    }

    #[test]
    fn madt_trailing_partial_entry_header_rejected() {
        let mut table = build_madt(&[entry_lapic(0, 0, 1)]);
        table.push(0);
        let length = table.len() as u32;
        table[4..8].copy_from_slice(&length.to_le_bytes());
        fix_sdt_checksum(&mut table);
        assert_eq!(parse_madt(&table), Err(AcpiError::EntryOutOfBounds));
    }

    #[test]
    fn madt_zero_entry_length_rejected() {
        let mut table = build_madt(&[entry_lapic(0, 0, 1)]);
        table[MADT_HEADER_LEN + 1] = 0;
        fix_sdt_checksum(&mut table);
        assert_eq!(parse_madt(&table), Err(AcpiError::InvalidEntryLength));

        let mut table = build_madt(&[entry_lapic(0, 0, 1)]);
        table[MADT_HEADER_LEN + 1] = 1;
        fix_sdt_checksum(&mut table);
        assert_eq!(parse_madt(&table), Err(AcpiError::InvalidEntryLength));
    }

    #[test]
    fn madt_known_entry_too_short_rejected() {
        let mut lapic = entry_lapic(0, 0, 1);
        lapic[1] = 7;
        lapic.truncate(7);
        let table = build_madt(&[lapic]);
        assert_eq!(parse_madt(&table), Err(AcpiError::InvalidEntryLength));

        let mut ioapic = entry_ioapic(0, 0, 0xFEC0_0000);
        ioapic[1] = 11;
        ioapic.truncate(11);
        let table = build_madt(&[ioapic]);
        assert_eq!(parse_madt(&table), Err(AcpiError::InvalidEntryLength));

        let mut iso = entry_iso(0, 0, 2, 0);
        iso[1] = 9;
        iso.truncate(9);
        let table = build_madt(&[iso]);
        assert_eq!(parse_madt(&table), Err(AcpiError::InvalidEntryLength));
    }

    #[test]
    fn madt_duplicate_lapic_id_rejected() {
        let table = build_madt(&[entry_lapic(0, 4, 1), entry_lapic(1, 4, 1)]);
        assert_eq!(parse_madt(&table), Err(AcpiError::DuplicateEntry));
    }

    #[test]
    fn madt_duplicate_ioapic_id_rejected() {
        let table = build_madt(&[
            entry_ioapic(8, 0, 0xFEC0_0000),
            entry_ioapic(8, 24, 0xFEC0_1000),
        ]);
        assert_eq!(parse_madt(&table), Err(AcpiError::DuplicateEntry));
    }

    #[test]
    fn madt_duplicate_iso_source_rejected() {
        let table = build_madt(&[entry_iso(0, 0, 2, 0), entry_iso(0, 0, 3, 0)]);
        assert_eq!(parse_madt(&table), Err(AcpiError::DuplicateEntry));
    }

    #[test]
    fn madt_ioapic_zero_address_and_reserved_rejected() {
        let table = build_madt(&[entry_ioapic(8, 0, 0)]);
        assert_eq!(parse_madt(&table), Err(AcpiError::MalformedEntry));

        let mut entry = entry_ioapic(8, 0, 0xFEC0_0000);
        entry[3] = 1;
        let table = build_madt(&[entry]);
        assert_eq!(parse_madt(&table), Err(AcpiError::MalformedEntry));
    }

    #[test]
    fn madt_iso_nonzero_bus_and_lapic_reserved_flags_rejected() {
        let table = build_madt(&[entry_iso(1, 0, 2, 0)]);
        assert_eq!(parse_madt(&table), Err(AcpiError::MalformedEntry));

        let table = build_madt(&[entry_lapic(0, 0, 0x4)]);
        assert_eq!(parse_madt(&table), Err(AcpiError::MalformedEntry));
    }

    #[test]
    fn madt_lapic_override_validation() {
        let mut bad_aligned = vec![0u8; 12];
        bad_aligned[0] = 5;
        bad_aligned[1] = 12;
        bad_aligned[4..12].copy_from_slice(&0xFEE0_0100u64.to_le_bytes());
        let table = build_madt(&[bad_aligned.clone()]);
        assert_eq!(parse_madt(&table), Err(AcpiError::MalformedEntry));

        bad_aligned[4..12].copy_from_slice(&0xFEE0_0000u64.to_le_bytes());
        let table = build_madt(&[bad_aligned.clone(), bad_aligned]);
        assert_eq!(parse_madt(&table), Err(AcpiError::DuplicateEntry));
    }

    #[test]
    fn madt_unknown_entry_length_still_bounded() {
        let mut unknown = vec![0u8; 4];
        unknown[0] = 0x7F;
        unknown[1] = 4;
        let table = build_madt(&[unknown]);
        let madt = parse_madt(&table).unwrap();
        assert_eq!(madt.entries().count(), 1);

        let mut truncated = vec![0u8; 4];
        truncated[0] = 0x7F;
        truncated[1] = 10;
        let table = build_madt(&[truncated]);
        assert_eq!(parse_madt(&table), Err(AcpiError::EntryOutOfBounds));
    }

    #[test]
    fn madt_checksum_only_over_declared_length() {
        let mut table = build_madt(&[entry_lapic(0, 0, 1)]);
        table.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
        // The trailing bytes are outside the declared length and ignored.
        let madt = parse_madt(&table).unwrap();
        assert_eq!(madt.entries().count(), 1);
    }

    #[test]
    fn checksum_helper_matches_wrapping_sum() {
        assert!(checksum_ok(&[0x01, 0x02, 0xFD]));
        assert!(!checksum_ok(&[0x01, 0x02, 0xFC]));
        assert!(checksum_ok(&[]));
    }
}
