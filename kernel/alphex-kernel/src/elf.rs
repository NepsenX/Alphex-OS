//! Safe, bounded ELF64 validation for user image loading.
//!
//! Only little-endian x86_64 executable (`ET_EXEC`) and position-independent
//! (`ET_DYN`) images with at most [`MAX_SEGMENTS`] program headers are
//! accepted. Parsing is allocation-free and never panics on truncated or
//! malformed input.

use crate::{VirtAddr, PAGE_SIZE};

pub const MAX_SEGMENTS: usize = 64;
pub const ELF64_HEADER_SIZE: usize = 64;
pub const ELF64_PHDR_SIZE: usize = 56;

const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;
const PT_LOAD: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ElfError {
    TooSmall,
    BadMagic,
    NotElf64,
    NotLittleEndian,
    UnsupportedType,
    UnsupportedMachine,
    NoProgramHeaders,
    SegmentOutOfBounds,
    SegmentMisaligned,
    WxSegment,
    TooManySegments,
    EntryOutOfRange,
}

/// ELF program-header permission bits (PF_R/PF_W/PF_X).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentFlags(u32);

impl SegmentFlags {
    pub const NONE: Self = Self(0);
    pub const EXECUTE: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const READ: Self = Self(1 << 2);

    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    pub const fn is_executable(self) -> bool {
        self.contains(Self::EXECUTE)
    }

    pub const fn is_writable(self) -> bool {
        self.contains(Self::WRITE)
    }

    pub const fn is_readable(self) -> bool {
        self.contains(Self::READ)
    }

    /// Returns `false` when the segment is both writable and executable.
    pub const fn is_valid_wx(self) -> bool {
        !(self.contains(Self::WRITE) && self.contains(Self::EXECUTE))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ElfSegment {
    pub vaddr: VirtAddr,
    pub memsz: u64,
    pub filesz: u64,
    pub offset: u64,
    pub flags: SegmentFlags,
}

impl ElfSegment {
    const EMPTY: Self = Self {
        vaddr: VirtAddr::new(0),
        memsz: 0,
        filesz: 0,
        offset: 0,
        flags: SegmentFlags::NONE,
    };

    /// Exclusive virtual end, or `None` on arithmetic overflow.
    pub const fn end_vaddr(&self) -> Option<u64> {
        self.vaddr.raw().checked_add(self.memsz)
    }

    pub const fn contains_vaddr(&self, addr: VirtAddr) -> bool {
        let raw = addr.raw();
        let Some(end) = self.end_vaddr() else {
            return false;
        };
        raw >= self.vaddr.raw() && raw < end
    }
}

/// Parsed, bounded ELF64 image description.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ElfImage {
    pub entry: VirtAddr,
    segments: [ElfSegment; MAX_SEGMENTS],
    segment_count: usize,
    is_dynamic: bool,
}

impl ElfImage {
    /// Loadable (`PT_LOAD`) segments in program-header order.
    pub fn segments(&self) -> &[ElfSegment] {
        &self.segments[..self.segment_count]
    }

    pub const fn len(&self) -> usize {
        self.segment_count
    }

    pub const fn is_empty(&self) -> bool {
        self.segment_count == 0
    }

