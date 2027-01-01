//! Pure-safe Linux x86-64 ELF64 user executable loader planning.
//!
//! This module validates an untrusted `ET_EXEC` x86-64 ELF64 image and
//! produces a deterministic, host-testable loading plan:
//!
//! - validated, sorted, non-overlapping page-aligned `PT_LOAD` mappings;
//! - an initial user stack image containing `argc`, `argv`, `envp`, the
//!   `auxv` entries `AT_PAGESZ`, `AT_ENTRY`, `AT_PHDR`, `AT_PHNUM`, and
//!   `AT_NULL`, plus NUL-terminated string data;
//! - initial user registers (`RIP` = entry point, `RSP` = initial stack
//!   pointer, all other registers zeroed).
//!
//! ## Scope and honest limits
//!
//! This is a **plan only**. It does not map memory, execute a process, load a
//! dynamic linker, or run Linux binaries. `PT_INTERP` is rejected because no
//! dynamic linker support exists yet, and only static `ET_EXEC` images are
//! accepted (`ET_DYN`, `ET_REL`, and `ET_CORE` are rejected).
//!
//! Every read from input bytes is bounds-checked and all arithmetic is
//! overflow-checked, so arbitrary or truncated input yields a typed
//! [`LoadError`] rather than a panic. No `unsafe` code is used.

use std::fmt;

/// Size of one x86-64 memory page in bytes.
pub const PAGE_SIZE: u64 = 4096;
/// Size of the ELF64 file header in bytes.
pub const ELF64_HEADER_SIZE: usize = 64;
/// Size of one ELF64 program header in bytes.
pub const ELF64_PHDR_SIZE: usize = 56;
/// Maximum number of program headers accepted in an image.
pub const MAX_PROGRAM_HEADERS: usize = 128;
/// Maximum number of `PT_LOAD` segments accepted in an image.
pub const MAX_LOAD_SEGMENTS: usize = 64;
/// Maximum mapped size of a single `PT_LOAD` segment (256 MiB).
pub const MAX_SEGMENT_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum total number of mapped pages across all `PT_LOAD` segments.
pub const MAX_TOTAL_PAGES: u64 = 131_072;
/// Lowest allowed user virtual address; the null page is never mappable.
pub const MIN_USER_ADDR: u64 = PAGE_SIZE;
/// Exclusive upper bound of the user address range.
pub const USER_ADDR_MAX: u64 = 0x0000_8000_0000_0000;
/// Default top address of the initial user stack (page-aligned).
pub const DEFAULT_STACK_TOP: u64 = 0x0000_7FFF_FFFF_F000;
/// Maximum number of `argv` entries accepted when building the stack.
pub const MAX_ARGS: usize = 64;
/// Maximum number of `envp` entries accepted when building the stack.
pub const MAX_ENV: usize = 64;
/// Maximum combined byte length of all `argv`/`envp` strings plus NUL bytes.
pub const MAX_STACK_STRING_BYTES: usize = 64 * 1024;
/// Maximum size of the mapped initial stack region in bytes.
pub const MAX_STACK_BYTES: u64 = 64 * 1024;

/// ELF magic bytes.
pub const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
/// ELF class for 64-bit objects (`EI_CLASS`).
pub const ELFCLASS64: u8 = 2;
/// Little-endian ELF data encoding (`EI_DATA`).
pub const ELFDATA2LSB: u8 = 1;
/// ELF object type for a fixed-address executable (`e_type`).
pub const ET_EXEC: u16 = 2;
/// ELF machine value for x86-64 (`e_machine`).
pub const EM_X86_64: u16 = 62;
/// Program header type for a loadable segment.
pub const PT_LOAD: u32 = 1;
/// Program header type for an interpreter (dynamic linker) path.
pub const PT_INTERP: u32 = 3;

