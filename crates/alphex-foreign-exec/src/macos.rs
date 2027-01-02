//! macOS Mach-O classification, bounded header parsing, and fail-closed plan.
//!
//! Thin 64-bit Mach-O headers (both byte orders) and universal/fat headers
//! are parsed only for classification and bounds validation. There is no
//! macOS native ABI, dyld, or Mach syscall runtime here, so every valid
//! Mach-O execution plan fails closed.

use std::fmt;

use alphex_compat::{BinaryFormat, CompatPolicy, NativeArch, detect_arch, detect_format, plan};

use crate::error::{Arch, ForeignExecError, TargetOs, UnsupportedKind};

/// Maximum number of architectures accepted in a universal/fat header.
pub const MAX_FAT_ARCHS: usize = 32;
/// Maximum number of load commands accepted in a thin 64-bit header.
pub const MAX_LOAD_COMMANDS: u32 = 4096;
/// Thin 64-bit Mach-O header length.
pub const MACHO64_HEADER_LEN: usize = 32;
/// `LC_MAIN` load-command value.
pub const LC_MAIN: u32 = 0x8000_0028;
/// CPU type for x86-64.
pub const CPU_TYPE_X86_64: u32 = 0x0100_0007;
/// CPU type for ARM64.
pub const CPU_TYPE_ARM64: u32 = 0x0100_000C;

/// Typed Mach-O parse failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum MachOError {
    /// Input is too short for a header.
    TooSmall,
    /// Magic is not a supported Mach-O/fat magic.
    UnsupportedMagic([u8; 4]),
    /// 32-bit Mach-O images are not modeled.
    UnsupportedBits,
    /// Thin header is truncated.
    TruncatedHeader,
    /// `sizeofcmds` extends beyond the input.
    LoadCommandsOutOfBounds,
    /// Load-command count exceeds [`MAX_LOAD_COMMANDS`].
    TooManyLoadCommands,
    /// A load command has an invalid size or crosses `sizeofcmds`.
    BadLoadCommand,
    /// Load commands do not fill `sizeofcmds` exactly.
    LoadCommandsSizeMismatch,
    /// `LC_MAIN` entry offset is outside the input.
    EntryOutOfRange,
    /// Universal header is truncated.
    TruncatedFatHeader,
    /// Universal architecture count exceeds [`MAX_FAT_ARCHS`].
    TooManyFatArchs,
    /// Universal architecture table extends past the input.
    FatTableOutOfBounds,
    /// A universal slice offset/size is out of bounds.
    FatSliceOutOfBounds,
    /// Arithmetic overflow while parsing offsets or sizes.
    ArithmeticOverflow,
}

impl MachOError {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooSmall => "too-small",
            Self::UnsupportedMagic(_) => "unsupported-magic",
            Self::UnsupportedBits => "unsupported-bits",
            Self::TruncatedHeader => "truncated-header",
            Self::LoadCommandsOutOfBounds => "load-commands-out-of-bounds",
            Self::TooManyLoadCommands => "too-many-load-commands",
            Self::BadLoadCommand => "bad-load-command",
            Self::LoadCommandsSizeMismatch => "load-commands-size-mismatch",
            Self::EntryOutOfRange => "entry-out-of-range",
            Self::TruncatedFatHeader => "truncated-fat-header",
            Self::TooManyFatArchs => "too-many-fat-archs",
            Self::FatTableOutOfBounds => "fat-table-out-of-bounds",
            Self::FatSliceOutOfBounds => "fat-slice-out-of-bounds",
            Self::ArithmeticOverflow => "arithmetic-overflow",
        }
    }
}

impl fmt::Display for MachOError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedMagic(magic) => {
                write!(f, "unsupported-magic ({magic:02X?})")
            }
            other => f.write_str(other.as_str()),
        }
    }
}

impl std::error::Error for MachOError {}

/// One architecture slice in a universal/fat Mach-O.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MachOFatArch {
    /// Mach-O `cputype`.
    pub cputype: u32,
    /// Mapped architecture classification.
    pub arch: Arch,
    /// File offset of the slice.
    pub offset: u64,
    /// Size of the slice in bytes.
    pub size: u64,
}

/// Parsed Mach-O metadata (no dyld loading or execution is modeled).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MachOImage {
    /// Whether this is a universal/fat container.
    pub universal: bool,
    /// Architecture of a thin image, or `Unknown` for fat containers.
    pub arch: Arch,
    /// Thin `cputype` (zero for fat containers).
    pub cputype: u32,
    /// Mach-O `filetype` (zero for fat containers).
    pub file_type: u32,
    /// Thin load-command count.
    pub ncmds: u32,
    /// Thin load-command bytes.
    pub sizeofcmds: u32,
    /// Optional `LC_MAIN` entry file offset.
    pub entry_off: Option<u64>,
    /// Fat slice descriptors (empty for thin images).
    pub fat_arches: Vec<MachOFatArch>,
}