    pub const fn is_dynamic(&self) -> bool {
        self.is_dynamic
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

/// Parse and validate a bounded ELF64 image without allocating or panicking.
///
/// Alignment policy: every loadable segment must have a page-aligned virtual
/// address and file offset. W^X policy: no segment may be both writable and
/// executable. Entry policy: for `ET_EXEC`, `e_entry` must fall inside an
/// executable segment; for `ET_DYN`, the load bias is unknown so only the
/// presence of at least one executable segment is required.
pub fn parse_elf64(bytes: &[u8]) -> Result<ElfImage, ElfError> {
    if bytes.len() < ELF64_HEADER_SIZE {
        return Err(ElfError::TooSmall);
    }
    if bytes[0..4] != ELF_MAGIC {
        return Err(ElfError::BadMagic);
    }
    if bytes[4] != ELFCLASS64 {
        return Err(ElfError::NotElf64);
    }
    if bytes[5] != ELFDATA2LSB {
        return Err(ElfError::NotLittleEndian);
    }

    let e_type = read_u16(bytes, 16).ok_or(ElfError::TooSmall)?;
    let e_machine = read_u16(bytes, 18).ok_or(ElfError::TooSmall)?;
    let e_entry = read_u64(bytes, 24).ok_or(ElfError::TooSmall)?;
    let e_phoff = read_u64(bytes, 32).ok_or(ElfError::TooSmall)?;
    let e_phentsize = read_u16(bytes, 54).ok_or(ElfError::TooSmall)?;
    let e_phnum = read_u16(bytes, 56).ok_or(ElfError::TooSmall)?;

    if e_type != ET_EXEC && e_type != ET_DYN {
        return Err(ElfError::UnsupportedType);
    }
    if e_machine != EM_X86_64 {
        return Err(ElfError::UnsupportedMachine);
    }
    if e_phnum == 0 {
        return Err(ElfError::NoProgramHeaders);
    }
    if e_phnum as usize > MAX_SEGMENTS {
        return Err(ElfError::TooManySegments);
    }
    if (e_phentsize as usize) < ELF64_PHDR_SIZE {
        return Err(ElfError::SegmentOutOfBounds);
    }

    let table_bytes = (e_phnum as u128)
        .checked_mul(e_phentsize as u128)
        .ok_or(ElfError::SegmentOutOfBounds)?;
    let table_end = (e_phoff as u128)
        .checked_add(table_bytes)
        .ok_or(ElfError::SegmentOutOfBounds)?;
    if table_end > bytes.len() as u128 {
        return Err(ElfError::SegmentOutOfBounds);
    }

    let mut image = ElfImage {
        entry: VirtAddr::new(e_entry),
        segments: [ElfSegment::EMPTY; MAX_SEGMENTS],
        segment_count: 0,
        is_dynamic: e_type == ET_DYN,
    };

    let mut has_executable = false;
    for index in 0..e_phnum as usize {
        let offset_usize = e_phoff as usize + index * e_phentsize as usize;
        let p_type = read_u32(bytes, offset_usize).ok_or(ElfError::SegmentOutOfBounds)?;
        if p_type != PT_LOAD {
            continue;
        }
        let p_flags = read_u32(bytes, offset_usize + 4).ok_or(ElfError::SegmentOutOfBounds)?;
        let p_offset = read_u64(bytes, offset_usize + 8).ok_or(ElfError::SegmentOutOfBounds)?;
        let p_vaddr = read_u64(bytes, offset_usize + 16).ok_or(ElfError::SegmentOutOfBounds)?;
        let p_filesz = read_u64(bytes, offset_usize + 32).ok_or(ElfError::SegmentOutOfBounds)?;
        let p_memsz = read_u64(bytes, offset_usize + 40).ok_or(ElfError::SegmentOutOfBounds)?;

        let file_end = (p_offset as u128)
            .checked_add(p_filesz as u128)
            .ok_or(ElfError::SegmentOutOfBounds)?;
        if file_end > bytes.len() as u128 {
            return Err(ElfError::SegmentOutOfBounds);
        }
        if p_filesz > p_memsz {
            return Err(ElfError::SegmentOutOfBounds);
        }
        if p_vaddr % PAGE_SIZE as u64 != 0 || p_offset % PAGE_SIZE as u64 != 0 {
            return Err(ElfError::SegmentMisaligned);
        }
        let vaddr_end = p_vaddr
            .checked_add(p_memsz)
            .ok_or(ElfError::SegmentOutOfBounds)?;
        let flags = SegmentFlags::from_raw(p_flags);
        if !flags.is_valid_wx() {
            return Err(ElfError::WxSegment);
        }
        let segment = ElfSegment {
            vaddr: VirtAddr::new(p_vaddr),
            memsz: p_memsz,
            filesz: p_filesz,
            offset: p_offset,
            flags,
        };
        if flags.is_executable() && p_memsz > 0 {
            has_executable = true;
        }
        if image.segment_count >= MAX_SEGMENTS {
            return Err(ElfError::TooManySegments);
        }
        image.segments[image.segment_count] = segment;
        image.segment_count += 1;

        // Keep the variable live for overflow diagnostics on debug builds.
        let _ = vaddr_end;
    }

    if e_type == ET_EXEC {
        let entry = image.entry;
        let entry_ok = image
            .segments()
            .iter()
            .any(|segment| segment.flags.is_executable() && segment.contains_vaddr(entry));
        if !entry_ok {
            return Err(ElfError::EntryOutOfRange);
        }
    } else if !has_executable {
        return Err(ElfError::EntryOutOfRange);
    }

    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: u64 = 0x40_0800;

    /// Build a minimal valid ELF64 with one RX segment containing `entry`.
    fn valid_image() -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x2000];
        bytes[0..4].copy_from_slice(&ELF_MAGIC);
        bytes[4] = ELFCLASS64;
        bytes[5] = ELFDATA2LSB;
        bytes[6] = 1;
        bytes[16..18].copy_from_slice(&ET_EXEC.to_le_bytes());
        bytes[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
        bytes[20..24].copy_from_slice(&1_u32.to_le_bytes());
        bytes[24..32].copy_from_slice(&ENTRY.to_le_bytes());
        bytes[32..40].copy_from_slice(&(ELF64_HEADER_SIZE as u64).to_le_bytes());
        bytes[52..54].copy_from_slice(&(ELF64_HEADER_SIZE as u16).to_le_bytes());
        bytes[54..56].copy_from_slice(&(ELF64_PHDR_SIZE as u16).to_le_bytes());
        bytes[56..58].copy_from_slice(&1_u16.to_le_bytes());

        let ph = ELF64_HEADER_SIZE;
        bytes[ph..ph + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
        bytes[ph + 4..ph + 8].copy_from_slice(&(SegmentFlags::READ.bits() | SegmentFlags::EXECUTE.bits()).to_le_bytes());
        bytes[ph + 8..ph + 16].copy_from_slice(&0x1000_u64.to_le_bytes());
        bytes[ph + 16..ph + 24].copy_from_slice(&0x40_0000_u64.to_le_bytes());
        bytes[ph + 32..ph + 40].copy_from_slice(&0x1000_u64.to_le_bytes());
        bytes[ph + 40..ph + 48].copy_from_slice(&0x1000_u64.to_le_bytes());
        bytes[ph + 48..ph + 56].copy_from_slice(&(PAGE_SIZE as u64).to_le_bytes());
        bytes
    }

    fn patch_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn patch_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn patch_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn elf_parses_valid_synthetic_image() {
        let bytes = valid_image();
        let image = parse_elf64(&bytes).unwrap();
        assert_eq!(image.entry, VirtAddr::new(ENTRY));
        assert_eq!(image.len(), 1);
        assert!(!image.is_dynamic());
        let segment = image.segments()[0];
        assert_eq!(segment.vaddr, VirtAddr::new(0x40_0000));
        assert_eq!(segment.filesz, 0x1000);
        assert_eq!(segment.memsz, 0x1000);
        assert_eq!(segment.offset, 0x1000);
        assert!(segment.flags.is_valid_wx());
        assert!(segment.contains_vaddr(VirtAddr::new(ENTRY)));
    }

    #[test]
    fn elf_rejects_bad_magic_and_class_and_endianness() {
        let mut bytes = valid_image();
        bytes[1] = b'X';
        assert_eq!(parse_elf64(&bytes), Err(ElfError::BadMagic));
        let mut bytes = valid_image();
        bytes[4] = 1;
        assert_eq!(parse_elf64(&bytes), Err(ElfError::NotElf64));
        let mut bytes = valid_image();
        bytes[5] = 2;
        assert_eq!(parse_elf64(&bytes), Err(ElfError::NotLittleEndian));
    }

    #[test]
    fn elf_rejects_type_machine_and_missing_phdrs() {
        let mut bytes = valid_image();
        patch_u16(&mut bytes, 16, 1);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::UnsupportedType));

        let mut bytes = valid_image();
        patch_u16(&mut bytes, 18, 3);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::UnsupportedMachine));

