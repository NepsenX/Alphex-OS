//! Windows PE64 classification, bounded header parsing, and fail-closed plan.
//!
//! PE64 images are parsed only to classify them and validate header bounds.
//! There is no Windows native ABI, Win32 layer, or Wine runtime here, so an
//! execution plan for a valid PE64 always fails closed with
//! [`UnsupportedKind::WindowsNativeAbi`].

use std::fmt;

use alphex_compat::{BinaryFormat, CompatPolicy, NativeArch, detect_arch, detect_format, plan};

use crate::error::{Arch, ForeignExecError, TargetOs, UnsupportedKind};

/// Maximum section count accepted by the bounded PE parser.
pub const MAX_PE_SECTIONS: usize = 96;
/// PE32+ optional header magic.
pub const PE32_PLUS_MAGIC: u16 = 0x020B;
/// Size of one PE section header.
pub const PE_SECTION_HEADER_LEN: usize = 40;
/// Minimum PE32+ optional header bytes including `NumberOfRvaAndSizes`.
pub const PE32_PLUS_MIN_OPTIONAL: usize = 112;

/// Typed PE64 header parse failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PeError {
    /// Input is shorter than the 64-byte DOS header.
    TooSmall,
    /// Missing `MZ` DOS signature.
    BadDosMagic,
    /// `e_lfanew` points outside the input.
    BadLfanew,
    /// Missing `PE\0\0` signature at `e_lfanew`.
    BadPeSignature,
    /// COFF file header is truncated.
    TruncatedCoffHeader,
    /// Optional header size is too small.
    BadOptionalHeaderSize,
    /// Optional header is not PE32+ (`0x20B`).
    UnsupportedOptionalMagic(u16),
    /// Optional header or its declared extent is truncated.
    TruncatedOptionalHeader,
    /// Section count exceeds [`MAX_PE_SECTIONS`].
    TooManySections,
    /// Section table extends past the input.
    SectionTableOutOfBounds,
    /// A section's raw data or virtual range is invalid.
    SectionOutOfBounds,
    /// `SectionAlignment` or `FileAlignment` is zero or not a power of two.
    InvalidAlignment,
    /// `SizeOfImage` is zero.
    InvalidImageSize,
    /// Address-of-entry-point RVA is outside `SizeOfImage`.
    EntryOutOfRange,
    /// Alignment or address arithmetic overflowed.
    ArithmeticOverflow,
}

impl PeError {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooSmall => "too-small",
            Self::BadDosMagic => "bad-dos-magic",
            Self::BadLfanew => "bad-lfanew",
            Self::BadPeSignature => "bad-pe-signature",
            Self::TruncatedCoffHeader => "truncated-coff-header",
            Self::BadOptionalHeaderSize => "bad-optional-header-size",
            Self::UnsupportedOptionalMagic(_) => "unsupported-optional-magic",
            Self::TruncatedOptionalHeader => "truncated-optional-header",
            Self::TooManySections => "too-many-sections",
            Self::SectionTableOutOfBounds => "section-table-out-of-bounds",
            Self::SectionOutOfBounds => "section-out-of-bounds",
            Self::InvalidAlignment => "invalid-alignment",
            Self::InvalidImageSize => "invalid-image-size",
            Self::EntryOutOfRange => "entry-out-of-range",
            Self::ArithmeticOverflow => "arithmetic-overflow",
        }
    }
}

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedOptionalMagic(magic) => {
                write!(f, "unsupported-optional-magic (0x{magic:04X})")
            }
            other => f.write_str(other.as_str()),
        }
    }
}

impl std::error::Error for PeError {}

/// One bounded PE section header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeSection {
    /// Raw 8-byte section name.
    pub name: [u8; 8],
    /// Virtual size of the section.
    pub virtual_size: u32,
    /// Section virtual address (RVA).
    pub virtual_address: u32,
    /// Raw data size on disk.
    pub raw_size: u32,
    /// Raw file offset of the section data.
    pub raw_pointer: u32,
    /// Section characteristics flags.
    pub characteristics: u32,
}

impl PeSection {
    /// Whether the section has the executable characteristic (`0x2000_0000`).
    pub const fn executable(&self) -> bool {
        (self.characteristics & 0x2000_0000) != 0
    }

    /// Whether the section has the writable characteristic (`0x8000_0000`).
    pub const fn writable(&self) -> bool {
        (self.characteristics & 0x8000_0000) != 0
    }
}