/// `auxv` type: end of the auxiliary vector.
pub const AT_NULL: u64 = 0;
/// `auxv` type: address of the program headers in memory.
pub const AT_PHDR: u64 = 3;
/// `auxv` type: number of program headers.
pub const AT_PHNUM: u64 = 5;
/// `auxv` type: system page size in bytes.
pub const AT_PAGESZ: u64 = 6;
/// `auxv` type: entry point address of the executable.
pub const AT_ENTRY: u64 = 9;

const EI_VERSION: usize = 6;
const E_TYPE_OFFSET: usize = 16;
const E_MACHINE_OFFSET: usize = 18;
const E_VERSION_OFFSET: usize = 20;
const E_ENTRY_OFFSET: usize = 24;
const E_PHOFF_OFFSET: usize = 32;
const E_PHENTSIZE_OFFSET: usize = 54;
const E_PHNUM_OFFSET: usize = 56;

/// Typed validation and planning errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum LoadError {
    /// Input is shorter than the 64-byte ELF64 header.
    TooSmall,
    /// ELF magic bytes are missing or wrong.
    BadMagic,
    /// `EI_CLASS` is not `ELFCLASS64`.
    NotElf64,
    /// `EI_DATA` is not little-endian.
    NotLittleEndian,
    /// `EI_VERSION` or `e_version` is not 1.
    UnsupportedVersion,
    /// `e_type` is not `ET_EXEC` (for example `ET_DYN`, `ET_REL`, `ET_CORE`).
    UnsupportedType,
    /// `e_machine` is not x86-64.
    UnsupportedMachine,
    /// `e_phnum` is zero.
    NoProgramHeaders,
    /// `e_phnum` exceeds [`MAX_PROGRAM_HEADERS`].
    TooManyProgramHeaders,
    /// `e_phentsize` is smaller than [`ELF64_PHDR_SIZE`].
    BadProgramHeaderSize,
    /// The program-header table extends past the end of the input.
    ProgramHeadersOutOfBounds,
    /// A segment's file range (`p_offset + p_filesz`) exceeds the input.
    SegmentOutOfBounds,
    /// `p_vaddr` or `p_offset` is not page-aligned.
    SegmentMisaligned,
    /// `p_vaddr + p_memsz` (or its page-rounded end) overflowed `u64`.
    SegmentOverflow,
    /// `p_filesz` is greater than `p_memsz`.
    FileSizeExceedsMemorySize,
    /// A `PT_LOAD` segment has `p_memsz == 0`.
    EmptySegment,
    /// A segment is both writable and executable (violates W^X).
    WxSegment,
    /// A `PT_INTERP` segment is present; dynamic linking is unsupported.
    UnsupportedInterpreter,
    /// More than [`MAX_LOAD_SEGMENTS`] `PT_LOAD` segments were present.
    TooManyLoadSegments,
    /// A segment exceeds [`MAX_SEGMENT_BYTES`].
    SegmentTooLarge,
    /// Total mapped pages exceed [`MAX_TOTAL_PAGES`].
    TotalMemoryTooLarge,
    /// A segment falls in the null page or outside the user address range.
    AddressOutOfRange,
    /// Two `PT_LOAD` segments overlap after page rounding.
    OverlappingSegments,
    /// `e_entry` is not inside an executable `PT_LOAD` segment.
    EntryOutOfRange,
    /// The image contains no `PT_LOAD` segments.
    NoLoadSegments,
    /// More than [`MAX_ARGS`] `argv` entries were supplied.
    TooManyArguments,
    /// More than [`MAX_ENV`] `envp` entries were supplied.
    TooManyEnvironment,
    /// Combined string bytes for `argv`/`envp` exceed [`MAX_STACK_STRING_BYTES`].
    StackStringsTooLarge,
    /// An `argv` or `envp` string contains an interior NUL byte.
    NulByteInString,
    /// The constructed initial stack region exceeds [`MAX_STACK_BYTES`].
    StackTooLarge,
    /// The initial stack region overlaps a mapped image segment.
    StackOverlapsImage,
}

