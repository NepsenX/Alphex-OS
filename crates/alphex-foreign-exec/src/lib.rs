//! # alphex-foreign-exec
//!
//! Host-tested execution **models** for foreign binaries on Alphex OS.
//!
//! This crate models:
//! - a static Linux x86-64 ELF64 loader/execution plan (segments, stack,
//!   registers) by reusing [`alphex_compat::linux_loader`];
//! - a Linux x86-64 syscall compatibility dispatcher translating through
//!   [`alphex_linux_abi`] into [`alphex_abi`] requests and dispatching to an
//!   in-memory mock host trait;
//! - bounded classification/parsing/planning models for Windows PE64,
//!   Android ELF64 (Linux ABI subset), and macOS Mach-O, all fail-closed for
//!   unsupported execution paths.
//!
//! ## Honest scope
//!
//! This crate is safe Rust, host-tested, and **not wired into the booted
//! kernel**. It cannot load or execute foreign binaries on hardware or in the
//! kernel, does not map real virtual memory, and implements no Windows or
//! macOS native ABI runtime. Plans are plain data structures validated on the
//! host; unsupported targets return explicit typed errors.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod android;
pub mod error;
pub mod linux;
pub mod macos;
pub mod syscall;
pub mod windows;

#[cfg(test)]
mod tests;

use alphex_compat::{
    BinaryFormat, CompatPolicy, NativeArch, RuntimeRequirement, detect_arch, detect_format, plan,
};

pub use android::{AndroidClassification, AndroidElfInfo, AndroidFormat, AndroidPlan};
pub use error::{
    Arch, ForeignExecError, TargetOs, UnsupportedKind, unsupported_reason_label,
};
pub use linux::{LinuxClassification, LinuxExecutionPlan};
pub use macos::{MacOsClassification, MachOError, MachOImage};
pub use syscall::{
    AlphexSyscallHost, DispatchError, DispatchOutcome, ForeignMemory, InMemoryUserSpace,
    MockSyscallHost,
};
pub use windows::{Pe64Image, PeError, WindowsClassification};

/// Top-level classification of a foreign binary using `alphex-compat`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForeignClassification {
    /// Target OS inferred from the detected format.
    pub target: TargetOs,
    /// Detected binary format.
    pub format: BinaryFormat,
    /// Detected architecture (`alphex-compat` heuristic).
    pub arch: Arch,
    /// Runtime required by the `alphex-compat` planner.
    pub compat_runtime: RuntimeRequirement,
    /// Whether the default `alphex-compat` policy allows the plan.
    pub compat_allowed: bool,
}

fn map_native_arch(arch: NativeArch) -> Arch {
    match arch {
        NativeArch::X86_64 => Arch::X86_64,
        NativeArch::Aarch64 => Arch::Aarch64,
        NativeArch::Unknown => Arch::Unknown,
    }
}

/// Classify arbitrary bytes with `alphex-compat` detection and policy.
///
/// Android ELF64 cannot be distinguished from Linux ELF64 by header magic
/// alone; an ELF64 input is reported as [`TargetOs::Linux`] here. Use
/// [`android::classify_android`] or [`android::parse_android_elf64`] when an
/// explicit Android target is requested.
pub fn classify_foreign(bytes: &[u8], host_arch: NativeArch) -> ForeignClassification {
    let format = detect_format(bytes);
    let arch = map_native_arch(detect_arch(bytes));
    let compat = plan(bytes, host_arch, &CompatPolicy::default());
    let target = match format {
        BinaryFormat::Elf64 => TargetOs::Linux,
        BinaryFormat::Pe => TargetOs::Windows,
        BinaryFormat::MachO => TargetOs::MacOs,
        BinaryFormat::Apk => TargetOs::Android,
        BinaryFormat::Unknown => TargetOs::Unknown,
    };
    ForeignClassification {
        target,
        format,
        arch,
        compat_runtime: compat.runtime,
        compat_allowed: compat.allowed,
    }
}