        let mut bytes = valid_image();
        patch_u16(&mut bytes, 56, 0);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::NoProgramHeaders));

        let mut bytes = valid_image();
        patch_u16(&mut bytes, 56, (MAX_SEGMENTS as u16) + 1);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::TooManySegments));
    }

    #[test]
    fn elf_rejects_truncated_input_and_program_header_bounds() {
        assert_eq!(parse_elf64(&[]), Err(ElfError::TooSmall));
        let bytes = valid_image();
        assert_eq!(parse_elf64(&bytes[..63]), Err(ElfError::TooSmall));
        // Truncated program header table.
        assert_eq!(
            parse_elf64(&bytes[..ELF64_HEADER_SIZE + 10]),
            Err(ElfError::SegmentOutOfBounds)
        );
        let mut bad = valid_image();
        patch_u64(&mut bad, 32, u64::MAX);
        assert_eq!(parse_elf64(&bad), Err(ElfError::SegmentOutOfBounds));
        let mut bad = valid_image();
        patch_u16(&mut bad, 54, 32);
        assert_eq!(parse_elf64(&bad), Err(ElfError::SegmentOutOfBounds));
    }

    #[test]
    fn elf_rejects_segment_file_bounds_and_sizes() {
        let mut bytes = valid_image();
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 8, 0x1f00);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::SegmentOutOfBounds));

        let mut bytes = valid_image();
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 32, 0x2000);
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 40, 0x1000);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::SegmentOutOfBounds));

        let mut bytes = valid_image();
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 40, u64::MAX);
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 16, 0x40_1000);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::SegmentOutOfBounds));
    }

    #[test]
    fn elf_rejects_misaligned_segments() {
        let mut bytes = valid_image();
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 16, 0x40_0001);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::SegmentMisaligned));

        let mut bytes = valid_image();
        patch_u64(&mut bytes, ELF64_HEADER_SIZE + 8, 1);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::SegmentMisaligned));
    }

    #[test]
    fn elf_rejects_writable_executable_segment() {
        let mut bytes = valid_image();
        let rwx = SegmentFlags::READ.bits() | SegmentFlags::WRITE.bits() | SegmentFlags::EXECUTE.bits();
        patch_u32(&mut bytes, ELF64_HEADER_SIZE + 4, rwx);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::WxSegment));
        assert!(!SegmentFlags::from_raw(rwx).is_valid_wx());
    }

    #[test]
    fn elf_rejects_entry_outside_executable_segment() {
        let mut bytes = valid_image();
        patch_u64(&mut bytes, 24, 0x50_0000);
        assert_eq!(parse_elf64(&bytes), Err(ElfError::EntryOutOfRange));

        // Entry inside a non-executable segment is also rejected.
        let mut bytes = valid_image();
        patch_u32(
            &mut bytes,
            ELF64_HEADER_SIZE + 4,
            SegmentFlags::READ.bits(),
        );
        assert_eq!(parse_elf64(&bytes), Err(ElfError::EntryOutOfRange));
    }

    #[test]
    fn elf_accepts_et_dyn_with_executable_segment() {
        let mut bytes = valid_image();
        patch_u16(&mut bytes, 16, ET_DYN);
        let image = parse_elf64(&bytes).unwrap();
        assert!(image.is_dynamic());

        let mut bytes = valid_image();
        patch_u16(&mut bytes, 16, ET_DYN);
        patch_u32(&mut bytes, ELF64_HEADER_SIZE + 4, SegmentFlags::READ.bits());
        assert_eq!(parse_elf64(&bytes), Err(ElfError::EntryOutOfRange));
    }

    #[test]
    fn elf_never_panics_on_truncated_or_mutated_slices() {
        let bytes = valid_image();
        for len in 0..=bytes.len() {
            let slice = &bytes[..len];
            let _ = parse_elf64(slice);
        }
        // Deterministic byte mutations at many offsets must return cleanly.
        let mut mutated = bytes.clone();
        let mut state = 0x1234_5678_u32;
        for _ in 0..512 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let index = (state as usize) % mutated.len();
            mutated[index] ^= (state >> 24) as u8;
            let _ = parse_elf64(&mutated);
        }
        // Structurally valid header with absurd segment count/size is bounded.
        let mut hostile = vec![0_u8; ELF64_HEADER_SIZE];
        hostile[0..4].copy_from_slice(&ELF_MAGIC);
        hostile[4] = ELFCLASS64;
        hostile[5] = ELFDATA2LSB;
        patch_u16(&mut hostile, 16, ET_EXEC);
        patch_u16(&mut hostile, 18, EM_X86_64);
        patch_u64(&mut hostile, 32, u64::MAX);
        patch_u16(&mut hostile, 54, u16::MAX);
        patch_u16(&mut hostile, 56, u16::MAX);
        assert_eq!(parse_elf64(&hostile), Err(ElfError::TooManySegments));
    }
}