impl LoadError {
    /// Stable machine-readable label for diagnostics and tests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooSmall => "too-small",
            Self::BadMagic => "bad-magic",
            Self::NotElf64 => "not-elf64",
            Self::NotLittleEndian => "not-little-endian",
            Self::UnsupportedVersion => "unsupported-version",
            Self::UnsupportedType => "unsupported-type",
            Self::UnsupportedMachine => "unsupported-machine",
            Self::NoProgramHeaders => "no-program-headers",
            Self::TooManyProgramHeaders => "too-many-program-headers",
            Self::BadProgramHeaderSize => "bad-program-header-size",
            Self::ProgramHeadersOutOfBounds => "program-headers-out-of-bounds",
            Self::SegmentOutOfBounds => "segment-out-of-bounds",
            Self::SegmentMisaligned => "segment-misaligned",
            Self::SegmentOverflow => "segment-overflow",
            Self::FileSizeExceedsMemorySize => "file-size-exceeds-memory-size",
            Self::EmptySegment => "empty-segment",
            Self::WxSegment => "wx-segment",
            Self::UnsupportedInterpreter => "unsupported-interpreter",
            Self::TooManyLoadSegments => "too-many-load-segments",
            Self::SegmentTooLarge => "segment-too-large",
            Self::TotalMemoryTooLarge => "total-memory-too-large",
            Self::AddressOutOfRange => "address-out-of-range",
            Self::OverlappingSegments => "overlapping-segments",
            Self::EntryOutOfRange => "entry-out-of-range",
            Self::NoLoadSegments => "no-load-segments",
            Self::TooManyArguments => "too-many-arguments",
            Self::TooManyEnvironment => "too-many-environment",
            Self::StackStringsTooLarge => "stack-strings-too-large",
            Self::NulByteInString => "nul-byte-in-string",
            Self::StackTooLarge => "stack-too-large",
            Self::StackOverlapsImage => "stack-overlaps-image",
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for LoadError {}

/// ELF segment permission bits (raw `p_flags` layout: X=1, W=2, R=4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Permissions(u32);

impl Permissions {
    /// No permissions.
    pub const NONE: Self = Self(0);
    /// Execute permission (`PF_X`).
    pub const EXECUTE: Self = Self(1 << 0);
    /// Write permission (`PF_W`).
    pub const WRITE: Self = Self(1 << 1);
    /// Read permission (`PF_R`).
    pub const READ: Self = Self(1 << 2);

    /// Construct permissions from raw `p_flags` bits.
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Raw permission bits.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether this permission set includes execute access.
    pub const fn executable(self) -> bool {
        (self.0 & Self::EXECUTE.0) != 0
    }

    /// Whether this permission set includes write access.
    pub const fn writable(self) -> bool {
        (self.0 & Self::WRITE.0) != 0
    }

    /// Whether this permission set includes read access.
    pub const fn readable(self) -> bool {
        (self.0 & Self::READ.0) != 0
    }
}

/// One planned, page-aligned loadable mapping derived from a `PT_LOAD` header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadSegment {
    /// Page-aligned virtual address where the mapping starts.
    pub vaddr: u64,
    /// Page-aligned file offset copied into the mapping.
    pub file_offset: u64,
    /// Number of initialized bytes copied from `file_offset`.
    pub filesz: u64,
    /// Total number of in-memory bytes including the zero-fill tail.
    pub memsz: u64,
    /// Number of whole pages occupied by the mapping.
    pub pages: u64,
    /// Permissions applied to the mapping.
    pub permissions: Permissions,
    /// Number of zero-filled tail bytes (`memsz - filesz`).
    pub zero_fill_bytes: u64,
}

impl LoadSegment {
    /// Page-aligned exclusive end address of the mapping.
    pub const fn page_end(&self) -> Option<u64> {
        self.vaddr.checked_add(self.pages.saturating_mul(PAGE_SIZE))
    }

    /// Exclusive virtual end address of the segment's `memsz`.
    pub const fn memory_end(&self) -> Option<u64> {
        self.vaddr.checked_add(self.memsz)
    }

