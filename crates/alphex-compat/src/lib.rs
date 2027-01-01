//! Host-testable application compatibility planner for Alphex OS.
//!
//! Scope (Milestone T8): this crate performs binary format/architecture
//! detection and policy-based runtime planning **only**. It never executes,
//! loads, or launches foreign binaries. Every non-native runtime is denied by
//! default until a host [`CompatPolicy`] explicitly allows it, and even
//! explicitly allowed plans state that execution is not implemented here.
//!
//! All parsers treat input as untrusted bytes: every read is bounds-checked,
//! and truncated or malformed input yields `Unknown`/denial instead of a panic.
//!
//! Known detection limitations (documented heuristics):
//! - ELF32 binaries (EI_CLASS == 1) are reported as [`BinaryFormat::Unknown`];
//!   only ELF64 is modeled by this milestone.
//! - PE requires a DOS header of at least `0x40` bytes, an in-bounds `e_lfanew`
//!   offset, and a matching `PE\0\0` signature at that offset. Malformed or
//!   out-of-bounds offsets are rejected as `Unknown`.
//! - Mach-O detection is magic-only (thin 32/64-bit and universal/fat, both
//!   byte orders). `0xCAFEBABE` is also the Java class-file magic; this
//!   heuristic intentionally prioritizes Mach-O fat binaries and does not
//!   parse Java class files.
//! - APK detection is a heuristic: a ZIP local-file header (`PK\x03\x04`)
//!   followed by the literal entry name `AndroidManifest.xml` somewhere in the
//!   input. No ZIP structures are parsed, and non-APK ZIP archives return
//!   [`BinaryFormat::Unknown`].
//! - Architecture detection covers ELF64 `e_machine` and PE COFF `Machine`.
//!   Mach-O and APK inputs report [`NativeArch::Unknown`].

use std::fmt;

pub mod linux_loader;

const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELF64_HEADER_LEN: usize = 64;
const ELF_DATA_OFFSET: usize = 5;
const ELFDATA2LSB: u8 = 1;
const ELF_MACHINE_OFFSET: usize = 18;
const ELF_MACHINE_X86_64: u16 = 0x003E;
const ELF_MACHINE_AARCH64: u16 = 0x00B7;

const DOS_HEADER_MIN: usize = 0x40;
const PE_OFFSET_FIELD: usize = 0x3C;
const PE_SIGNATURE: [u8; 4] = *b"PE\0\0";
const PE_COFF_HEADER_LEN: usize = 4 + 20;
const PE_COFF_MACHINE_OFFSET: usize = 4;
const PE_MACHINE_X86_64: u16 = 0x8664;
const PE_MACHINE_AARCH64: u16 = 0xAA64;

const MACHO_MAGIC_64: u32 = 0xFEED_FACF;
const MACHO_MAGIC_32: u32 = 0xFEED_FACE;
const MACHO_MAGIC_FAT: u32 = 0xCAFE_BABE;
const MACHO_MAGIC_FAT_64: u32 = 0xCAFE_BABF;

const ZIP_LOCAL_HEADER_MAGIC: [u8; 4] = *b"PK\x03\x04";
const APK_MANIFEST_NAME: &[u8] = b"AndroidManifest.xml";

/// Recognized executable or package formats.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BinaryFormat {
    /// 64-bit ELF image (`\x7FELF` with `EI_CLASS == 2`).
    Elf64,
    /// Portable Executable (`MZ` DOS header pointing at a `PE\0\0` signature).
    Pe,
    /// Mach-O thin or universal/fat binary (magic-only detection).
    MachO,
    /// Android package heuristic (ZIP local header plus manifest entry name).
    Apk,
    /// Unrecognized, unsupported (for example ELF32), or malformed input.
    Unknown,
}