/// Classification of input for the macOS path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacOsClassification {
    /// `alphex-compat` detected format.
    pub format: BinaryFormat,
    /// `alphex-compat` detected architecture (magic-only for Mach-O).
    pub arch: Arch,
    /// Always [`TargetOs::MacOs`].
    pub target: TargetOs,
    /// Whether the default `alphex-compat` policy allows a research plan.
    pub compat_allowed: bool,
}

fn map_native_arch(arch: NativeArch) -> Arch {
    match arch {
        NativeArch::X86_64 => Arch::X86_64,
        NativeArch::Aarch64 => Arch::Aarch64,
        NativeArch::Unknown => Arch::Unknown,
    }
}

fn cpu_arch(cputype: u32) -> Arch {
    match cputype {
        CPU_TYPE_X86_64 => Arch::X86_64,
        CPU_TYPE_ARM64 => Arch::Aarch64,
        7 => Arch::I386,
        12 => Arch::Arm,
        _ => Arch::Unknown,
    }
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_be(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    Some(u64::from_be_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn read_u32(bytes: &[u8], offset: usize, big_endian: bool) -> Option<u32> {
    if big_endian {
        read_u32_be(bytes, offset)
    } else {
        let end = offset.checked_add(4)?;
        let slice = bytes.get(offset..end)?;
        Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }
}

fn read_u64(bytes: &[u8], offset: usize, big_endian: bool) -> Option<u64> {
    if big_endian {
        read_u64_be(bytes, offset)
    } else {
        let end = offset.checked_add(8)?;
        let slice = bytes.get(offset..end)?;
        Some(u64::from_le_bytes([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ]))
    }
}

/// Classify input for the macOS path using `alphex-compat`.
pub fn classify_macos(bytes: &[u8], host_arch: NativeArch) -> MacOsClassification {
    let format = detect_format(bytes);
    let arch = map_native_arch(detect_arch(bytes));
    let compat = plan(bytes, host_arch, &CompatPolicy::default());
    MacOsClassification {
        format,
        arch,
        target: TargetOs::MacOs,
        compat_allowed: compat.allowed,
    }
}

fn parse_thin64(bytes: &[u8], big_endian: bool) -> Result<MachOImage, MachOError> {
    if bytes.len() < MACHO64_HEADER_LEN {
        return Err(MachOError::TruncatedHeader);
    }
    let cputype = read_u32(bytes, 4, big_endian).ok_or(MachOError::TruncatedHeader)?;
    let file_type = read_u32(bytes, 12, big_endian).ok_or(MachOError::TruncatedHeader)?;
    let ncmds = read_u32(bytes, 16, big_endian).ok_or(MachOError::TruncatedHeader)?;
    let sizeofcmds = read_u32(bytes, 20, big_endian).ok_or(MachOError::TruncatedHeader)?;
    if ncmds > MAX_LOAD_COMMANDS {
        return Err(MachOError::TooManyLoadCommands);
    }
    let end = MACHO64_HEADER_LEN
        .checked_add(
            usize::try_from(sizeofcmds).map_err(|_| MachOError::ArithmeticOverflow)?,
        )
        .ok_or(MachOError::ArithmeticOverflow)?;
    if end > bytes.len() {
        return Err(MachOError::LoadCommandsOutOfBounds);
    }
    let mut cursor = MACHO64_HEADER_LEN;
    let mut entry_off = None;
    for _ in 0..ncmds {
        let cmd_end = cursor.checked_add(8).ok_or(MachOError::ArithmeticOverflow)?;
        if cmd_end > end {
            return Err(MachOError::BadLoadCommand);
        }
        let cmd = read_u32(bytes, cursor, big_endian).ok_or(MachOError::BadLoadCommand)?;
        let cmdsize = read_u32(bytes, cursor + 4, big_endian).ok_or(MachOError::BadLoadCommand)?;
        let cmdsize = usize::try_from(cmdsize).map_err(|_| MachOError::ArithmeticOverflow)?;
        if cmdsize < 8 || cmdsize % 4 != 0 {
            return Err(MachOError::BadLoadCommand);
        }
        let next = cursor
            .checked_add(cmdsize)
            .ok_or(MachOError::ArithmeticOverflow)?;
        if next > end {
            return Err(MachOError::BadLoadCommand);
        }
        if cmd == LC_MAIN {
            if cmdsize < 24 {
                return Err(MachOError::BadLoadCommand);
            }
            let entry = read_u64(bytes, cursor + 8, big_endian).ok_or(MachOError::BadLoadCommand)?;
            if entry >= u64::try_from(bytes.len()).map_err(|_| MachOError::ArithmeticOverflow)? {
                return Err(MachOError::EntryOutOfRange);
            }
            entry_off = Some(entry);
        }
        cursor = next;
    }
    if cursor != end {
        return Err(MachOError::LoadCommandsSizeMismatch);
    }
    Ok(MachOImage {
        universal: false,
        arch: cpu_arch(cputype),
        cputype,
        file_type,
        ncmds,
        sizeofcmds,
        entry_off,
        fat_arches: Vec::new(),
    })
}

fn parse_fat(bytes: &[u8], entries_are_64: bool) -> Result<MachOImage, MachOError> {
    if bytes.len() < 8 {
        return Err(MachOError::TruncatedFatHeader);
    }
    let count = usize::try_from(read_u32_be(bytes, 4).ok_or(MachOError::TruncatedFatHeader)?)
        .map_err(|_| MachOError::ArithmeticOverflow)?;
    if count > MAX_FAT_ARCHS {
        return Err(MachOError::TooManyFatArchs);
    }
    let entry_size = if entries_are_64 { 32usize } else { 20usize };
    let table_end = 8usize
        .checked_add(count.checked_mul(entry_size).ok_or(MachOError::ArithmeticOverflow)?)
        .ok_or(MachOError::ArithmeticOverflow)?;
    if table_end > bytes.len() {
        return Err(MachOError::FatTableOutOfBounds);
    }
    let mut arches = Vec::with_capacity(count);
    for index in 0..count {
        let offset = 8 + index * entry_size;
        let cputype = read_u32_be(bytes, offset).ok_or(MachOError::FatTableOutOfBounds)?;
        let (slice_offset, slice_size) = if entries_are_64 {
            (
                read_u64_be(bytes, offset + 8).ok_or(MachOError::FatTableOutOfBounds)?,
                read_u64_be(bytes, offset + 16).ok_or(MachOError::FatTableOutOfBounds)?,
            )
        } else {
            (
                u64::from(read_u32_be(bytes, offset + 8).ok_or(MachOError::FatTableOutOfBounds)?),
                u64::from(read_u32_be(bytes, offset + 12).ok_or(MachOError::FatTableOutOfBounds)?),
            )
        };
        let slice_end = slice_offset
            .checked_add(slice_size)
            .ok_or(MachOError::ArithmeticOverflow)?;
        if slice_end > u64::try_from(bytes.len()).map_err(|_| MachOError::ArithmeticOverflow)? {
            return Err(MachOError::FatSliceOutOfBounds);
        }
        arches.push(MachOFatArch {
            cputype,
            arch: cpu_arch(cputype),
            offset: slice_offset,
            size: slice_size,
        });
    }
    Ok(MachOImage {
        universal: true,
        arch: Arch::Unknown,
        cputype: 0,
        file_type: 0,
        ncmds: 0,
        sizeofcmds: 0,
        entry_off: None,
        fat_arches: arches,
    })
}

/// Parse and bounds-check a 64-bit Mach-O or universal/fat Mach-O image.
pub fn parse_macho64(bytes: &[u8]) -> Result<MachOImage, MachOError> {
    if bytes.len() < 4 {
        return Err(MachOError::TooSmall);
    }
    let head = [bytes[0], bytes[1], bytes[2], bytes[3]];
    match head {
        [0xCF, 0xFA, 0xED, 0xFE] => parse_thin64(bytes, false),
        [0xFE, 0xED, 0xFA, 0xCF] => parse_thin64(bytes, true),
        [0xCE, 0xFA, 0xED, 0xFE] | [0xFE, 0xED, 0xFA, 0xCE] => Err(MachOError::UnsupportedBits),
        [0xCA, 0xFE, 0xBA, 0xBE] => parse_fat(bytes, false),
        [0xCA, 0xFE, 0xBA, 0xBF] => parse_fat(bytes, true),
        other => Err(MachOError::UnsupportedMagic(other)),
    }
}

/// Produce a macOS execution plan, always failing closed.
///
/// Malformed input returns [`ForeignExecError::MachO`]. Valid Mach-O input
/// with an unsupported non-x86-64 thin architecture returns
/// [`UnsupportedKind::UnsupportedArchitecture`]; all other valid Mach-O
/// images return [`UnsupportedKind::MacOsNativeAbi`]. This function never
/// returns `Ok` and never claims that Mach-O binaries can run.
pub fn plan_macos_macho(bytes: &[u8]) -> Result<MachOImage, ForeignExecError> {
    let image = parse_macho64(bytes)?;
    if !image.universal && image.arch != Arch::X86_64 {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::MacOs,
            kind: UnsupportedKind::UnsupportedArchitecture,
        });
    }
    Err(ForeignExecError::Unsupported {
        target: TargetOs::MacOs,
        kind: UnsupportedKind::MacOsNativeAbi,
    })
}