    /// Total mapped bytes (`pages * PAGE_SIZE`), or `None` on overflow.
    pub const fn mapped_bytes(&self) -> Option<u64> {
        self.pages.checked_mul(PAGE_SIZE)
    }
}

/// Deterministic memory loading plan for a validated ELF64 image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadPlan {
    /// Executable entry point (`e_entry`).
    pub entry: u64,
    /// File offset of the program-header table (`e_phoff`).
    pub phoff: u64,
    /// Size of one program header (`e_phentsize`).
    pub phentsize: u16,
    /// Number of program headers (`e_phnum`).
    pub phnum: u16,
    /// Virtual address of the program headers if a `PT_LOAD` segment maps
    /// `e_phoff`; `None` if the headers are not mapped by a load segment.
    pub phdr_vaddr: Option<u64>,
    /// Load segments sorted by ascending `vaddr` (never overlapping).
    pub segments: Vec<LoadSegment>,
    /// Sum of `pages` over all load segments.
    pub total_pages: u64,
    /// Total mapped bytes (`total_pages * PAGE_SIZE`).
    pub total_mapped_bytes: u64,
    /// Page-aligned start of the program break (`brk`), equal to the highest
    /// page-rounded segment end.
    pub brk_start: u64,
}

/// One `(tag, value)` pair in the initial auxiliary vector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxvEntry {
    /// Auxiliary vector type tag (for example [`AT_PAGESZ`]).
    pub tag: u64,
    /// Auxiliary vector value.
    pub value: u64,
}

/// Arguments used to construct the initial user stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StackArgs<'a> {
    /// Argument strings (`argv`); must not contain interior NUL bytes.
    pub argv: &'a [&'a [u8]],
    /// Environment strings (`envp`); must not contain interior NUL bytes.
    pub envp: &'a [&'a [u8]],
}

/// Planned initial user stack image and registers-independent layout.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InitialStack {
    /// Page-aligned base address of the mapped stack region.
    pub region_base: u64,
    /// Size of the mapped stack region in bytes (a multiple of [`PAGE_SIZE`]).
    pub region_len: u64,
    /// Exclusive top address of the stack region.
    pub stack_top: u64,
    /// Initial stack pointer; points at `argc` and is 16-byte aligned.
    pub initial_rsp: u64,
    /// Number of `argv` entries.
    pub argc: usize,
    /// Number of `envp` entries.
    pub envc: usize,
    /// Full auxiliary vector including the trailing `AT_NULL` entry.
    pub auxv: Vec<AuxvEntry>,
    /// Memory image for `[region_base, stack_top)`, zero-filled elsewhere.
    pub image: Vec<u8>,
}

impl InitialStack {
    /// Read a little-endian `u64` from the stack image at virtual `addr`.
    ///
    /// Returns `None` if `[addr, addr + 8)` is outside the mapped region.
    pub fn read_u64(&self, addr: u64) -> Option<u64> {
        let offset = addr.checked_sub(self.region_base)?;
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(8)?;
        let slice = self.image.get(start..end)?;
        Some(u64::from_le_bytes([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ]))
    }
}

/// Initial user register state for a process dispatcher.
///
/// Only `rip` (entry point) and `rsp` (initial stack pointer) are non-zero;
/// all other registers are zero and left for a future dispatcher to extend.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InitialRegisters {
    /// General-purpose accumulator.
    pub rax: u64,
    /// General-purpose register.
    pub rbx: u64,
    /// General-purpose register.
    pub rcx: u64,
    /// General-purpose register.
    pub rdx: u64,
    /// General-purpose register.
    pub rsi: u64,
    /// General-purpose register.
    pub rdi: u64,
    /// Frame pointer.
    pub rbp: u64,
    /// Stack pointer (initial stack pointer).
    pub rsp: u64,
    /// General-purpose register.
    pub r8: u64,
    /// General-purpose register.
    pub r9: u64,
    /// General-purpose register.
    pub r10: u64,
    /// General-purpose register.
    pub r11: u64,
    /// General-purpose register.
    pub r12: u64,
    /// General-purpose register.
    pub r13: u64,
    /// General-purpose register.
    pub r14: u64,
    /// General-purpose register.
    pub r15: u64,
    /// Instruction pointer (entry point).
    pub rip: u64,
    /// Flags register (zero; dispatcher must set architectural bits).
    pub rflags: u64,
}