/// Parsed PE32+ image metadata (no code is loaded or executed).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pe64Image {
    /// COFF machine type.
    pub machine: u16,
    /// Mapped architecture classification.
    pub arch: Arch,
    /// Preferred image base address.
    pub image_base: u64,
    /// Address-of-entry-point RVA.
    pub entry_rva: u32,
    /// Section alignment.
    pub section_alignment: u32,
    /// File alignment.
    pub file_alignment: u32,
    /// Total virtual image size.
    pub size_of_image: u32,
    /// Size of headers rounded to file alignment.
    pub size_of_headers: u32,
    /// Parsed section headers in file order.
    pub sections: Vec<PeSection>,
}

/// Classification of input for the Windows path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowsClassification {
    /// `alphex-compat` detected format.
    pub format: BinaryFormat,
    /// `alphex-compat` detected architecture.
    pub arch: Arch,
    /// Always [`TargetOs::Windows`].
    pub target: TargetOs,
    /// Whether the default `alphex-compat` policy allows a Wine plan.
    pub compat_allowed: bool,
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

fn machine_arch(machine: u16) -> Arch {
    match machine {
        0x8664 => Arch::X86_64,
        0xAA64 => Arch::Aarch64,
        0x014C => Arch::I386,
        _ => Arch::Unknown,
    }
}

/// Classify input for the Windows path using `alphex-compat`.
pub fn classify_windows(bytes: &[u8], host_arch: NativeArch) -> WindowsClassification {
    let format = detect_format(bytes);
    let arch = map_native_arch(detect_arch(bytes));
    let compat = plan(bytes, host_arch, &CompatPolicy::default());
    WindowsClassification {
        format,
        arch,
        target: TargetOs::Windows,
        compat_allowed: compat.allowed,
    }
}