impl BinaryFormat {
    /// Stable machine-readable label used in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Elf64 => "elf64",
            Self::Pe => "pe",
            Self::MachO => "mach-o",
            Self::Apk => "apk",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for BinaryFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Native CPU architecture detected from an executable header.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum NativeArch {
    /// x86-64 (ELF `e_machine` 0x3E, PE COFF machine 0x8664).
    X86_64,
    /// AArch64 (ELF `e_machine` 0xB7, PE COFF machine 0xAA64).
    Aarch64,
    /// Not detected, unsupported, or not parsed for this format.
    Unknown,
}

impl NativeArch {
    /// Stable machine-readable label used in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for NativeArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Runtime required to host an application binary.
///
/// Only [`RuntimeRequirement::Native`] is enabled by default. The remaining
/// variants are planned compatibility targets; none are executed by this crate.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum RuntimeRequirement {
    /// Native execution on a matching host architecture.
    Native,
    /// Linux ABI compatibility path (for example an ELF64 for a foreign arch).
    LinuxAbi,
    /// Wine compatibility layer for PE binaries.
    Wine,
    /// Waydroid runtime for Android APK packages.
    Waydroid,
    /// macOS compatibility research track for Mach-O binaries.
    MacOsResearch,
}

impl RuntimeRequirement {
    /// Stable machine-readable label used in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::LinuxAbi => "linux-abi",
            Self::Wine => "wine",
            Self::Waydroid => "waydroid",
            Self::MacOsResearch => "macos-research",
        }
    }
}

impl fmt::Display for RuntimeRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Host policy controlling which runtime requirements may be planned.
///
/// The default policy allows only [`RuntimeRequirement::Native`]; all
/// compatibility layers must be enabled explicitly with the builder methods.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct CompatPolicy {
    /// Allow native execution planning when format, machine, and host match.
    pub allow_native: bool,
    /// Allow the Linux ABI compatibility path for non-native ELF64 binaries.
    pub allow_linux_abi: bool,
    /// Allow planning for the Wine runtime (PE binaries).
    pub allow_wine: bool,
    /// Allow planning for the Waydroid runtime (APK packages).
    pub allow_waydroid: bool,
    /// Allow planning for the research-only macOS compatibility track (Mach-O).
    pub allow_macos_research: bool,
}

impl Default for CompatPolicy {
    fn default() -> Self {
        Self {
            allow_native: true,
            allow_linux_abi: false,
            allow_wine: false,
            allow_waydroid: false,
            allow_macos_research: false,
        }
    }
}

impl CompatPolicy {
    /// Return whether the given runtime is enabled by this policy.
    pub const fn allows(&self, runtime: RuntimeRequirement) -> bool {
        match runtime {
            RuntimeRequirement::Native => self.allow_native,
            RuntimeRequirement::LinuxAbi => self.allow_linux_abi,
            RuntimeRequirement::Wine => self.allow_wine,
            RuntimeRequirement::Waydroid => self.allow_waydroid,
            RuntimeRequirement::MacOsResearch => self.allow_macos_research,
        }
    }

    /// Builder setter for [`RuntimeRequirement::Native`].
    pub fn with_native(mut self, allowed: bool) -> Self {
        self.allow_native = allowed;
        self
    }

    /// Builder setter for [`RuntimeRequirement::LinuxAbi`].
    pub fn with_linux_abi(mut self, allowed: bool) -> Self {
        self.allow_linux_abi = allowed;
        self
    }

    /// Builder setter for [`RuntimeRequirement::Wine`].
    pub fn with_wine(mut self, allowed: bool) -> Self {
        self.allow_wine = allowed;
        self
    }

    /// Builder setter for [`RuntimeRequirement::Waydroid`].
    pub fn with_waydroid(mut self, allowed: bool) -> Self {
        self.allow_waydroid = allowed;
        self
    }

    /// Builder setter for [`RuntimeRequirement::MacOsResearch`].
    pub fn with_macos_research(mut self, allowed: bool) -> Self {
        self.allow_macos_research = allowed;
        self
    }
}

/// Result of planning how a binary would be hosted.
///
/// `allowed` is a policy decision only; it is not evidence that execution is
/// implemented or that the binary will run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatPlan {
    /// Detected binary format.
    pub format: BinaryFormat,
    /// Detected architecture (or [`NativeArch::Unknown`]).
    pub arch: NativeArch,
    /// Runtime required to host the binary.
    pub runtime: RuntimeRequirement,
    /// Whether the supplied policy permits this plan.
    pub allowed: bool,
    /// Human-readable diagnostics explaining the decision.
    pub reasons: Vec<String>,
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn is_elf64(bytes: &[u8]) -> bool {
    bytes.len() >= 5
        && bytes.starts_with(&ELF_MAGIC)
        && bytes.get(4).copied() == Some(ELFCLASS64)
}

/// Return the bounded, validated file offset of the PE COFF header.
fn pe_coff_offset(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < DOS_HEADER_MIN || !bytes.starts_with(b"MZ") {
        return None;
    }
    let lfanew = usize::try_from(read_u32_le(bytes, PE_OFFSET_FIELD)?).ok()?;
    let signature_end = lfanew.checked_add(PE_SIGNATURE.len())?;
    if signature_end > bytes.len() {
        return None;
    }
    if bytes.get(lfanew..signature_end)? != &PE_SIGNATURE[..] {
        return None;
    }
    Some(lfanew)
}