impl InitialRegisters {
    /// Build a register plan with `rip = entry`, `rsp = rsp`, all else zero.
    pub const fn new(entry: u64, rsp: u64) -> Self {
        Self {
            rax: 0,
            rbx: 0,
            rcx: 0,
            rdx: 0,
            rsi: 0,
            rdi: 0,
            rbp: 0,
            rsp,
            r8: 0,
            r9: 0,
            r10: 0,
            r11: 0,
            r12: 0,
            r13: 0,
            r14: 0,
            r15: 0,
            rip: entry,
            rflags: 0,
        }
    }
}

/// Complete loader plan: memory mappings, initial stack, and registers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoaderPlan {
    /// Validated ELF memory loading plan.
    pub image: LoadPlan,
    /// Initial user stack image and layout.
    pub stack: InitialStack,
    /// Initial user register plan.
    pub registers: InitialRegisters,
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

fn align_down(value: u64, align: u64) -> u64 {
    value & !(align - 1)
}

/// Parse and validate an x86-64 `ET_EXEC` ELF64 image into a load plan.
///
/// All checks are performed on untrusted bytes: header identity, type,
/// machine, program-header bounds, segment file/address bounds and
/// alignment, W^X, interpreter rejection, size caps, non-overlap, and entry
/// point containment. Segments are returned sorted by `vaddr`.
pub fn parse_load_plan(bytes: &[u8]) -> Result<LoadPlan, LoadError> {
    if bytes.len() < ELF64_HEADER_SIZE {
        return Err(LoadError::TooSmall);
    }
    if bytes[0..4] != ELF_MAGIC {
        return Err(LoadError::BadMagic);
    }
    if bytes[4] != ELFCLASS64 {
        return Err(LoadError::NotElf64);
    }
    if bytes[5] != ELFDATA2LSB {
        return Err(LoadError::NotLittleEndian);
    }
    if bytes[EI_VERSION] != 1 {
        return Err(LoadError::UnsupportedVersion);
    }

    let e_type = read_u16(bytes, E_TYPE_OFFSET).ok_or(LoadError::TooSmall)?;
    let e_machine = read_u16(bytes, E_MACHINE_OFFSET).ok_or(LoadError::TooSmall)?;
    let e_version = read_u32(bytes, E_VERSION_OFFSET).ok_or(LoadError::TooSmall)?;
    let e_entry = read_u64(bytes, E_ENTRY_OFFSET).ok_or(LoadError::TooSmall)?;
    let e_phoff = read_u64(bytes, E_PHOFF_OFFSET).ok_or(LoadError::TooSmall)?;
    let e_phentsize = read_u16(bytes, E_PHENTSIZE_OFFSET).ok_or(LoadError::TooSmall)?;
    let e_phnum = read_u16(bytes, E_PHNUM_OFFSET).ok_or(LoadError::TooSmall)?;

    if e_version != 1 {
        return Err(LoadError::UnsupportedVersion);
    }
    if e_type != ET_EXEC {
        return Err(LoadError::UnsupportedType);
    }
    if e_machine != EM_X86_64 {
        return Err(LoadError::UnsupportedMachine);
    }
    if (e_phentsize as usize) < ELF64_PHDR_SIZE {
        return Err(LoadError::BadProgramHeaderSize);
    }
    if e_phnum == 0 {
        return Err(LoadError::NoProgramHeaders);
    }
    if e_phnum as usize > MAX_PROGRAM_HEADERS {
        return Err(LoadError::TooManyProgramHeaders);
    }

    let table_bytes = (e_phnum as u128) * (e_phentsize as u128);
    let table_end = (e_phoff as u128)
        .checked_add(table_bytes)
        .ok_or(LoadError::ProgramHeadersOutOfBounds)?;
    if table_end > bytes.len() as u128 {
        return Err(LoadError::ProgramHeadersOutOfBounds);
    }

    let mut segments: Vec<LoadSegment> = Vec::new();
    let mut total_pages: u64 = 0;
    let mut has_executable = false;
    for index in 0..e_phnum as usize {
        let offset = e_phoff as usize + index * e_phentsize as usize;
        let p_type = read_u32(bytes, offset).ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        if p_type == PT_INTERP {
            return Err(LoadError::UnsupportedInterpreter);
        }
        if p_type != PT_LOAD {
            continue;
        }
        if segments.len() >= MAX_LOAD_SEGMENTS {
            return Err(LoadError::TooManyLoadSegments);
        }
        let p_flags = read_u32(bytes, offset + 4).ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let p_offset = read_u64(bytes, offset + 8).ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let p_vaddr = read_u64(bytes, offset + 16).ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let p_filesz = read_u64(bytes, offset + 32).ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let p_memsz = read_u64(bytes, offset + 40).ok_or(LoadError::ProgramHeadersOutOfBounds)?;

        let permissions = Permissions::from_raw(p_flags);
        if permissions.writable() && permissions.executable() {
            return Err(LoadError::WxSegment);
        }
        if p_filesz > p_memsz {
            return Err(LoadError::FileSizeExceedsMemorySize);
        }
        if p_memsz == 0 {
            return Err(LoadError::EmptySegment);
        }
        let file_end = (p_offset as u128)
            .checked_add(p_filesz as u128)
            .ok_or(LoadError::SegmentOutOfBounds)?;
        if file_end > bytes.len() as u128 {
            return Err(LoadError::SegmentOutOfBounds);
        }
        if p_vaddr % PAGE_SIZE != 0 || p_offset % PAGE_SIZE != 0 {
            return Err(LoadError::SegmentMisaligned);
        }
        let vaddr_end = p_vaddr
            .checked_add(p_memsz)
            .ok_or(LoadError::SegmentOverflow)?;
        if p_vaddr < MIN_USER_ADDR || vaddr_end > USER_ADDR_MAX {
            return Err(LoadError::AddressOutOfRange);
        }
        if p_memsz > MAX_SEGMENT_BYTES {
            return Err(LoadError::SegmentTooLarge);
        }
        let pages = p_memsz.div_ceil(PAGE_SIZE);
        let mapped_end = pages
            .checked_mul(PAGE_SIZE)
            .and_then(|size| p_vaddr.checked_add(size))
            .ok_or(LoadError::SegmentOverflow)?;
        if mapped_end > USER_ADDR_MAX {
            return Err(LoadError::AddressOutOfRange);
        }
        total_pages = total_pages
            .checked_add(pages)
            .ok_or(LoadError::TotalMemoryTooLarge)?;
        if total_pages > MAX_TOTAL_PAGES {
            return Err(LoadError::TotalMemoryTooLarge);
        }
        if permissions.executable() {
            has_executable = true;
        }
        segments.push(LoadSegment {
            vaddr: p_vaddr,
            file_offset: p_offset,
            filesz: p_filesz,
            memsz: p_memsz,
            pages,
            permissions,
            zero_fill_bytes: p_memsz - p_filesz,
        });
    }

    if segments.is_empty() {
        return Err(LoadError::NoLoadSegments);
    }
    segments.sort_by_key(|segment| segment.vaddr);
    for pair in segments.windows(2) {
        let Some(left_end) = pair[0].page_end() else {
            return Err(LoadError::SegmentOverflow);
        };
        if left_end > pair[1].vaddr {
            return Err(LoadError::OverlappingSegments);
        }
    }

    let entry_in_executable = segments.iter().any(|segment| {
        segment.permissions.executable()
            && segment
                .memory_end()
                .is_some_and(|end| e_entry >= segment.vaddr && e_entry < end)
    });
    if !entry_in_executable || !has_executable {
        return Err(LoadError::EntryOutOfRange);
    }

    let mut max_page_end = 0u64;
    for segment in &segments {
        let Some(end) = segment.page_end() else {
            return Err(LoadError::SegmentOverflow);
        };
        if end > max_page_end {
            max_page_end = end;
        }
    }
    let total_mapped_bytes = total_pages
        .checked_mul(PAGE_SIZE)
        .ok_or(LoadError::TotalMemoryTooLarge)?;

    let mut phdr_vaddr = None;
    for segment in &segments {
        let file_start = segment.file_offset;
        let Some(file_end) = segment.file_offset.checked_add(segment.filesz) else {
            continue;
        };
        if e_phoff >= file_start && e_phoff < file_end {
            let delta = e_phoff - file_start;
            if delta < segment.memsz {
                if let Some(addr) = segment.vaddr.checked_add(delta) {
                    phdr_vaddr = Some(addr);
                }
            }
            break;
        }
    }

    Ok(LoadPlan {
        entry: e_entry,
        phoff: e_phoff,
        phentsize: e_phentsize,
        phnum: e_phnum,
        phdr_vaddr,
        segments,
        total_pages,
        total_mapped_bytes,
        brk_start: max_page_end,
    })
}