/// Parse and bounds-check a PE32+ (PE64) image.
///
/// Rejects truncated headers, malformed DOS/PE offsets, PE32 images,
/// excessive section counts, out-of-bounds section tables, invalid
/// alignment, out-of-image entry points, and out-of-bounds section data.
pub fn parse_pe64(bytes: &[u8]) -> Result<Pe64Image, PeError> {
    if bytes.len() < 0x40 {
        return Err(PeError::TooSmall);
    }
    if bytes.get(0..2) != Some(b"MZ") {
        return Err(PeError::BadDosMagic);
    }
    let lfanew = usize::try_from(read_u32(bytes, 0x3C).ok_or(PeError::TooSmall)?)
        .map_err(|_| PeError::ArithmeticOverflow)?;
    let signature_end = lfanew.checked_add(4).ok_or(PeError::ArithmeticOverflow)?;
    if signature_end > bytes.len() {
        return Err(PeError::BadLfanew);
    }
    if bytes.get(lfanew..signature_end) != Some(b"PE\0\0") {
        return Err(PeError::BadPeSignature);
    }
    let coff = signature_end;
    let coff_end = coff.checked_add(20).ok_or(PeError::ArithmeticOverflow)?;
    if coff_end > bytes.len() {
        return Err(PeError::TruncatedCoffHeader);
    }
    let machine = read_u16(bytes, coff).ok_or(PeError::TruncatedCoffHeader)?;
    let section_count =
        usize::from(read_u16(bytes, coff + 2).ok_or(PeError::TruncatedCoffHeader)?);
    let optional_size =
        usize::from(read_u16(bytes, coff + 16).ok_or(PeError::TruncatedCoffHeader)?);
    if optional_size < 2 {
        return Err(PeError::BadOptionalHeaderSize);
    }
    let optional = coff_end;
    let optional_end = optional
        .checked_add(optional_size)
        .ok_or(PeError::ArithmeticOverflow)?;
    if optional_end > bytes.len() {
        return Err(PeError::TruncatedOptionalHeader);
    }
    if optional_size < PE32_PLUS_MIN_OPTIONAL {
        return Err(PeError::BadOptionalHeaderSize);
    }
    let magic = read_u16(bytes, optional).ok_or(PeError::TruncatedOptionalHeader)?;
    if magic != PE32_PLUS_MAGIC {
        return Err(PeError::UnsupportedOptionalMagic(magic));
    }
    let entry_rva = read_u32(bytes, optional + 16).ok_or(PeError::TruncatedOptionalHeader)?;
    let image_base = read_u64(bytes, optional + 24).ok_or(PeError::TruncatedOptionalHeader)?;
    let section_alignment =
        read_u32(bytes, optional + 32).ok_or(PeError::TruncatedOptionalHeader)?;
    let file_alignment =
        read_u32(bytes, optional + 36).ok_or(PeError::TruncatedOptionalHeader)?;
    let size_of_image = read_u32(bytes, optional + 56).ok_or(PeError::TruncatedOptionalHeader)?;
    let size_of_headers =
        read_u32(bytes, optional + 60).ok_or(PeError::TruncatedOptionalHeader)?;
    if section_alignment == 0
        || !section_alignment.is_power_of_two()
        || file_alignment == 0
        || !file_alignment.is_power_of_two()
    {
        return Err(PeError::InvalidAlignment);
    }
    if size_of_image == 0 {
        return Err(PeError::InvalidImageSize);
    }
    if entry_rva >= size_of_image {
        return Err(PeError::EntryOutOfRange);
    }
    if section_count > MAX_PE_SECTIONS {
        return Err(PeError::TooManySections);
    }
    let table_bytes = section_count
        .checked_mul(PE_SECTION_HEADER_LEN)
        .ok_or(PeError::ArithmeticOverflow)?;
    let table_end = optional_end
        .checked_add(table_bytes)
        .ok_or(PeError::ArithmeticOverflow)?;
    if table_end > bytes.len() {
        return Err(PeError::SectionTableOutOfBounds);
    }
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let offset = optional_end + index * PE_SECTION_HEADER_LEN;
        let name_slice = bytes
            .get(offset..offset + 8)
            .ok_or(PeError::SectionTableOutOfBounds)?;
        let mut name = [0u8; 8];
        name.copy_from_slice(name_slice);
        let virtual_size =
            read_u32(bytes, offset + 8).ok_or(PeError::SectionTableOutOfBounds)?;
        let virtual_address =
            read_u32(bytes, offset + 12).ok_or(PeError::SectionTableOutOfBounds)?;
        let raw_size = read_u32(bytes, offset + 16).ok_or(PeError::SectionTableOutOfBounds)?;
        let raw_pointer =
            read_u32(bytes, offset + 20).ok_or(PeError::SectionTableOutOfBounds)?;
        let characteristics =
            read_u32(bytes, offset + 36).ok_or(PeError::SectionTableOutOfBounds)?;
        let raw_ptr = usize::try_from(raw_pointer).map_err(|_| PeError::ArithmeticOverflow)?;
        let raw_size_usize =
            usize::try_from(raw_size).map_err(|_| PeError::ArithmeticOverflow)?;
        let raw_end = raw_ptr
            .checked_add(raw_size_usize)
            .ok_or(PeError::ArithmeticOverflow)?;
        if raw_end > bytes.len() || (raw_size > 0 && raw_end < raw_ptr) {
            return Err(PeError::SectionOutOfBounds);
        }
        let virtual_end = u64::from(virtual_address)
            .checked_add(u64::from(virtual_size))
            .ok_or(PeError::ArithmeticOverflow)?;
        if u64::from(virtual_address) >= u64::from(size_of_image)
            && virtual_size > 0
            || virtual_end > u64::from(size_of_image)
        {
            return Err(PeError::SectionOutOfBounds);
        }
        sections.push(PeSection {
            name,
            virtual_size,
            virtual_address,
            raw_size,
            raw_pointer,
            characteristics,
        });
    }
    Ok(Pe64Image {
        machine,
        arch: machine_arch(machine),
        image_base,
        entry_rva,
        section_alignment,
        file_alignment,
        size_of_image,
        size_of_headers,
        sections,
    })
}

/// Produce a Windows execution plan, always failing closed.
///
/// Malformed input returns [`ForeignExecError::Pe`]. A structurally valid
/// PE64 with a non-x86-64 machine returns
/// [`UnsupportedKind::UnsupportedArchitecture`]; a valid x86-64 PE64 returns
/// [`UnsupportedKind::WindowsNativeAbi`]. This function never returns `Ok`
/// and never claims that Windows binaries can run.
pub fn plan_windows_pe64(bytes: &[u8]) -> Result<Pe64Image, ForeignExecError> {
    let image = parse_pe64(bytes)?;
    if image.arch != Arch::X86_64 {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::Windows,
            kind: UnsupportedKind::UnsupportedArchitecture,
        });
    }
    Err(ForeignExecError::Unsupported {
        target: TargetOs::Windows,
        kind: UnsupportedKind::WindowsNativeAbi,
    })
}
