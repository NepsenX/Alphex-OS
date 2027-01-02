//! Shared classification types and errors for foreign binary execution models.

use std::fmt;

use alphex_compat::linux_loader::LoadError;
use alphex_linux_abi::UnsupportedReason;

/// Operating-system ABI target associated with a foreign binary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum TargetOs {
    /// Linux x86-64 ABI (static ELF64 model path).
    Linux,
    /// Android native ELF64 using the modeled Linux x86-64 ABI subset.
    Android,
    /// Microsoft Windows PE64 (classification/parsing only; unsupported).
    Windows,
    /// Apple macOS Mach-O (classification/parsing only; unsupported).
    MacOs,
    /// Unrecognized or malformed input.
    Unknown,
}

impl TargetOs {
    /// Stable lowercase label used in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Android => "android",
            Self::Windows => "windows",
            Self::MacOs => "macos",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for TargetOs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Architecture detected from a parsed binary header.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Arch {
    /// x86-64 (`EM_X86_64`, PE machine 0x8664, Mach-O CPU_TYPE_X86_64).
    X86_64,
    /// AArch64 (`EM_AARCH64`, PE machine 0xAA64, Mach-O CPU_TYPE_ARM64).
    Aarch64,
    /// 32-bit x86 (unsupported by every execution model here).
    I386,
    /// 32-bit ARM (unsupported by every execution model here).
    Arm,
    /// Unrecognized or unsupported architecture.
    Unknown,
}

impl Arch {
    /// Stable lowercase label used in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
            Self::I386 => "i386",
            Self::Arm => "arm",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed reason an execution plan is explicitly refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum UnsupportedKind {
    /// Windows PE64 has no native ABI runtime or emulation model here.
    WindowsNativeAbi,
    /// macOS Mach-O has no native ABI runtime or emulation model here.
    MacOsNativeAbi,
    /// Android APK packages require Waydroid/ART, which is not modeled.
    AndroidApk,
    /// Android ELF64 dynamic linking/Bionic is not modeled.
    AndroidDynamicLinking,
    /// Target architecture is not x86-64.
    UnsupportedArchitecture,
    /// Input format is not the one required by the requested plan.
    UnsupportedFormat,
}

impl UnsupportedKind {
    /// Stable human-readable explanation.
    pub const fn description(self) -> &'static str {
        match self {
            Self::WindowsNativeAbi => {
                "Windows PE64 native ABI execution is not implemented; fail closed"
            }
            Self::MacOsNativeAbi => {
                "macOS Mach-O native ABI execution is not implemented; fail closed"
            }
            Self::AndroidApk => {
                "Android APK packages require ART/Waydroid and are not modeled; fail closed"
            }
            Self::AndroidDynamicLinking => {
                "Android dynamic linker/Bionic ELF64 image is not modeled; fail closed"
            }
            Self::UnsupportedArchitecture => {
                "foreign binary architecture is not supported by this execution model"
            }
            Self::UnsupportedFormat => {
                "foreign binary format is not supported by this execution model"
            }
        }
    }
}

/// Top-level error for foreign execution planning.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ForeignExecError {
    /// Static ELF64 validation or loader planning failed.
    Elf(LoadError),
    /// A dynamic ELF64 image (`PT_INTERP` or `PT_DYNAMIC`) was rejected.
    DynamicLinkingUnsupported,
    /// A valid but unsupported target was refused fail-closed.
    Unsupported {
        /// Target OS whose execution path was refused.
        target: TargetOs,
        /// Typed refusal reason.
        kind: UnsupportedKind,
    },
    /// Windows PE64 header parsing failed.
    Pe(crate::windows::PeError),
    /// macOS Mach-O header parsing failed.
    MachO(crate::macos::MachOError),
    /// Linux syscall dispatch/translation failed.
    Syscall(crate::syscall::DispatchError),
}

impl From<LoadError> for ForeignExecError {
    fn from(error: LoadError) -> Self {
        Self::Elf(error)
    }
}

impl From<crate::windows::PeError> for ForeignExecError {
    fn from(error: crate::windows::PeError) -> Self {
        Self::Pe(error)
    }
}

impl From<crate::macos::MachOError> for ForeignExecError {
    fn from(error: crate::macos::MachOError) -> Self {
        Self::MachO(error)
    }
}

impl From<crate::syscall::DispatchError> for ForeignExecError {
    fn from(error: crate::syscall::DispatchError) -> Self {
        Self::Syscall(error)
    }
}

impl fmt::Display for ForeignExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elf(error) => write!(f, "ELF64 loader plan rejected: {error}"),
            Self::DynamicLinkingUnsupported => {
                f.write_str("dynamic ELF64 image is unsupported (PT_INTERP/PT_DYNAMIC rejected)")
            }
            Self::Unsupported { target, kind } => write!(f, "unsupported {target}: {kind:?}"),
            Self::Pe(error) => write!(f, "Windows PE64 parse rejected: {error}"),
            Self::MachO(error) => write!(f, "macOS Mach-O parse rejected: {error}"),
            Self::Syscall(error) => write!(f, "foreign syscall rejected: {error}"),
        }
    }
}

impl std::error::Error for ForeignExecError {}

/// Convert a Linux translation `UnsupportedReason` into a stable label.
pub fn unsupported_reason_label(reason: UnsupportedReason) -> &'static str {
    match reason {
        UnsupportedReason::UnknownSyscall => "unknown-syscall",
        UnsupportedReason::NoNativeEquivalent => "no-native-equivalent",
        UnsupportedReason::StructLayoutMismatch => "struct-layout-mismatch",
        UnsupportedReason::MemoryManagement => "memory-management",
        UnsupportedReason::FilesystemOperation => "filesystem-operation",
        UnsupportedReason::DescriptorControl => "descriptor-control",
        UnsupportedReason::ProcessControl => "process-control",
        UnsupportedReason::SignalHandling => "signal-handling",
        UnsupportedReason::TimeOperation => "time-operation",
        UnsupportedReason::WaitOperation => "wait-operation",
        UnsupportedReason::Networking => "networking",
        UnsupportedReason::Synchronization => "synchronization",
        UnsupportedReason::KernelControl => "kernel-control",
        UnsupportedReason::Randomness => "randomness",
    }
}