/// Build the deterministic initial user stack for `args`.
///
/// The stack is placed below [`DEFAULT_STACK_TOP`]. Its memory image has the
/// Linux x86-64 process-entry layout starting at [`InitialStack::initial_rsp`]:
/// `argc`, `argv` pointers, null, `envp` pointers, null, `auxv` pairs ending
/// with `AT_NULL`, followed by the NUL-terminated string data.
pub fn build_stack(
    args: &StackArgs<'_>,
    entry: u64,
    phdr_addr: Option<u64>,
    phnum: u16,
) -> Result<InitialStack, LoadError> {
    if args.argv.len() > MAX_ARGS {
        return Err(LoadError::TooManyArguments);
    }
    if args.envp.len() > MAX_ENV {
        return Err(LoadError::TooManyEnvironment);
    }

    let mut string_block: Vec<u8> = Vec::new();
    let mut argv_offsets: Vec<u64> = Vec::with_capacity(args.argv.len());
    let mut envp_offsets: Vec<u64> = Vec::with_capacity(args.envp.len());
    for arg in args.argv {
        if arg.contains(&0) {
            return Err(LoadError::NulByteInString);
        }
        argv_offsets.push(string_block.len() as u64);
        string_block.extend_from_slice(arg);
        string_block.push(0);
    }
    for env in args.envp {
        if env.contains(&0) {
            return Err(LoadError::NulByteInString);
        }
        envp_offsets.push(string_block.len() as u64);
        string_block.extend_from_slice(env);
        string_block.push(0);
    }
    if string_block.len() > MAX_STACK_STRING_BYTES {
        return Err(LoadError::StackStringsTooLarge);
    }

    let mut auxv: Vec<AuxvEntry> = Vec::with_capacity(5);
    auxv.push(AuxvEntry {
        tag: AT_PAGESZ,
        value: PAGE_SIZE,
    });
    auxv.push(AuxvEntry {
        tag: AT_ENTRY,
        value: entry,
    });
    auxv.push(AuxvEntry {
        tag: AT_PHDR,
        value: phdr_addr.unwrap_or(0),
    });
    auxv.push(AuxvEntry {
        tag: AT_PHNUM,
        value: phnum as u64,
    });
    auxv.push(AuxvEntry {
        tag: AT_NULL,
        value: 0,
    });

    let auxv_without_null = auxv.len() - 1;
    let table_entries = 1usize
        .checked_add(args.argv.len())
        .and_then(|n| n.checked_add(1))
        .and_then(|n| n.checked_add(args.envp.len()))
        .and_then(|n| n.checked_add(1))
        .and_then(|n| n.checked_add(2 * (auxv_without_null + 1)))
        .ok_or(LoadError::StackTooLarge)?;
    let table_bytes = (table_entries as u64)
        .checked_mul(8)
        .ok_or(LoadError::StackTooLarge)?;

    let strings_start = DEFAULT_STACK_TOP
        .checked_sub(string_block.len() as u64)
        .ok_or(LoadError::StackTooLarge)?;
    let rsp_raw = strings_start
        .checked_sub(table_bytes)
        .ok_or(LoadError::StackTooLarge)?;
    let rsp = align_down(rsp_raw, 16);
    let region_base = align_down(rsp, PAGE_SIZE);
    let region_len = DEFAULT_STACK_TOP
        .checked_sub(region_base)
        .ok_or(LoadError::StackTooLarge)?;
    if region_len == 0 || region_len > MAX_STACK_BYTES {
        return Err(LoadError::StackTooLarge);
    }
    let region_len_usize = usize::try_from(region_len).map_err(|_| LoadError::StackTooLarge)?;
    let mut image = vec![0u8; region_len_usize];

    let strings_offset =
        usize::try_from(strings_start - region_base).map_err(|_| LoadError::StackTooLarge)?;
    let strings_end = strings_offset
        .checked_add(string_block.len())
        .ok_or(LoadError::StackTooLarge)?;
    let dest = image
        .get_mut(strings_offset..strings_end)
        .ok_or(LoadError::StackTooLarge)?;
    dest.copy_from_slice(&string_block);

    let mut cursor = rsp;
    let mut write_u64 = |value: u64| -> Result<(), LoadError> {
        let offset = usize::try_from(
            cursor
                .checked_sub(region_base)
                .ok_or(LoadError::StackTooLarge)?,
        )
        .map_err(|_| LoadError::StackTooLarge)?;
        let end = offset.checked_add(8).ok_or(LoadError::StackTooLarge)?;
        let slot = image
            .get_mut(offset..end)
            .ok_or(LoadError::StackTooLarge)?;
        slot.copy_from_slice(&value.to_le_bytes());
        cursor = cursor.checked_add(8).ok_or(LoadError::StackTooLarge)?;
        Ok(())
    };

    write_u64(args.argv.len() as u64)?;
    for offset in &argv_offsets {
        let addr = strings_start
            .checked_add(*offset)
            .ok_or(LoadError::StackTooLarge)?;
        write_u64(addr)?;
    }
    write_u64(0)?;
    for offset in &envp_offsets {
        let addr = strings_start
            .checked_add(*offset)
            .ok_or(LoadError::StackTooLarge)?;
        write_u64(addr)?;
    }
    write_u64(0)?;
    for entry in &auxv {
        write_u64(entry.tag)?;
        write_u64(entry.value)?;
    }
    if cursor > strings_start {
        return Err(LoadError::StackTooLarge);
    }

    Ok(InitialStack {
        region_base,
        region_len,
        stack_top: DEFAULT_STACK_TOP,
        initial_rsp: rsp,
        argc: args.argv.len(),
        envc: args.envp.len(),
        auxv,
        image,
    })
}

/// Validate an ELF image, build its initial stack, and derive registers.
///
/// Fails with [`LoadError::StackOverlapsImage`] if the stack page range
/// overlaps any mapped segment page range.
pub fn build_loader_plan(
    bytes: &[u8],
    args: &StackArgs<'_>,
) -> Result<LoaderPlan, LoadError> {
    let image = parse_load_plan(bytes)?;
    let stack = build_stack(args, image.entry, image.phdr_vaddr, image.phnum)?;
    let stack_end = stack
        .region_base
        .checked_add(stack.region_len)
        .ok_or(LoadError::StackTooLarge)?;
    let overlaps = image.segments.iter().any(|segment| {
        segment
            .page_end()
            .is_some_and(|segment_end| stack.region_base < segment_end && segment.vaddr < stack_end)
    });
    if overlaps {
        return Err(LoadError::StackOverlapsImage);
    }
    let registers = InitialRegisters::new(image.entry, stack.initial_rsp);
    Ok(LoaderPlan {
        image,
        stack,
        registers,
    })
}

#[cfg(test)]
#[path = "linux_loader_tests.rs"]
mod tests;
