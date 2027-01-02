//! Android classification and fail-closed ELF64 Linux-ABI-subset model.
//!
//! Android native binaries in this model are static x86-64 ELF64 images
//! using the same Linux x86-64 ABI subset modeled by [`crate::linux`].
//! Android APK packages, PIE/dynamic ELF64 images requiring Bionic, and
//! non-x86-64 machines are rejected with explicit unsupported errors.
//!
//! Note: ELF64 headers do not reliably identify Android (Android binaries
//! commonly use generic ELF OSABI values), so ELF64 classification as
//! Android is an explicit caller target choice; only APK detection comes
//! from the bounded `alphex-compat` heuristic.

use std::fmt;

use alphex_compat::linux_loader::LoadError;
use alphex_compat::{BinaryFormat, CompatPolicy, NativeArch, detect_arch, detect_format, plan};

use crate::error::{Arch, ForeignExecError, TargetOs, UnsupportedKind};
use crate::linux::{LinuxExecutionPlan, plan_linux_x86_64};

const ELF64_HEADER_LEN: usize = 64;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;

/// Heuristic Android container/native format classification.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum AndroidFormat {
    /// ELF64 native executable.
    Elf64,
    /// APK package heuristic (unsupported, requires ART/Waydroid).
    Apk,
    /// Unrecognized or malformed input.
    Unknown,
}

impl AndroidFormat {
    /// Stable lowercase label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Elf64 => "elf64",
            Self::Apk => "apk",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for AndroidFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Classification of input for the Android path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AndroidClassification {
    /// Android-oriented format classification.
    pub format: AndroidFormat,
    /// Architecture detected from ELF64/PE headers (`Unknown` for APK).
    pub arch: Arch,
    /// Always [`TargetOs::Android`].
    pub target: TargetOs,
    /// Whether the default `alphex-compat` policy allows a plan.
    pub compat_allowed: bool,
}

/// Bounded parsed metadata for a static Android x86-64 ELF64 image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AndroidElfInfo {
    /// ELF `e_type` (always `ET_EXEC` = 2 for accepted plans).
    pub elf_type: u16,
    /// ELF `e_machine` (always `EM_X86_64` = 62 for accepted plans).
    pub machine: u16,
    /// Entry point address.
    pub entry: u64,
    /// Program-header count.
    pub phnum: u16,
    /// Program-header entry size.
    pub phentsize: u16,
    /// Always `true`; dynamic images are rejected earlier.
    pub static_image: bool,
}

/// Host-testable Android execution-plan model over the Linux ABI subset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AndroidPlan {
    /// Parsed Android ELF64 header metadata.
    pub info: AndroidElfInfo,
    /// Reused Linux x86-64 static loader plan (data only).
    pub linux: LinuxExecutionPlan,
}

