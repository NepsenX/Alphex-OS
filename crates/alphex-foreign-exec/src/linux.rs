//! Linux x86-64 static ELF64 execution-plan model.
//!
//! This module reuses [`alphex_compat::linux_loader`] for bounded ELF64
//! validation, virtual-memory segment layout, initial stack construction, and
//! initial register setup. It adds an explicit `PT_DYNAMIC` rejection so the
//! modeled path only accepts fully static `ET_EXEC` images.
//!
//! The result is a **data-only plan**. No memory is mapped, no process is
//! created, and no instruction is executed.

use alphex_compat::linux_loader::{
    build_loader_plan, InitialStack, LoadError, LoadPlan, LoaderPlan, StackArgs,
};
use alphex_compat::{BinaryFormat, CompatPolicy, NativeArch, detect_arch, detect_format, plan};

use crate::error::{Arch, ForeignExecError, TargetOs, UnsupportedKind};

/// `PT_DYNAMIC` program-header type (ELF64).
pub const PT_DYNAMIC: u32 = 2;

/// Classification of input for the Linux x86-64 static path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinuxClassification {
    /// Detected format (must be ELF64 for the loader path).
    pub format: BinaryFormat,
    /// Detected architecture.
    pub arch: Arch,
    /// Always [`TargetOs::Linux`].
    pub target: TargetOs,
    /// Whether `alphex-compat` considers this a native ELF64 plan.
    pub compat_native_allowed: bool,
}

/// Host-testable execution-plan model for a static Linux x86-64 ELF64.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinuxExecutionPlan {
    /// Underlying validated loader plan (segments, stack, registers).
    pub loader: LoaderPlan,
}

impl LinuxExecutionPlan {
    /// Executable entry point from the ELF header.
    pub const fn entry(&self) -> u64 {
        self.loader.image.entry
    }

    /// Validated, sorted, page-aligned load segments.
    pub fn segments(&self) -> &[alphex_compat::linux_loader::LoadSegment] {
        &self.loader.image.segments
    }

    /// Deterministic initial stack image and layout.
    pub const fn stack(&self) -> &InitialStack {
        &self.loader.stack
    }

    /// Initial user register state (`RIP` entry, `RSP` stack pointer).
    pub const fn registers(&self) -> &alphex_compat::linux_loader::InitialRegisters {
        &self.loader.registers
    }

    /// Validated image layout summary.
    pub const fn image(&self) -> &LoadPlan {
        &self.loader.image
    }
}

/// Classify arbitrary bytes for the Linux x86-64 path using `alphex-compat`.
pub fn classify_linux(bytes: &[u8]) -> LinuxClassification {
    let format = detect_format(bytes);
    let native_arch = detect_arch(bytes);
    let compat = plan(bytes, NativeArch::X86_64, &CompatPolicy::default());
    LinuxClassification {
        format,
        arch: map_native_arch(native_arch),
        target: TargetOs::Linux,
        compat_native_allowed: compat.allowed,
    }
}

fn map_native_arch(arch: NativeArch) -> Arch {
    match arch {
        NativeArch::X86_64 => Arch::X86_64,
        NativeArch::Aarch64 => Arch::Aarch64,
        NativeArch::Unknown => Arch::Unknown,
    }
}

/// Return whether any program header is `PT_DYNAMIC`.
///
/// The caller must pass an ELF64 header layout already validated by
/// `alphex_compat::linux_loader`; every access is still bounds-checked.
fn has_dynamic_segment(bytes: &[u8], image: &LoadPlan) -> Result<bool, LoadError> {
    let phoff = usize::try_from(image.phoff).map_err(|_| LoadError::ProgramHeadersOutOfBounds)?;
    let phentsize = image.phentsize as usize;
    let phnum = image.phnum as usize;
    for index in 0..phnum {
        let offset = index
            .checked_mul(phentsize)
            .and_then(|delta| phoff.checked_add(delta))
            .ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let end = offset
            .checked_add(4)
            .ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let slice = bytes
            .get(offset..end)
            .ok_or(LoadError::ProgramHeadersOutOfBounds)?;
        let p_type = u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
        if p_type == PT_DYNAMIC {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Build a static Linux x86-64 ELF64 execution-plan model.
///
/// Rejects malformed headers, non-`ET_EXEC` images, non-x86-64 machines,
/// `PT_INTERP`, `PT_DYNAMIC`, invalid/overlapping/misaligned segments, W^X
/// segments, address/size overflows, out-of-range entry points, and invalid
/// stack arguments through the shared `alphex-compat` loader and this crate's
/// dynamic-segment check.
pub fn plan_linux_x86_64(
    bytes: &[u8],
    args: &StackArgs<'_>,
) -> Result<LinuxExecutionPlan, ForeignExecError> {
    let loader = build_loader_plan(bytes, args).map_err(|error| match error {
        LoadError::UnsupportedInterpreter => ForeignExecError::DynamicLinkingUnsupported,
        other => ForeignExecError::Elf(other),
    })?;
    if has_dynamic_segment(bytes, &loader.image)? {
        return Err(ForeignExecError::DynamicLinkingUnsupported);
    }
    Ok(LinuxExecutionPlan { loader })
}

/// Classify and plan Linux input, failing closed for non-ELF64/non-x86-64.
pub fn classify_and_plan_linux(
    bytes: &[u8],
    args: &StackArgs<'_>,
) -> Result<LinuxExecutionPlan, ForeignExecError> {
    let classification = classify_linux(bytes);
    if classification.format != BinaryFormat::Elf64 {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::Linux,
            kind: UnsupportedKind::UnsupportedFormat,
        });
    }
    if classification.arch != Arch::X86_64 {
        return Err(ForeignExecError::Unsupported {
            target: TargetOs::Linux,
            kind: UnsupportedKind::UnsupportedArchitecture,
        });
    }
    plan_linux_x86_64(bytes, args)
}