fn is_macho_magic(value: u32) -> bool {
    matches!(
        value,
        MACHO_MAGIC_64 | MACHO_MAGIC_32 | MACHO_MAGIC_FAT | MACHO_MAGIC_FAT_64
    )
}

fn is_macho(bytes: &[u8]) -> bool {
    let Some(head) = bytes.get(0..4) else {
        return false;
    };
    let magic = [head[0], head[1], head[2], head[3]];
    is_macho_magic(u32::from_be_bytes(magic)) || is_macho_magic(u32::from_le_bytes(magic))
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn is_apk(bytes: &[u8]) -> bool {
    bytes.starts_with(&ZIP_LOCAL_HEADER_MAGIC) && contains_bytes(bytes, APK_MANIFEST_NAME)
}

/// Detect the binary format from magic bytes and bounded header checks.
///
/// Never panics on empty, truncated, or malformed input; unrecognized input
/// yields [`BinaryFormat::Unknown`].
pub fn detect_format(bytes: &[u8]) -> BinaryFormat {
    if is_elf64(bytes) {
        BinaryFormat::Elf64
    } else if pe_coff_offset(bytes).is_some() {
        BinaryFormat::Pe
    } else if is_macho(bytes) {
        BinaryFormat::MachO
    } else if is_apk(bytes) {
        BinaryFormat::Apk
    } else {
        BinaryFormat::Unknown
    }
}

fn elf_machine(bytes: &[u8]) -> Option<u16> {
    if !is_elf64(bytes)
        || bytes.len() < ELF64_HEADER_LEN
        || bytes.get(ELF_DATA_OFFSET).copied() != Some(ELFDATA2LSB)
    {
        return None;
    }
    read_u16_le(bytes, ELF_MACHINE_OFFSET)
}

fn pe_machine(bytes: &[u8], coff_offset: usize) -> Option<u16> {
    let machine_offset = coff_offset.checked_add(PE_COFF_MACHINE_OFFSET)?;
    read_u16_le(bytes, machine_offset)
}

/// Detect the native architecture from ELF64 `e_machine` or PE COFF `Machine`.
///
/// Mach-O and APK inputs yield [`NativeArch::Unknown`] because their
/// architecture headers are not parsed in this milestone. Truncated or
/// malformed headers also yield [`NativeArch::Unknown`].
pub fn detect_arch(bytes: &[u8]) -> NativeArch {
    if is_elf64(bytes) {
        return match elf_machine(bytes) {
            Some(ELF_MACHINE_X86_64) => NativeArch::X86_64,
            Some(ELF_MACHINE_AARCH64) => NativeArch::Aarch64,
            _ => NativeArch::Unknown,
        };
    }
    if let Some(coff_offset) = pe_coff_offset(bytes) {
        let Some(coff_end) = coff_offset.checked_add(PE_COFF_HEADER_LEN) else {
            return NativeArch::Unknown;
        };
        if coff_end > bytes.len() {
            return NativeArch::Unknown;
        }
        return match pe_machine(bytes, coff_offset) {
            Some(PE_MACHINE_X86_64) => NativeArch::X86_64,
            Some(PE_MACHINE_AARCH64) => NativeArch::Aarch64,
            _ => NativeArch::Unknown,
        };
    }
    NativeArch::Unknown
}

/// Build a compatibility plan for `bytes` against `host_arch` and `policy`.
///
/// This is detection and policy evaluation only; it does not execute anything.
/// Non-native runtimes are denied unless explicitly enabled in `policy`, and
/// malformed/unknown input is always denied. For [`BinaryFormat::Unknown`]
/// input, `runtime` is set to [`RuntimeRequirement::Native`] as a placeholder
/// and `allowed` is `false`.
pub fn plan(bytes: &[u8], host_arch: NativeArch, policy: &CompatPolicy) -> CompatPlan {
    let format = detect_format(bytes);
    let arch = detect_arch(bytes);
    let mut reasons: Vec<String> = Vec::new();

    let (runtime, allowed) = match format {
        BinaryFormat::Elf64 => {
            if host_arch != NativeArch::Unknown && arch == host_arch {
                if policy.allow_native {
                    reasons.push(format!(
                        "native ELF64 {} binary matches {} host; allowed by policy (planning only, execution not implemented here)",
                        arch, host_arch
                    ));
                    (RuntimeRequirement::Native, true)
                } else {
                    reasons.push("native runtime is denied by host policy".to_string());
                    (RuntimeRequirement::Native, false)
                }
            } else {
                let runtime = RuntimeRequirement::LinuxAbi;
                if host_arch == NativeArch::Unknown {
                    reasons.push(
                        "host architecture is unknown; Linux ABI compatibility cannot be planned"
                            .to_string(),
                    );
                    (runtime, false)
                } else if arch == NativeArch::Unknown {
                    reasons.push(
                        "ELF64 e_machine is unknown or truncated; Linux ABI compatibility cannot be planned"
                            .to_string(),
                    );
                    (runtime, false)
                } else if policy.allow_linux_abi {
                    reasons.push(format!(
                        "Linux ABI compatibility runtime explicitly allowed by policy for ELF64 {} on {} host (planning only, execution not implemented here)",
                        arch, host_arch
                    ));
                    (runtime, true)
                } else {
                    reasons.push(format!(
                        "Linux ABI compatibility runtime for ELF64 {} on {} host is not implemented in this milestone and is denied by policy",
                        arch, host_arch
                    ));
                    (runtime, false)
                }
            }
        }
        BinaryFormat::Pe => {
            let runtime = RuntimeRequirement::Wine;
            let allowed = if !policy.allow_wine {
                reasons.push(
                    "Wine runtime for PE binaries is not implemented in this milestone and is denied by policy"
                        .to_string(),
                );
                false
            } else if arch == NativeArch::Unknown {
                reasons.push("PE COFF machine is unknown or truncated; Wine plan refused".to_string());
                false
            } else if host_arch == NativeArch::Unknown || arch != host_arch {
                reasons.push(format!(
                    "PE architecture {} does not match {} host; Wine plan refused",
                    arch, host_arch
                ));
                false
            } else {
                reasons.push(format!(
                    "Wine runtime explicitly allowed by policy for PE {} binary (planning only, execution not implemented here)",
                    arch
                ));
                true
            };
            (runtime, allowed)
        }
        BinaryFormat::Apk => {
            let runtime = RuntimeRequirement::Waydroid;
            let allowed = if policy.allow_waydroid {
                reasons.push(
                    "Waydroid runtime explicitly allowed by policy for APK input (architecture is not analyzed; execution not implemented here)"
                        .to_string(),
                );
                true
            } else {
                reasons.push(
                    "Waydroid runtime for APK packages is not implemented in this milestone and is denied by policy"
                        .to_string(),
                );
                false
            };
            (runtime, allowed)
        }
        BinaryFormat::MachO => {
            let runtime = RuntimeRequirement::MacOsResearch;
            let allowed = if policy.allow_macos_research {
                reasons.push(
                    "macOS compatibility is research-only and explicitly allowed by policy for Mach-O input (execution not implemented here)"
                        .to_string(),
                );
                true
            } else {
                reasons.push(
                    "macOS compatibility for Mach-O is research-only, is not implemented in this milestone, and is denied by policy"
                        .to_string(),
                );
                false
            };
            (runtime, allowed)
        }
        BinaryFormat::Unknown => {
            reasons.push(
                "binary format is unknown, unsupported, or malformed; no compatibility runtime is implemented for it"
                    .to_string(),
            );
            (RuntimeRequirement::Native, false)
        }
    };

    CompatPlan {
        format,
        arch,
        runtime,
        allowed,
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elf64(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 64];
        bytes[0..4].copy_from_slice(&ELF_MAGIC);
        bytes[4] = ELFCLASS64;
        bytes[5] = 1; // little-endian
        bytes[6] = 1; // ELF version
        bytes[18..20].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    fn pe(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x100];
        bytes[0..2].copy_from_slice(b"MZ");
        let lfanew = 0x80u32;
        bytes[0x3C..0x40].copy_from_slice(&lfanew.to_le_bytes());
        bytes[0x80..0x84].copy_from_slice(&PE_SIGNATURE);
        bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    fn mz_with_lfanew(lfanew: u32, len: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; len.max(DOS_HEADER_MIN)];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&lfanew.to_le_bytes());
        bytes
    }

    fn macho(magic: [u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0u8; 32];
        bytes[0..4].copy_from_slice(&magic);
        bytes
    }

    fn apk() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"PK\x03\x04");
        bytes.extend_from_slice(&[0u8; 16]);
        bytes.extend_from_slice(b"AndroidManifest.xml");
        bytes.extend_from_slice(&[0u8; 32]);
        bytes
    }

    #[test]
    fn detect_format_elf64() {
        assert_eq!(detect_format(&elf64(ELF_MACHINE_X86_64)), BinaryFormat::Elf64);
        assert_eq!(detect_format(&elf64(ELF_MACHINE_AARCH64)), BinaryFormat::Elf64);
    }

    #[test]
    fn detect_format_elf32_is_unknown() {
        let mut bytes = elf64(ELF_MACHINE_X86_64);
        bytes[4] = 1; // ELFCLASS32 is not modeled
        assert_eq!(detect_format(&bytes), BinaryFormat::Unknown);
        assert_eq!(detect_arch(&bytes), NativeArch::Unknown);
    }

    #[test]
    fn detect_format_pe() {
        assert_eq!(detect_format(&pe(PE_MACHINE_X86_64)), BinaryFormat::Pe);
        assert_eq!(detect_format(&pe(PE_MACHINE_AARCH64)), BinaryFormat::Pe);
    }

    #[test]
    fn detect_format_macho_magics() {
        for magic in [
            [0xCF, 0xFA, 0xED, 0xFE], // 0xFEEDFACF, little-endian on disk
            [0xCE, 0xFA, 0xED, 0xFE], // 0xFEEDFACE, little-endian on disk
            [0xFE, 0xED, 0xFA, 0xCF], // 0xFEEDFACF, big-endian on disk
            [0xFE, 0xED, 0xFA, 0xCE], // 0xFEEDFACE, big-endian on disk
            [0xCA, 0xFE, 0xBA, 0xBE], // 0xCAFEBABE, universal/fat
            [0xCA, 0xFE, 0xBA, 0xBF], // 0xCAFEBABF, universal/fat 64
        ] {
            assert_eq!(detect_format(&macho(magic)), BinaryFormat::MachO);
        }
        assert_eq!(detect_format(&[0xCF, 0xFA, 0xED]), BinaryFormat::Unknown);
    }

    #[test]
    fn detect_format_apk_heuristic() {
        assert_eq!(detect_format(&apk()), BinaryFormat::Apk);
    }

    #[test]
    fn detect_format_zip_without_manifest_is_unknown() {
        let zip = b"PK\x03\x04some-other-entry.txt\x00\x00";
        assert_eq!(detect_format(zip), BinaryFormat::Unknown);
    }

    #[test]
    fn detect_format_unknown_inputs() {
        assert_eq!(detect_format(b""), BinaryFormat::Unknown);
        assert_eq!(detect_format(b"hello world"), BinaryFormat::Unknown);
        assert_eq!(detect_format(b"MZ"), BinaryFormat::Unknown);
        assert_eq!(detect_format(b"\x7FEL"), BinaryFormat::Unknown);
        assert_eq!(detect_format(b"\x7FELF"), BinaryFormat::Unknown);
        assert_eq!(detect_format(b"\x7FELF\x02"), BinaryFormat::Elf64);
    }

    #[test]
    fn detect_arch_elf_machines() {
        assert_eq!(detect_arch(&elf64(ELF_MACHINE_X86_64)), NativeArch::X86_64);
        assert_eq!(detect_arch(&elf64(ELF_MACHINE_AARCH64)), NativeArch::Aarch64);
        assert_eq!(detect_arch(&elf64(0x1234)), NativeArch::Unknown);
        assert_eq!(detect_arch(&elf64(0)), NativeArch::Unknown);
    }

    #[test]
    fn detect_arch_pe_machines() {
        assert_eq!(detect_arch(&pe(PE_MACHINE_X86_64)), NativeArch::X86_64);
        assert_eq!(detect_arch(&pe(PE_MACHINE_AARCH64)), NativeArch::Aarch64);
        assert_eq!(detect_arch(&pe(0x014C)), NativeArch::Unknown); // i386
        assert_eq!(detect_arch(&pe(0)), NativeArch::Unknown);
    }

    #[test]
    fn detect_arch_truncated_headers() {
        let mut elf = elf64(ELF_MACHINE_X86_64);
        elf.truncate(19); // one byte short of the machine field
        assert_eq!(detect_format(&elf), BinaryFormat::Elf64);
        assert_eq!(detect_arch(&elf), NativeArch::Unknown);

        let mut pe_bytes = pe(PE_MACHINE_X86_64);
        pe_bytes.truncate(0x85); // PE signature intact, machine field truncated
        assert_eq!(detect_format(&pe_bytes), BinaryFormat::Pe);
        assert_eq!(detect_arch(&pe_bytes), NativeArch::Unknown);

        assert_eq!(detect_arch(&macho([0xCF, 0xFA, 0xED, 0xFE])), NativeArch::Unknown);
        assert_eq!(detect_arch(&apk()), NativeArch::Unknown);
    }

    #[test]
    fn malformed_pe_offsets_are_rejected_safely() {
        let cases = [
            mz_with_lfanew(0xFFFF_FFFF, 0x80),
            mz_with_lfanew(0x100, 0x80),
            mz_with_lfanew(0x40, 0x80), // in bounds but no PE\0\0 signature
            mz_with_lfanew(0x7E, 0x80), // signature would cross the end of input
            mz_with_lfanew(0x7C, 0x80), // signature lies in zeroed space
        ];
        for bytes in cases {
            assert_eq!(detect_format(&bytes), BinaryFormat::Unknown);
            assert_eq!(detect_arch(&bytes), NativeArch::Unknown);
            let result = plan(&bytes, NativeArch::X86_64, &CompatPolicy::default());
            assert_eq!(result.format, BinaryFormat::Unknown);
            assert_eq!(result.arch, NativeArch::Unknown);
            assert!(!result.allowed);
            assert!(!result.reasons.is_empty());
        }
        // DOS header too short to contain e_lfanew.
        assert_eq!(detect_format(&vec![b'M', b'Z', 0, 0]), BinaryFormat::Unknown);
    }

    #[test]
    fn truncated_inputs_never_panic() {
        let samples = [
            elf64(ELF_MACHINE_X86_64),
            pe(PE_MACHINE_X86_64),
            macho([0xCF, 0xFA, 0xED, 0xFE]),
            apk(),
        ];
        let policy = CompatPolicy::default();
        for sample in &samples {
            for len in 0..=sample.len() {
                let slice = &sample[..len];
                let format = detect_format(slice);
                let arch = detect_arch(slice);
                let result = plan(slice, NativeArch::X86_64, &policy);
                assert_eq!(result.format, format);
                assert_eq!(result.arch, arch);
                assert!(!result.reasons.is_empty());
            }
        }
        for len in 0..=8u32 {
            let mut sparse = vec![0u8; len as usize];
            if len > 0 {
                sparse[0] = 0x7F;
            }
            let _ = detect_format(&sparse);
            let _ = detect_arch(&sparse);
            let result = plan(&sparse, NativeArch::Aarch64, &policy);
            assert!(!result.reasons.is_empty());
        }
    }

    #[test]
    fn default_policy_allows_only_native() {
        let policy = CompatPolicy::default();
        assert!(policy.allows(RuntimeRequirement::Native));
        assert!(!policy.allows(RuntimeRequirement::LinuxAbi));
        assert!(!policy.allows(RuntimeRequirement::Wine));
        assert!(!policy.allows(RuntimeRequirement::Waydroid));
        assert!(!policy.allows(RuntimeRequirement::MacOsResearch));
        assert!(policy.allow_native);
        assert!(!policy.allow_linux_abi);
        assert!(!policy.allow_wine);
        assert!(!policy.allow_waydroid);
        assert!(!policy.allow_macos_research);
    }

    #[test]
    fn policy_builders_enable_requested_runtimes_only() {
        let policy = CompatPolicy::default()
            .with_wine(true)
            .with_macos_research(true);
        assert!(policy.allows(RuntimeRequirement::Native));
        assert!(!policy.allows(RuntimeRequirement::LinuxAbi));
        assert!(policy.allows(RuntimeRequirement::Wine));
        assert!(!policy.allows(RuntimeRequirement::Waydroid));
        assert!(policy.allows(RuntimeRequirement::MacOsResearch));

        let disabled = CompatPolicy::default().with_native(false);
        assert!(!disabled.allows(RuntimeRequirement::Native));
    }

    #[test]
    fn plan_allows_native_elf_on_matching_host() {
        let bytes = elf64(ELF_MACHINE_X86_64);
        let result = plan(&bytes, NativeArch::X86_64, &CompatPolicy::default());
        assert_eq!(result.format, BinaryFormat::Elf64);
        assert_eq!(result.arch, NativeArch::X86_64);
        assert_eq!(result.runtime, RuntimeRequirement::Native);
        assert!(result.allowed);
        assert!(!result.reasons.is_empty());

        let arm = elf64(ELF_MACHINE_AARCH64);
        let arm_result = plan(&arm, NativeArch::Aarch64, &CompatPolicy::default());
        assert!(arm_result.allowed);
        assert_eq!(arm_result.runtime, RuntimeRequirement::Native);
    }

    #[test]
    fn plan_denies_native_when_policy_disables_it() {
        let bytes = elf64(ELF_MACHINE_X86_64);
        let policy = CompatPolicy::default().with_native(false);
        let result = plan(&bytes, NativeArch::X86_64, &policy);
        assert_eq!(result.runtime, RuntimeRequirement::Native);
        assert!(!result.allowed);
        assert!(!result.reasons.is_empty());
    }

    #[test]
    fn plan_elf_foreign_arch_needs_explicit_linux_abi() {
        let bytes = elf64(ELF_MACHINE_AARCH64);
        let denied = plan(&bytes, NativeArch::X86_64, &CompatPolicy::default());
        assert_eq!(denied.format, BinaryFormat::Elf64);
        assert_eq!(denied.arch, NativeArch::Aarch64);
        assert_eq!(denied.runtime, RuntimeRequirement::LinuxAbi);
        assert!(!denied.allowed);
        assert!(denied.reasons.iter().any(|r| r.contains("not implemented")));

        let policy = CompatPolicy::default().with_linux_abi(true);
        let allowed = plan(&bytes, NativeArch::X86_64, &policy);
        assert_eq!(allowed.runtime, RuntimeRequirement::LinuxAbi);
        assert!(allowed.allowed);
    }

    #[test]
    fn plan_unknown_host_or_machine_denies_elf() {
        let bytes = elf64(ELF_MACHINE_X86_64);
        let policy = CompatPolicy::default().with_linux_abi(true);
        let unknown_host = plan(&bytes, NativeArch::Unknown, &policy);
        assert!(!unknown_host.allowed);
        assert!(!unknown_host.reasons.is_empty());

        let mut broken = elf64(ELF_MACHINE_X86_64);
        broken.truncate(19);
        let unknown_machine = plan(&broken, NativeArch::X86_64, &policy);
        assert_eq!(unknown_machine.format, BinaryFormat::Elf64);
        assert_eq!(unknown_machine.arch, NativeArch::Unknown);
        assert_eq!(unknown_machine.runtime, RuntimeRequirement::LinuxAbi);
        assert!(!unknown_machine.allowed);
    }

    #[test]
    fn plan_denies_wine_by_default_and_allows_only_when_explicit() {
        let bytes = pe(PE_MACHINE_X86_64);
        let denied = plan(&bytes, NativeArch::X86_64, &CompatPolicy::default());
        assert_eq!(denied.format, BinaryFormat::Pe);
        assert_eq!(denied.arch, NativeArch::X86_64);
        assert_eq!(denied.runtime, RuntimeRequirement::Wine);
        assert!(!denied.allowed);
        assert!(denied.reasons.iter().any(|r| r.contains("not implemented")));

        let policy = CompatPolicy::default().with_wine(true);
        let allowed = plan(&bytes, NativeArch::X86_64, &policy);
        assert_eq!(allowed.runtime, RuntimeRequirement::Wine);
        assert!(allowed.allowed);

        let mismatched = plan(&bytes, NativeArch::Aarch64, &policy);
        assert_eq!(mismatched.runtime, RuntimeRequirement::Wine);
        assert!(!mismatched.allowed);
    }

    #[test]
    fn plan_denies_waydroid_by_default_and_allows_only_when_explicit() {
        let bytes = apk();
        let denied = plan(&bytes, NativeArch::X86_64, &CompatPolicy::default());
        assert_eq!(denied.format, BinaryFormat::Apk);
        assert_eq!(denied.arch, NativeArch::Unknown);
        assert_eq!(denied.runtime, RuntimeRequirement::Waydroid);
        assert!(!denied.allowed);
        assert!(denied.reasons.iter().any(|r| r.contains("not implemented")));

        let policy = CompatPolicy::default().with_waydroid(true);
        let allowed = plan(&bytes, NativeArch::X86_64, &policy);
        assert_eq!(allowed.runtime, RuntimeRequirement::Waydroid);
        assert!(allowed.allowed);
    }

    #[test]
    fn plan_denies_macos_by_default_and_allows_only_when_explicit() {
        let bytes = macho([0xCF, 0xFA, 0xED, 0xFE]);
        let denied = plan(&bytes, NativeArch::X86_64, &CompatPolicy::default());
        assert_eq!(denied.format, BinaryFormat::MachO);
        assert_eq!(denied.arch, NativeArch::Unknown);
        assert_eq!(denied.runtime, RuntimeRequirement::MacOsResearch);
        assert!(!denied.allowed);
        assert!(denied.reasons.iter().any(|r| r.contains("not implemented")));
        assert!(denied.reasons.iter().any(|r| r.contains("research")));

        let policy = CompatPolicy::default().with_macos_research(true);
        let allowed = plan(&bytes, NativeArch::X86_64, &policy);
        assert_eq!(allowed.runtime, RuntimeRequirement::MacOsResearch);
        assert!(allowed.allowed);
        assert!(allowed.reasons.iter().any(|r| r.contains("research")));
    }

    #[test]
    fn plan_denies_unknown_and_truncated_inputs() {
        let policy = CompatPolicy::default()
            .with_linux_abi(true)
            .with_wine(true)
            .with_waydroid(true)
            .with_macos_research(true);
        for bytes in [
            &b""[..],
            &b"not a binary"[..],
            &b"PK\x03\x04plain-zip"[..],
            &[0xCF, 0xFA, 0xED][..],
        ] {
            let result = plan(bytes, NativeArch::X86_64, &policy);
            assert_eq!(result.format, BinaryFormat::Unknown);
            assert_eq!(result.arch, NativeArch::Unknown);
            assert!(!result.allowed);
            assert!(!result.reasons.is_empty());
        }
    }

    #[test]
    fn truncated_elf_and_pe_headers_are_not_classified_or_allowed() {
        let elf = elf64(ELF_MACHINE_X86_64);
        for len in [5usize, 19, 20, 63] {
            assert_eq!(
                detect_arch(&elf[..len]),
                NativeArch::Unknown,
                "truncated ELF64 header of {len} bytes must not yield an architecture"
            );
            let native = plan(&elf[..len], NativeArch::X86_64, &CompatPolicy::default());
            assert!(!native.allowed, "truncated ELF64 of {len} bytes must be denied");
            let abi_policy = CompatPolicy::default().with_linux_abi(true);
            assert!(!plan(&elf[..len], NativeArch::X86_64, &abi_policy).allowed);
        }
        assert_eq!(detect_arch(&elf), NativeArch::X86_64);

        let pe = pe(PE_MACHINE_X86_64);
        for len in [0x85usize, 0x86, 0x90, 0x97] {
            assert_eq!(
                detect_arch(&pe[..len]),
                NativeArch::Unknown,
                "truncated PE COFF header of {len} bytes must not yield an architecture"
            );
            let wine_policy = CompatPolicy::default().with_wine(true);
            assert!(!plan(&pe[..len], NativeArch::X86_64, &wine_policy).allowed);
        }
        assert_eq!(detect_arch(&pe), NativeArch::X86_64);
    }

    #[test]
    fn non_little_endian_elf_machine_field_cannot_spoof_architecture() {
        let mut big_endian = elf64(ELF_MACHINE_X86_64);
        big_endian[5] = 2; // EI_DATA = ELFDATA2MSB
        assert_eq!(detect_arch(&big_endian), NativeArch::Unknown);
        let plan = plan(
            &big_endian,
            NativeArch::X86_64,
            &CompatPolicy::default(),
        );
        assert!(!plan.allowed);
        assert_eq!(plan.arch, NativeArch::Unknown);
    }

    #[test]
    fn labels_are_stable() {
        assert_eq!(BinaryFormat::Elf64.to_string(), "elf64");
        assert_eq!(BinaryFormat::Pe.to_string(), "pe");
        assert_eq!(BinaryFormat::MachO.to_string(), "mach-o");
        assert_eq!(BinaryFormat::Apk.to_string(), "apk");
        assert_eq!(BinaryFormat::Unknown.to_string(), "unknown");
        assert_eq!(NativeArch::X86_64.to_string(), "x86_64");
        assert_eq!(NativeArch::Aarch64.to_string(), "aarch64");
        assert_eq!(NativeArch::Unknown.to_string(), "unknown");
        assert_eq!(RuntimeRequirement::Native.to_string(), "native");
        assert_eq!(RuntimeRequirement::LinuxAbi.to_string(), "linux-abi");
        assert_eq!(RuntimeRequirement::Wine.to_string(), "wine");
        assert_eq!(RuntimeRequirement::Waydroid.to_string(), "waydroid");
        assert_eq!(
            RuntimeRequirement::MacOsResearch.to_string(),
            "macos-research"
        );
    }
}