fn map_native_arch(arch: NativeArch) -> Arch {
    match arch {
        NativeArch::X86_64 => Arch::X86_64,
        NativeArch::Aarch64 => Arch::Aarch64,
        NativeArch::Unknown => Arch::Unknown,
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

/// Classify input for the Android path using `alphex-compat`.
pub fn classify_android(bytes: &[u8], host_arch: NativeArch) -> AndroidClassification {
    let compat_format = detect_format(bytes);
    let format = match compat_format {
        BinaryFormat::Elf64 => AndroidFormat::Elf64,
        BinaryFormat::Apk => AndroidFormat::Apk,
        _ => AndroidFormat::Unknown,
    };
    let arch = map_native_arch(detect_arch(bytes));
    let compat = plan(bytes, host_arch, &CompatPolicy::default());
    AndroidClassification {
        format,
        arch,
        target: TargetOs::Android,
        compat_allowed: compat.allowed,
    }
}

/// Parse a static Android x86-64 ELF64 header/table with fail-closed checks.
///
/// APK input is rejected as [`UnsupportedKind::AndroidApk`]. Non-x86-64
/// machines are rejected as [`UnsupportedKind::UnsupportedArchitecture`].
/// PIE/`ET_DYN`, `PT_INTERP`, and `PT_DYNAMIC` images are rejected as
/// [`UnsupportedKind::AndroidDynamicLinking`] because Bionic dynamic linking
/// is not modeled.
pub fn parse_android_elf64(bytes: &[u8]) -> Result<AndroidElfInfo, ForeignExecError> {
    let classification = classify_android(bytes, NativeArch::X86_64);
    match classification.format {
        AndroidFormat::Apk => {
            return Err(ForeignExecError::Unsupported {
                target: TargetOs::Android,
                kind: UnsupportedKind::AndroidApk,
            });
        }
        AndroidFormat::Elf64 => {}
        AndroidFormat::Unknown => {
            return Err(ForeignExecError::Unsupported {
                target: TargetOs::Android,
                kind: UnsupportedKind::UnsupportedFormat,
            });
        }
    }
    if classification.arch != Arch::X86_64 {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::UnsupportedArchitecture,
        });
    }
    if bytes.len() < ELF64_HEADER_LEN {
        return Err(ForeignExecError::Elf(LoadError::TooSmall));
    }
    if bytes[0..4] != [0x7F, b'E', b'L', b'F'] {
        return Err(ForeignExecError::Elf(LoadError::BadMagic));
    }
    if bytes[4] != ELFCLASS64 {
        return Err(ForeignExecError::Elf(LoadError::NotElf64));
    }
    if bytes[5] != ELFDATA2LSB {
        return Err(ForeignExecError::Elf(LoadError::NotLittleEndian));
    }
    let elf_type = read_u16(bytes, 16).ok_or(ForeignExecError::Elf(LoadError::TooSmall))?;
    let machine = read_u16(bytes, 18).ok_or(ForeignExecError::Elf(LoadError::TooSmall))?;
    if machine != EM_X86_64 {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::UnsupportedArchitecture,
        });
    }
    if elf_type == ET_DYN {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::AndroidDynamicLinking,
        });
    }
    if elf_type != ET_EXEC {
        return Err(ForeignExecError::Elf(LoadError::UnsupportedType));
    }
    let entry = read_u64(bytes, 24).ok_or(ForeignExecError::Elf(LoadError::TooSmall))?;
    let phoff = read_u64(bytes, 32).ok_or(ForeignExecError::Elf(LoadError::TooSmall))?;
    let phentsize = read_u16(bytes, 54).ok_or(ForeignExecError::Elf(LoadError::TooSmall))?;
    let phnum = read_u16(bytes, 56).ok_or(ForeignExecError::Elf(LoadError::TooSmall))?;
    if (phentsize as usize) < 56 {
        return Err(ForeignExecError::Elf(LoadError::BadProgramHeaderSize));
    }
    let table_bytes = u128::from(phnum) * u128::from(phentsize);
    let table_end = u128::from(phoff) + table_bytes;
    if table_end > bytes.len() as u128 {
        return Err(ForeignExecError::Elf(LoadError::ProgramHeadersOutOfBounds));
    }
    let phoff_usize = usize::try_from(phoff).map_err(|_| {
        ForeignExecError::Elf(LoadError::ProgramHeadersOutOfBounds)
    })?;
    for index in 0..usize::from(phnum) {
        let offset = index
            .checked_mul(usize::from(phentsize))
            .and_then(|delta| phoff_usize.checked_add(delta))
            .ok_or(ForeignExecError::Elf(LoadError::ProgramHeadersOutOfBounds))?;
        let p_type = read_u32(bytes, offset)
            .ok_or(ForeignExecError::Elf(LoadError::ProgramHeadersOutOfBounds))?;
        if p_type == PT_INTERP || p_type == PT_DYNAMIC {
            return Err(ForeignExecError::Unsupported {
                target: TargetOs::Android,
                kind: UnsupportedKind::AndroidDynamicLinking,
            });
        }
    }
    Ok(AndroidElfInfo {
        elf_type,
        machine,
        entry,
        phnum,
        phentsize,
        static_image: true,
    })
}

/// Build an Android execution-plan model over the Linux x86-64 ABI subset.
///
/// Static x86-64 ELF64 images are planned using [`plan_linux_x86_64`]; APK,
/// PIE, `PT_INTERP`, `PT_DYNAMIC`, and non-x86-64 inputs fail closed with
/// typed unsupported errors. This is still a data-only host model, not an
/// Android/Bionic runtime.
pub fn plan_android(
    bytes: &[u8],
    args: &alphex_compat::linux_loader::StackArgs<'_>,
) -> Result<AndroidPlan, ForeignExecError> {
    let info = parse_android_elf64(bytes)?;
    let linux = plan_linux_x86_64(bytes, args).map_err(|error| match error {
        ForeignExecError::DynamicLinkingUnsupported | ForeignExecError::Elf(LoadError::UnsupportedInterpreter) => {
            ForeignExecError::Unsupported {
                target: TargetOs::Android,
                kind: UnsupportedKind::AndroidDynamicLinking,
            }
        }
        other => other,
    })?;
    Ok(AndroidPlan { info, linux })
}
