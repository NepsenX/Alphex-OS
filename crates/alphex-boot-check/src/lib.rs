//! # alphex-boot-check
//!
//! Static verification of the Alphex OS Multiboot1 kernel image and of serial
//! boot logs captured from an emulator or real machine.
//!
//! The checker parses the ELF64 image directly (no external tools) and
//! verifies the properties the boot contract depends on:
//!
//! - ELF64, little-endian, x86-64 executable;
//! - a valid Multiboot1 header (`0x1BADB002`) within the first 8 KiB of the
//!   file, covered by a loadable segment, with a valid checksum and the
//!   page-align + memory-info flags;
//! - a loadable layout at or above 1 MiB, with no segment both writable and
//!   executable;
//! - the entry point inside an executable segment and equal to the 32-bit
//!   bring-up stub (`alphex_boot32_start`);
//! - a zero-initialized `.bss` containing 4 KiB-aligned page tables
//!   (`alphex_pml4`, `alphex_pdpt`, `alphex_pd`, 12 KiB total), a 16 KiB
//!   bootstrap stack (`kstack`..`kstack_top`), and a 4 KiB-aligned 256 KiB
//!   kernel heap (`alphex_heap`);
//! - the hand-written long-mode transition instruction encodings between the
//!   32-bit stub and `alphex_boot64_entry` (PAE, EFER.LME, CR0.PG, CR4 SSE
//!   enable, far return);
//! - the 49 boot log markers: the original 30 markers (including legacy
//!   `ALPHEX_ELF_PROCESS`), the M8 additions `ALPHEX_POLICY_OK`,
//!   `ALPHEX_POLICY_DENY`, `ALPHEX_RAMFS_OK`, `ALPHEX_KSTACK_LOAD`,
//!   `ALPHEX_PREEMPT`, `ALPHEX_FRAME_RECLAIM`, `ALPHEX_WAIT_OK`,
//!   `ALPHEX_P2_FS_OK`, `ALPHEX_P2_SPIN`, `ALPHEX_P2_WAIT_OK`,
//!   `ALPHEX_P3_FS_OK`, `ALPHEX_P3_SPIN`, and the M9 additions
//!   `ALPHEX_SYSCALL_MSR_OK`, `ALPHEX_ACPI_OK`, `ALPHEX_ACPI_FAIL`,
//!   `ALPHEX_IPC_SEND`, `ALPHEX_IPC_RECV`, `ALPHEX_WAIT_TIMEOUT`, and
//!   `ALPHEX_P2_TIMEOUT_OK` embedded in the image.
//!
//! [`verify_serial_output`] validates a serial log produced by a boot (for
//! example QEMU `-serial file:...`), checking the handoff magic reported by
//! the kernel, `ALPHEX_BOOT_OK`, memory map, heap, policy, RAMFS, ACPI,
//! breakpoint recovery, and timer markers with their numeric fields, the
//! deterministic M9 ring-3 ABI self-test across 56 syscalls (including the
//! `syscall`/`sysret` MSR fast path, IPC and capability operations,
//! anonymous mmap/munmap, and wait timeout expiry), embedded ELF loads with
//! W^X paging and CR3 switches, two-process cooperative scheduling between
//! PID 2 and PID 3, kernel-stack loads, policy denials, preemption pairs,
//! frame reclaim, wait/timeout/exit records, and the absence of exception,
//! panic, bad-magic, denied-syscall, or ELF-load-failure lines.
//!
//! ## Honest scope
//!
//! These checks are static plus log-based. They do not replace executing the
//! image on real hardware or in an emulator; they make regressions in the
//! image structure and boot contract detectable without booting, and they
//! validate the captured log when a boot has been run.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(test)]
mod tests;

use std::fmt;

/// Multiboot1 header magic.
pub const MULTIBOOT_MAGIC: u32 = 0x1BAD_B002;
/// Multiboot1 magic passed by the loader in EAX at entry.
pub const MULTIBOOT_BOOT_MAGIC: u32 = 0x2BAD_B002;
/// Multiboot1 requires the header within the first 8192 bytes of the image.
pub const MULTIBOOT_HEADER_SCAN_LIMIT: usize = 8192;
/// Minimum physical load address for the kernel.
pub const KERNEL_MIN_LOAD_ADDRESS: u64 = 0x10_0000;
/// Required boot markers embedded in the kernel image.
pub const REQUIRED_MARKERS: &[&str] = &[
    "ALPHEX_BOOT magic=0x",
    "ALPHEX_BOOT_OK",
    "ALPHEX_BOOT_BAD_MAGIC",
    "ALPHEX_KERNEL_PANIC",
    "ALPHEX_EXCEPTION:",
    "ALPHEX_MEMORY_MAP",
    "ALPHEX_HEAP_OK",
    "ALPHEX_TIMER_OK",
    "ALPHEX_BREAKPOINT_RECOVERED",
    "ALPHEX_USER_ENTER",
    "ALPHEX_USER_SYSCALL seq=",
    "ALPHEX_SYSCALL_RETURN",
    "ALPHEX_USER_LOG",
    "ALPHEX_USER_MODE",
    "ALPHEX_USER_EXIT",
    "ALPHEX_PROCESS_EXIT",
    "ALPHEX_ELF_LOAD",
    "ALPHEX_ELF_ENTER",
    "ALPHEX_ELF_PROCESS",
    "ALPHEX_ELF_LOAD_FAIL",
    "ALPHEX_SCHED_SWITCH",
    "ALPHEX_CR3_SWITCH",
    "ALPHEX_SCHED_IDLE",
    "ALPHEX_WX_PAGING",
    "ALPHEX_P2_A",
    "ALPHEX_P2_B",
    "ALPHEX_P2_C",
    "ALPHEX_P3_A",
    "ALPHEX_P3_B",
    "ALPHEX_P3_C",
    "ALPHEX_POLICY_OK",
    "ALPHEX_POLICY_DENY",
    "ALPHEX_RAMFS_OK",
    "ALPHEX_KSTACK_LOAD",
    "ALPHEX_PREEMPT",
    "ALPHEX_FRAME_RECLAIM",
    "ALPHEX_WAIT_OK",
    "ALPHEX_P2_FS_OK",
    "ALPHEX_P2_SPIN",
    "ALPHEX_P2_TIMEOUT_OK",
    "ALPHEX_P2_WAIT_OK",
    "ALPHEX_P3_FS_OK",
    "ALPHEX_P3_SPIN",
    "ALPHEX_SYSCALL_MSR_OK",
    "ALPHEX_ACPI_OK",
    "ALPHEX_ACPI_FAIL",
    "ALPHEX_IPC_SEND",
    "ALPHEX_IPC_RECV",
    "ALPHEX_WAIT_TIMEOUT",
];

/// Ordered M9 ring-3 ABI v1 syscall trace: `(seq, nr, expected_return)`.
/// Sequence 1..=8 is the built-in PID 1 self-test; sequence 9..=56 is the
/// PID 2/PID 3 trace with IPC, capabilities, filesystem, policy denial,
/// preemption, anonymous mmap/munmap, wait timeout expiry, wait completion,
/// and exit coverage. Syscalls 8, 54, and 56 are exits and have no return
/// line; seq 52's return is emitted later inside the seq 54 exit block.
const EXPECTED_ABI_SYSCALLS: &[(u64, u64, Option<i64>)] = &[
    (1, 2, Some(17)),
    (2, 6, Some(1)),
    (3, 17, Some(0)),
    (4, 18, Some(0)),
    (5, 2, Some(-14)),
    (6, 2, Some(-22)),
    (7, 99, Some(-38)),
    (8, 7, None),
    (9, 10, Some(0)),
    (10, 14, Some(27)),
    (11, 12, Some(2)),
    (12, 13, Some(0)),
    (13, 12, Some(2)),
    (14, 2, Some(12)),
    (15, 8, Some(0)),
    (16, 2, Some(12)),
    (17, 8, Some(0)),
    (18, 2, Some(12)),
    (19, 8, Some(0)),
    (20, 2, Some(12)),
    (21, 8, Some(0)),
    (22, 2, Some(12)),
    (23, 6, Some(2)),
    (24, 3, Some(3)),
    (25, 2, Some(18)),
    (26, 3, Some(4)),
    (27, 5, Some(0)),
    (28, 1, Some(18)),
    (29, 4, Some(0)),
    (30, 4, Some(0)),
    (31, 2, Some(16)),
    (32, 16, Some(-1)),
    (33, 2, Some(12)),
    (34, 6, Some(3)),
    (35, 3, Some(3)),
    (36, 2, Some(13)),
    (37, 5, Some(0)),
    (38, 4, Some(0)),
    (39, 2, Some(16)),
    (40, 14, Some(1)),
    (41, 14, Some(1)),
    (42, 12, Some(-1)),
    (43, 11, Some(14)),
    (44, 11, Some(-11)),
    (45, 15, Some(3_145_728)),
    (46, 15, Some(-22)),
    (47, 16, Some(0)),
    (48, 2, Some(15)),
    (49, 8, Some(0)),
    (50, 9, Some(-110)),
    (51, 2, Some(21)),
    (52, 9, Some(0)),
    (53, 2, Some(15)),
    (54, 7, None),
    (55, 2, Some(18)),
    (56, 7, None),
];

/// Expected output payload emitted by a write syscall, keyed by sequence number.
fn expected_payload(seq: u64) -> Option<&'static str> {
    match seq {
        1 => Some("ALPHEX_USER_MODE"),
        4 => Some("ALPHEX_USER_LOG ALPHEX_USER_DEBUG"),
        14 => Some("ALPHEX_P2_A"),
        16 => Some("ALPHEX_P3_A"),
        18 => Some("ALPHEX_P2_B"),
        20 => Some("ALPHEX_P3_B"),
        22 => Some("ALPHEX_P2_C"),
        31 => Some("ALPHEX_P2_FS_OK"),
        33 => Some("ALPHEX_P3_C"),
        39 => Some("ALPHEX_P3_FS_OK"),
        48 => Some("ALPHEX_P2_SPIN"),
        51 => Some("ALPHEX_P2_TIMEOUT_OK"),
        53 => Some("ALPHEX_P3_SPIN"),
        55 => Some("ALPHEX_P2_WAIT_OK"),
        _ => None,
    }
}

/// Minimum timer ticks required in a successful boot log.
pub const MIN_TIMER_TICKS: u64 = 3;

const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const SHT_SYMTAB: u32 = 2;
const SHT_NOBITS: u32 = 8;

/// Error while parsing an ELF image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootCheckError {
    /// The file is too short to contain the ELF64 header.
    TooShort,
    /// The file does not start with the ELF magic number.
    BadMagic,
    /// The ELF file is not 64-bit little-endian.
    UnsupportedFormat,
    /// The ELF file is not an x86-64 executable.
    UnsupportedMachine,
    /// A header, segment, section, or symbol table extends past the file.
    Truncated(&'static str),
}

impl fmt::Display for BootCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BootCheckError::TooShort => write!(f, "file is too short to be an ELF64 image"),
            BootCheckError::BadMagic => write!(f, "file does not start with the ELF magic"),
            BootCheckError::UnsupportedFormat => {
                write!(f, "file is not a 64-bit little-endian ELF image")
            }
            BootCheckError::UnsupportedMachine => {
                write!(f, "file is not an x86-64 executable ELF")
            }
            BootCheckError::Truncated(what) => write!(f, "truncated ELF while reading {what}"),
        }
    }
}

impl std::error::Error for BootCheckError {}

/// Result of one verification rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Short rule identifier.
    pub name: &'static str,
    /// Whether the rule passed.
    pub passed: bool,
    /// Human-readable evidence for the rule result.
    pub detail: String,
}

/// A loadable ELF program segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// File offset of segment contents.
    pub file_offset: u64,
    /// Virtual address.
    pub virt_addr: u64,
    /// Physical load address.
    pub phys_addr: u64,
    /// Bytes present in the file.
    pub file_size: u64,
    /// Bytes occupied in memory (file size plus zero-filled tail).
    pub mem_size: u64,
    /// Segment flags (`PF_X = 1`, `PF_W = 2`, `PF_R = 4`).
    pub flags: u32,
}

/// A symbol from the ELF symbol table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// Symbol name.
    pub name: String,
    /// Symbol value (virtual address for defined symbols).
    pub value: u64,
    /// Size in bytes.
    pub size: u64,
}

/// Complete static inspection result.
#[derive(Debug, Clone)]
pub struct BootReport {
    /// ELF entry point virtual address.
    pub entry: u64,
    /// File offset of the Multiboot1 header, if found.
    pub multiboot_offset: Option<usize>,
    /// Multiboot1 header flags, if the header was found.
    pub multiboot_flags: Option<u32>,
    /// Loadable segments.
    pub segments: Vec<Segment>,
    /// Defined symbols from `.symtab`.
    pub symbols: Vec<Symbol>,
    /// Marker strings found in the image.
    pub markers_found: Vec<String>,
    /// Individual verification checks in execution order.
    pub checks: Vec<Check>,
}

impl BootReport {
    /// Returns whether every verification check passed.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }

    /// Returns the failed checks.
    #[must_use]
    pub fn failures(&self) -> Vec<&Check> {
        self.checks.iter().filter(|check| !check.passed).collect()
    }

    /// Looks up a symbol by exact name.
    #[must_use]
    pub fn symbol(&self, name: &str) -> Option<&Symbol> {
        self.symbols.iter().find(|symbol| symbol.name == name)
    }

    /// Renders a multi-line human-readable report.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("entry=0x{:x}\n", self.entry));
        if let Some(offset) = self.multiboot_offset {
            out.push_str(&format!("multiboot_header_offset={offset} (0x{offset:x})\n"));
        }
        if let Some(flags) = self.multiboot_flags {
            out.push_str(&format!("multiboot_flags=0x{flags:x}\n"));
        }
        for check in &self.checks {
            let status = if check.passed { "PASS" } else { "FAIL" };
            out.push_str(&format!("[{status}] {}: {}\n", check.name, check.detail));
        }
        let passed = self.checks.iter().filter(|check| check.passed).count();
        out.push_str(&format!(
            "summary: {}/{} checks passed\n",
            passed,
            self.checks.len()
        ));
        out
    }
}

/// Summary extracted from a serial boot log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialReport {
    /// Multiboot magic reported by the kernel's `ALPHEX_BOOT magic=0x...` line.
    pub reported_magic: u32,
    /// Multiboot info pointer reported by the kernel.
    pub reported_mbi: u64,
    /// Whether `ALPHEX_BOOT_OK` was observed.
    pub boot_ok: bool,
    /// Number of available (type 1) regions reported by `ALPHEX_MEMORY_MAP`.
    pub memory_regions: u64,
    /// Usable memory in KiB reported by `ALPHEX_MEMORY_MAP`.
    pub usable_kib: u64,
    /// Heap size in KiB reported by `ALPHEX_HEAP_OK`.
    pub heap_kib: u64,
    /// Reuse counter reported by `ALPHEX_HEAP_OK`.
    pub heap_reused: u64,
    /// Whether `ALPHEX_BREAKPOINT_RECOVERED` was observed.
    pub breakpoint_recovered: bool,
    /// Number of PIT ticks reported by `ALPHEX_TIMER_OK ticks=...`.
    pub timer_ticks: u64,
    /// Whether `ALPHEX_USER_ENTER` was observed (ring-3 transition).
    pub user_mode_entered: bool,
    /// Whether the ring-3 program printed `ALPHEX_USER_MODE` through the
    /// `int 0x80` write syscall path.
    pub user_mode_payload: bool,
    /// Exit code reported by `ALPHEX_USER_EXIT code=<n>`.
    pub user_exit_code: u64,
    /// Number of ring-3 ABI syscall entry lines validated (M9 expected 56).
    pub abi_syscalls: u64,
    /// Entry point reported by the PID 2 `ALPHEX_ELF_LOAD entry=0x...` line.
    pub elf_entry: u64,
    /// Segment count reported by the PID 2 `ALPHEX_ELF_LOAD segments=...` line.
    pub elf_segments: u64,
    /// File byte count reported by the PID 2 `ALPHEX_ELF_LOAD bytes=...` line.
    pub elf_file_bytes: u64,
    /// Whether the embedded ELF processes printed their cooperative payloads.
    pub elf_payload: bool,
    /// Number of `ALPHEX_PROCESS_EXIT` records validated (expected 3).
    pub process_exits: u64,
    /// Number of embedded ELF processes loaded (M9 expected 2).
    pub elf_processes: u64,
    /// Number of scheduler switches observed (M9 expected 9: five yields,
    /// two waits, one timeout, and one exit).
    pub sched_switches: u64,
    /// Number of CR3 switches accompanying scheduler switches (M9 expected 9;
    /// the initial ELF_ENTER CR3 switch is validated separately, for 10 total
    /// non-preempt CR3 switch lines).
    pub cr3_switches: u64,
    /// Whether `ALPHEX_WX_PAGING active=1` was observed.
    pub wx_paging: bool,
    /// Number of `ALPHEX_POLICY_DENY` records validated (M9 expected 1).
    pub policy_denies: u64,
    /// Number of validated preemption pairs (M9 requires at least 2, with
    /// both directions 2->3 and 3->2 represented).
    pub preempt_switches: u64,
    /// Number of `ALPHEX_FRAME_RECLAIM` records validated (M9 expected 2).
    pub frame_reclaims: u64,
    /// Whether the `ALPHEX_WAIT_OK waiter=2 child=3 status=0` record was
    /// observed before the seq 52 wait return.
    pub wait_ok: bool,
    /// Number of `ALPHEX_KSTACK_LOAD` records validated (M9 expected 2).
    pub kstack_loads: u64,
    /// LSTAR value reported by `ALPHEX_SYSCALL_MSR_OK lstar=0x...`.
    pub syscall_msr_lstar: u64,
    /// Whether `ALPHEX_ACPI_OK` was observed with valid fields.
    pub acpi_ok: bool,
    /// Number of ACPI tables reported by `ALPHEX_ACPI_OK tables=...`.
    pub acpi_tables: u64,
    /// Number of enabled CPUs reported by `ALPHEX_ACPI_OK cpus=...`.
    pub acpi_cpus: u64,
    /// Number of `ALPHEX_IPC_SEND` records validated (M9 expected 1).
    pub ipc_sends: u64,
    /// Number of `ALPHEX_IPC_RECV` records validated (M9 expected 1).
    pub ipc_recvs: u64,
    /// Number of `ALPHEX_WAIT_TIMEOUT` records validated (M9 expected 1).
    pub wait_timeouts: u64,
}

/// One recognized, ordered line of the deterministic M9 serial log contract.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SerialEvent {
    SyscallMsrOk { lstar: u64 },
    Boot { magic: u32, mbi: u64 },
    MemoryMap { regions: u64, usable_kib: u64 },
    HeapOk { heap_kib: u64, reused: u64 },
    PolicyOk { tasks: u64, rules: u64, max_user_pages: u64 },
    RamfsOk { files: u64, handles: u64 },
    AcpiOk {
        rev: u64,
        tables: u64,
        lapic: u64,
        cpus: u64,
    },
    BreakpointRecovered,
    TimerOk { ticks: u64 },
    BootOk,
    UserEnter,
    Syscall { seq: u64, nr: u64 },
    Return { seq: u64, nr: u64, ret: i64 },
    Payload(&'static str),
    ProcessExit { pid: u64, code: i64 },
    UserExit { code: u64 },
    ElfLoad {
        pid: u64,
        entry: u64,
        segments: u64,
        bytes: u64,
        cr3: u64,
    },
    KstackLoad { pid: u64, sp0: u64 },
    WxPaging { active: u64 },
    ElfEnter { pid: u64 },
    Cr3Switch { pid: u64, cr3: u64 },
    SchedSwitch { from: u64, to: u64, reason: &'static str },
    Preempt { from: u64, to: u64 },
    PolicyDeny { pid: u64, nr: u64 },
    IpcSend { from: u64, to: u64, len: u64 },
    IpcRecv { by: u64, from: u64, len: u64 },
    FrameReclaim { pid: u64, frames: u64, free: u64 },
    WaitOk { waiter: u64, child: u64, status: i64 },
    WaitTimeout { waiter: u64, child: u64 },
    SchedIdle,
}

fn read_u16(bytes: &[u8], offset: usize, what: &'static str) -> Result<u16, BootCheckError> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or(BootCheckError::Truncated(what))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize, what: &'static str) -> Result<u32, BootCheckError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or(BootCheckError::Truncated(what))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize, what: &'static str) -> Result<u64, BootCheckError> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or(BootCheckError::Truncated(what))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

struct Elf {
    entry: u64,
    segments: Vec<Segment>,
    sections: Vec<Section>,
    symbols: Vec<Symbol>,
}

struct Section {
    name: String,
    ty: u32,
    addr: u64,
    offset: u64,
    size: u64,
}

fn parse_elf(bytes: &[u8]) -> Result<Elf, BootCheckError> {
    if bytes.len() < 64 {
        return Err(BootCheckError::TooShort);
    }
    if &bytes[0..4] != b"\x7fELF" {
        return Err(BootCheckError::BadMagic);
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err(BootCheckError::UnsupportedFormat);
    }
    let e_type = read_u16(bytes, 16, "ELF header")?;
    let e_machine = read_u16(bytes, 18, "ELF header")?;
    if e_type != 2 || e_machine != 62 {
        return Err(BootCheckError::UnsupportedMachine);
    }
    let entry = read_u64(bytes, 24, "ELF header")?;
    let phoff = read_u64(bytes, 32, "ELF header")? as usize;
    let shoff = read_u64(bytes, 40, "ELF header")? as usize;
    let phentsize = read_u16(bytes, 54, "ELF header")? as usize;
    let phnum = read_u16(bytes, 56, "ELF header")? as usize;
    let shentsize = read_u16(bytes, 58, "ELF header")? as usize;
    let shnum = read_u16(bytes, 60, "ELF header")? as usize;
    let shstrndx = read_u16(bytes, 62, "ELF header")? as usize;

    let mut segments = Vec::new();
    for index in 0..phnum {
        let base = phoff
            .checked_add(index * phentsize)
            .ok_or(BootCheckError::Truncated("program headers"))?;
        if phentsize < 56 || base + 56 > bytes.len() {
            return Err(BootCheckError::Truncated("program headers"));
        }
        let p_type = read_u32(bytes, base, "program header")?;
        if p_type != PT_LOAD {
            continue;
        }
        segments.push(Segment {
            flags: read_u32(bytes, base + 4, "program header")?,
            file_offset: read_u64(bytes, base + 8, "program header")?,
            virt_addr: read_u64(bytes, base + 16, "program header")?,
            phys_addr: read_u64(bytes, base + 24, "program header")?,
            file_size: read_u64(bytes, base + 32, "program header")?,
            mem_size: read_u64(bytes, base + 40, "program header")?,
        });
    }

    let mut raw_sections = Vec::new();
    if shnum > 0 && shentsize >= 64 {
        for index in 0..shnum {
            let base = shoff
                .checked_add(index * shentsize)
                .ok_or(BootCheckError::Truncated("section headers"))?;
            if base + 64 > bytes.len() {
                return Err(BootCheckError::Truncated("section headers"));
            }
            raw_sections.push((
                read_u32(bytes, base, "section header")? as usize,
                read_u32(bytes, base + 4, "section header")?,
                read_u64(bytes, base + 16, "section header")?,
                read_u64(bytes, base + 24, "section header")?,
                read_u64(bytes, base + 32, "section header")?,
                read_u32(bytes, base + 40, "section header")? as usize,
                read_u64(bytes, base + 56, "section header")? as usize,
            ));
        }
    }

    let shstr_section = raw_sections.get(shstrndx);
    let shstr_data: &[u8] = match shstr_section {
        Some((_, _, _, offset, size, _, _)) => {
            let start = *offset as usize;
            let end = start
                .checked_add(*size as usize)
                .ok_or(BootCheckError::Truncated("section name table"))?;
            bytes
                .get(start..end)
                .ok_or(BootCheckError::Truncated("section name table"))?
        }
        None => &[],
    };

    let read_name = |table: &[u8], offset: usize| -> String {
        if offset >= table.len() {
            return String::new();
        }
        let end = table[offset..]
            .iter()
            .position(|&b| b == 0)
            .map(|len| offset + len)
            .unwrap_or(table.len());
        String::from_utf8_lossy(&table[offset..end]).into_owned()
    };

    let mut sections = Vec::new();
    for &(name_off, ty, addr, offset, size, link, entsize) in &raw_sections {
        sections.push((
            Section {
                name: read_name(shstr_data, name_off),
                ty,
                addr,
                offset,
                size,
            },
            link,
            entsize,
        ));
    }

    let mut symbols = Vec::new();
    for (section, link, entsize) in &sections {
        if section.ty != SHT_SYMTAB {
            continue;
        }
        let strtab = match sections.get(*link) {
            Some((strtab, _, _)) => strtab,
            None => continue,
        };
        let str_start = strtab.offset as usize;
        let str_end = str_start
            .checked_add(strtab.size as usize)
            .ok_or(BootCheckError::Truncated("string table"))?;
        let str_data = bytes
            .get(str_start..str_end)
            .ok_or(BootCheckError::Truncated("string table"))?;
        let entry_size = if *entsize == 0 { 24 } else { *entsize };
        let table_start = section.offset as usize;
        let table_end = table_start
            .checked_add(section.size as usize)
            .ok_or(BootCheckError::Truncated("symbol table"))?;
        if table_end > bytes.len() {
            return Err(BootCheckError::Truncated("symbol table"));
        }
        let mut cursor = table_start;
        while cursor + 24 <= table_end {
            let name_off = read_u32(bytes, cursor, "symbol table")? as usize;
            let value = read_u64(bytes, cursor + 8, "symbol table")?;
            let size = read_u64(bytes, cursor + 16, "symbol table")?;
            symbols.push(Symbol {
                name: read_name(str_data, name_off),
                value,
                size,
            });
            cursor += entry_size.max(24);
        }
    }

    let sections = sections.into_iter().map(|(section, _, _)| section).collect();
    Ok(Elf {
        entry,
        segments,
        sections,
        symbols,
    })
}

fn find_multiboot_header(bytes: &[u8]) -> Option<(usize, u32)> {
    let limit = bytes.len().min(MULTIBOOT_HEADER_SCAN_LIMIT);
    let mut offset = 0usize;
    while offset + 12 <= limit {
        if let Ok(magic) = read_u32(bytes, offset, "multiboot header") {
            if magic == MULTIBOOT_MAGIC {
                let flags = u32::from_le_bytes([
                    bytes[offset + 4],
                    bytes[offset + 5],
                    bytes[offset + 6],
                    bytes[offset + 7],
                ]);
                let checksum = u32::from_le_bytes([
                    bytes[offset + 8],
                    bytes[offset + 9],
                    bytes[offset + 10],
                    bytes[offset + 11],
                ]);
                if magic.wrapping_add(flags).wrapping_add(checksum) == 0 {
                    return Some((offset, flags));
                }
            }
        }
        offset += 4;
    }
    None
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn virt_to_file_offset(elf: &Elf, address: u64) -> Option<u64> {
    elf.segments.iter().find_map(|segment| {
        let in_mem = address >= segment.virt_addr
            && address < segment.virt_addr.saturating_add(segment.mem_size);
        if in_mem {
            let delta = address - segment.virt_addr;
            if delta < segment.file_size {
                return Some(segment.file_offset + delta);
            }
        }
        None
    })
}

/// Inspects an ELF64 kernel image and evaluates all boot checks.
///
/// Returns an error only when the file cannot be parsed as an ELF64 x86-64
/// executable; failed boot requirements are returned as failed [`Check`]s
/// inside [`BootReport`].
pub fn inspect(bytes: &[u8]) -> Result<BootReport, BootCheckError> {
    let elf = parse_elf(bytes)?;
    let mut checks = Vec::new();

    checks.push(Check {
        name: "elf64-x86-64-executable",
        passed: true,
        detail: format!(
            "ELF64 little-endian EXEC, machine x86-64, {} loadable segment(s)",
            elf.segments.len()
        ),
    });

    // W^X: no loadable segment may be both writable and executable.
    let wx: Vec<&Segment> = elf
        .segments
        .iter()
        .filter(|segment| segment.flags & PF_X != 0 && segment.flags & PF_W != 0)
        .collect();
    checks.push(Check {
        name: "no-writable-executable-segment",
        passed: wx.is_empty(),
        detail: if wx.is_empty() {
            format!("{} loadable segment(s) checked", elf.segments.len())
        } else {
            format!("{} segment(s) are both PF_W and PF_X", wx.len())
        },
    });

    // Load addresses at or above 1 MiB and inside the 1 GiB identity map.
    let bad_load: Vec<String> = elf
        .segments
        .iter()
        .filter(|segment| {
            segment.phys_addr < KERNEL_MIN_LOAD_ADDRESS
                || segment
                    .phys_addr
                    .saturating_add(segment.mem_size)
                    .saturating_add(0x20_0000)
                    > 0x4000_0000
        })
        .map(|segment| format!("phys=0x{:x} mem=0x{:x}", segment.phys_addr, segment.mem_size))
        .collect();
    checks.push(Check {
        name: "segments-load-above-1mib-within-identity-map",
        passed: !elf.segments.is_empty() && bad_load.is_empty(),
        detail: if bad_load.is_empty() {
            format!(
                "lowest phys=0x{:x}, highest end=0x{:x}",
                elf.segments.iter().map(|s| s.phys_addr).min().unwrap_or(0),
                elf.segments
                    .iter()
                    .map(|s| s.phys_addr.saturating_add(s.mem_size))
                    .max()
                    .unwrap_or(0)
            )
        } else {
            bad_load.join("; ")
        },
    });

    // Entry point must lie inside an executable file-backed segment.
    let entry_segment = elf.segments.iter().find(|segment| {
        segment.flags & PF_X != 0
            && elf.entry >= segment.virt_addr
            && elf.entry
                < segment
                    .virt_addr
                    .saturating_add(segment.file_size.max(1))
    });
    checks.push(Check {
        name: "entry-point-in-executable-segment",
        passed: entry_segment.is_some(),
        detail: match entry_segment {
            Some(segment) => format!(
                "entry=0x{:x} in segment virt=0x{:x} file_size=0x{:x} flags=0x{:x}",
                elf.entry, segment.virt_addr, segment.file_size, segment.flags
            ),
            None => format!("entry=0x{:x} is not in an executable segment", elf.entry),
        },
    });

    // Multiboot1 header: magic + checksum in first 8 KiB.
    let header = find_multiboot_header(bytes);
    let header_covered = header.is_some_and(|(offset, _)| {
        let offset = offset as u64;
        elf.segments.iter().any(|segment| {
            offset >= segment.file_offset
                && offset + 12 <= segment.file_offset.saturating_add(segment.file_size)
        })
    });
    checks.push(Check {
        name: "multiboot1-header-in-first-8k",
        passed: header.is_some(),
        detail: match header {
            Some((offset, flags)) => format!(
                "magic=0x{MULTIBOOT_MAGIC:08x} flags=0x{flags:x} checksum valid at offset {offset} (0x{offset:x}); covered_by_load_segment={header_covered}"
            ),
            None => "no valid Multiboot1 header (magic+checksum) in first 8192 bytes".to_string(),
        },
    });
    checks.push(Check {
        name: "multiboot1-header-covered-by-load-segment",
        passed: header.is_some() && header_covered,
        detail: if header.is_some() && header_covered {
            "header file range is inside a PT_LOAD segment".to_string()
        } else {
            "header is missing or not covered by any PT_LOAD file range".to_string()
        },
    });
    let flags_ok = header.is_some_and(|(_, flags)| flags & 0x3 == 0x3);
    checks.push(Check {
        name: "multiboot1-page-align-and-memory-info",
        passed: flags_ok,
        detail: match header {
            Some((_, flags)) => format!(
                "flags=0x{flags:x} (PAGE_ALIGN={}, MEMORY_INFO={})",
                flags & 1 == 1,
                flags & 2 == 2
            ),
            None => "flags unavailable (header missing)".to_string(),
        },
    });

    // Long-mode bring-up symbols.
    let start = elf.symbols.iter().find(|s| s.name == "_start");
    let boot32 = elf
        .symbols
        .iter()
        .find(|s| s.name == "alphex_boot32_start");
    let boot64 = elf
        .symbols
        .iter()
        .find(|s| s.name == "alphex_boot64_entry");
    let kmain = elf.symbols.iter().find(|s| s.name == "alphex_kmain");
    let stub_ok = start.is_some()
        && boot32.is_some()
        && boot64.is_some()
        && kmain.is_some()
        && start.unwrap().value == elf.entry
        && boot32.unwrap().value == elf.entry
        && boot64.unwrap().value > boot32.unwrap().value
        && kmain.unwrap().value > boot64.unwrap().value;
    checks.push(Check {
        name: "long-mode-bring-up-symbols",
        passed: stub_ok,
        detail: match (start, boot32, boot64, kmain) {
            (Some(s), Some(b32), Some(b64), Some(k)) => format!(
                "_start=0x{:x} boot32=0x{:x} boot64=0x{:x} kmain=0x{:x} entry=0x{:x}",
                s.value, b32.value, b64.value, k.value, elf.entry
            ),
            _ => "missing one of _start, alphex_boot32_start, alphex_boot64_entry, alphex_kmain"
                .to_string(),
        },
    });

    // Hand-written transition instruction patterns in .text between the stub
    // and the 64-bit entry point.
    let transition_detail: String;
    let mut transition_ok = false;
    if let (Some(boot32), Some(boot64)) = (boot32, boot64) {
        let start_off = virt_to_file_offset(&elf, boot32.value);
        let end_off = virt_to_file_offset(&elf, boot64.value);
        if let (Some(start_off), Some(end_off)) = (start_off, end_off) {
            let start_off = start_off as usize;
            let end_off = (end_off as usize).min(bytes.len());
            if start_off < end_off {
                let stub = &bytes[start_off..end_off];
                let patterns: &[(&str, &[u8])] = &[
                    ("mov cr3, eax", &[0x0f, 0x22, 0xd8]),
                    ("mov cr4, eax (PAE+OSFXSR+OSXMMEXCPT)", &[0x0f, 0x22, 0xe0]),
                    ("or eax, 0x620", &[0x0d, 0x20, 0x06, 0x00, 0x00]),
                    ("mov ecx, 0xc0000080 (EFER)", &[0xb9, 0x80, 0x00, 0x00, 0xc0]),
                    ("rdmsr", &[0x0f, 0x32]),
                    ("wrmsr", &[0x0f, 0x30]),
                    ("or eax, 0x80000001 (PG|PE)", &[0x0d, 0x01, 0x00, 0x00, 0x80]),
                    ("mov cr0, eax", &[0x0f, 0x22, 0xc0]),
                    ("lret (far return to 64-bit entry)", &[0xcb]),
                ];
                let missing: Vec<&str> = patterns
                    .iter()
                    .filter(|(_, pattern)| !contains(stub, pattern))
                    .map(|(name, _)| *name)
                    .collect();
                transition_ok = missing.is_empty();
                transition_detail = if missing.is_empty() {
                    format!(
                        "all {} transition instruction patterns present in 0x{:x}..0x{:x} ({} bytes)",
                        patterns.len(),
                        boot32.value,
                        boot64.value,
                        stub.len()
                    )
                } else {
                    format!("missing patterns: {}", missing.join(", "))
                };
            } else {
                transition_detail = "stub range is empty or unmapped".to_string();
            }
        } else {
            transition_detail = "could not map stub addresses to file offsets".to_string();
        }
    } else {
        transition_detail = "stub symbols missing".to_string();
    }
    checks.push(Check {
        name: "long-mode-transition-encodings",
        passed: transition_ok,
        detail: transition_detail,
    });

    // .bss layout: 12 KiB page tables (4 KiB aligned) + 16 KiB stack.
    let bss = elf.sections.iter().find(|section| section.name == ".bss");
    let sym_addr = |name: &str| elf.symbols.iter().find(|s| s.name == name).map(|s| s.value);
    let pml4 = sym_addr("alphex_pml4");
    let pdpt = sym_addr("alphex_pdpt");
    let pd = sym_addr("alphex_pd");
    let stack = sym_addr("kstack");
    let stack_top = sym_addr("kstack_top");
    let mut bss_ok = false;
    let mut bss_detail = String::from("missing .bss section or layout symbols");
    if let (Some(bss), Some(pml4), Some(pdpt), Some(pd), Some(stack), Some(stack_top)) =
        (bss, pml4, pdpt, pd, stack, stack_top)
    {
        let page_tables_ok = bss.ty == SHT_NOBITS
            && pml4 % 4096 == 0
            && pdpt == pml4 + 0x1000
            && pd == pml4 + 0x2000
            && stack_top.saturating_sub(stack) >= 0x4000
            && stack_top % 16 == 0;
        let in_bss = |addr: u64| addr >= bss.addr && addr < bss.addr + bss.size;
        let contains_all = in_bss(pml4)
            && in_bss(pdpt)
            && in_bss(pd)
            && in_bss(stack)
            && in_bss(stack_top);
        let covers = bss.size >= 0x7000;
        bss_ok = page_tables_ok && contains_all && covers;
        bss_detail = format!(
            ".bss addr=0x{:x} size=0x{:x} NOBITS={}; pml4=0x{:x} pdpt=0x{:x} pd=0x{:x} (4KiB aligned, 12KiB); stack=kstack 0x{:x}..0x{:x} (0x{:x} bytes)",
            bss.addr,
            bss.size,
            bss.ty == SHT_NOBITS,
            pml4,
            pdpt,
            pd,
            stack,
            stack_top,
            stack_top.saturating_sub(stack)
        );
    }
    checks.push(Check {
        name: "bss-page-tables-and-bootstrap-stack",
        passed: bss_ok,
        detail: bss_detail,
    });

    // .bss heap arena: 4 KiB aligned, at least 256 KiB, inside .bss.
    let heap_symbol = elf.symbols.iter().find(|s| s.name == "alphex_heap");
    let mut heap_ok = false;
    let mut heap_detail = String::from("missing .bss section or alphex_heap symbol");
    if let (Some(bss), Some(symbol)) = (bss, heap_symbol) {
        let in_bss = symbol.value >= bss.addr
            && symbol
                .value
                .checked_add(symbol.size)
                .is_some_and(|end| end <= bss.addr + bss.size);
        heap_ok = bss.ty == SHT_NOBITS
            && symbol.value % 4096 == 0
            && symbol.size >= 0x4_0000
            && in_bss;
        heap_detail = format!(
            "alphex_heap=0x{:x} size=0x{:x} (4KiB aligned={}, inside .bss={}, min 256KiB={})",
            symbol.value,
            symbol.size,
            symbol.value % 4096 == 0,
            in_bss,
            symbol.size >= 0x4_0000
        );
    }
    checks.push(Check {
        name: "bss-heap-region",
        passed: heap_ok,
        detail: heap_detail,
    });

    // Boot markers embedded as data in the image.
    let markers_found: Vec<String> = REQUIRED_MARKERS
        .iter()
        .filter(|marker| contains(bytes, marker.as_bytes()))
        .map(|marker| (*marker).to_string())
        .collect();
    let missing_markers: Vec<&str> = REQUIRED_MARKERS
        .iter()
        .filter(|marker| !contains(bytes, marker.as_bytes()))
        .map(|marker| *marker)
        .collect();
    checks.push(Check {
        name: "boot-log-markers-embedded",
        passed: missing_markers.is_empty(),
        detail: if missing_markers.is_empty() {
            format!("all {} markers present", REQUIRED_MARKERS.len())
        } else {
            format!("missing markers: {}", missing_markers.join(", "))
        },
    });

    Ok(BootReport {
        entry: elf.entry,
        multiboot_offset: header.map(|(offset, _)| offset),
        multiboot_flags: header.map(|(_, flags)| flags),
        segments: elf.segments,
        symbols: elf.symbols,
        markers_found,
        checks,
    })
}

fn exact_fields<'a>(line: &'a str, name: &str, count: usize) -> Result<Vec<&'a str>, String> {
    let mut parts = line.split_whitespace();
    if parts.next() != Some(name) {
        return Err(format!("malformed {name} line: {line}"));
    }
    let fields: Vec<&str> = parts.collect();
    if fields.len() != count {
        return Err(format!("malformed {name} line: {line}"));
    }
    Ok(fields)
}

fn field_u64(line: &str, fields: &[&str], index: usize, key: &str, name: &str) -> Result<u64, String> {
    let token = fields.get(index).copied().unwrap_or("");
    let value = token
        .strip_prefix(key)
        .ok_or_else(|| format!("malformed {name} line: expected {key} in line: {line}"))?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid {key} value in line: {line}"));
    }
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid {key} value in line: {line}"))
}

fn field_i64(line: &str, fields: &[&str], index: usize, key: &str, name: &str) -> Result<i64, String> {
    let token = fields.get(index).copied().unwrap_or("");
    let value = token
        .strip_prefix(key)
        .ok_or_else(|| format!("malformed {name} line: expected {key} in line: {line}"))?;
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid {key} value in line: {line}"));
    }
    value
        .parse::<i64>()
        .map_err(|_| format!("invalid {key} value in line: {line}"))
}

fn field_hex(line: &str, fields: &[&str], index: usize, key: &str, name: &str) -> Result<u64, String> {
    let token = fields.get(index).copied().unwrap_or("");
    let value = token
        .strip_prefix(key)
        .ok_or_else(|| format!("malformed {name} line: expected {key} in line: {line}"))?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid {key} value in line: {line}"));
    }
    u64::from_str_radix(value, 16).map_err(|_| format!("invalid {key} value in line: {line}"))
}

fn field_str<'a>(line: &str, fields: &[&'a str], index: usize, key: &str, name: &str) -> Result<&'a str, String> {
    let token = fields.get(index).copied().unwrap_or("");
    let value = token
        .strip_prefix(key)
        .ok_or_else(|| format!("malformed {name} line: expected {key} in line: {line}"))?;
    if value.is_empty() {
        return Err(format!("invalid {key} value in line: {line}"));
    }
    Ok(value)
}

fn parse_boot_event(line: &str) -> Result<SerialEvent, String> {
    let fields = exact_fields(line, "ALPHEX_BOOT", 2).map_err(|_| {
        format!("malformed ALPHEX_BOOT line (expected magic=0x<hex> mbi=0x<hex>): {line}")
    })?;
    let magic_wide = field_hex(line, &fields, 0, "magic=0x", "ALPHEX_BOOT")?;
    let magic = u32::try_from(magic_wide)
        .map_err(|_| format!("invalid magic value in line: {line}"))?;
    let mbi = field_hex(line, &fields, 1, "mbi=0x", "ALPHEX_BOOT")?;
    Ok(SerialEvent::Boot { magic, mbi })
}

const SERIAL_PAYLOADS: &[&str] = &[
    "ALPHEX_USER_MODE",
    "ALPHEX_USER_LOG ALPHEX_USER_DEBUG",
    "ALPHEX_P2_A",
    "ALPHEX_P2_B",
    "ALPHEX_P2_C",
    "ALPHEX_P3_A",
    "ALPHEX_P3_B",
    "ALPHEX_P3_C",
    "ALPHEX_P2_FS_OK",
    "ALPHEX_P2_SPIN",
    "ALPHEX_P2_TIMEOUT_OK",
    "ALPHEX_P2_WAIT_OK",
    "ALPHEX_P3_FS_OK",
    "ALPHEX_P3_SPIN",
];

fn parse_serial_event(line: &str) -> Result<Option<SerialEvent>, String> {
    if let Some(payload) = SERIAL_PAYLOADS.iter().find(|payload| **payload == line) {
        return Ok(Some(SerialEvent::Payload(payload)));
    }
    let name = line.split_whitespace().next().unwrap_or("");
    match name {
        "ALPHEX_SYSCALL_MSR_OK" => {
            let fields = exact_fields(line, "ALPHEX_SYSCALL_MSR_OK", 1)?;
            let lstar = field_hex(line, &fields, 0, "lstar=0x", "ALPHEX_SYSCALL_MSR_OK")?;
            if lstar == 0 {
                return Err(format!("ALPHEX_SYSCALL_MSR_OK lstar must be non-zero: {line}"));
            }
            Ok(Some(SerialEvent::SyscallMsrOk { lstar }))
        }
        "ALPHEX_BOOT" => parse_boot_event(line).map(Some),
        "ALPHEX_MEMORY_MAP" => {
            let fields = exact_fields(line, "ALPHEX_MEMORY_MAP", 2)?;
            Ok(Some(SerialEvent::MemoryMap {
                regions: field_u64(line, &fields, 0, "regions=", "ALPHEX_MEMORY_MAP")?,
                usable_kib: field_u64(line, &fields, 1, "usable_kib=", "ALPHEX_MEMORY_MAP")?,
            }))
        }
        "ALPHEX_HEAP_OK" => {
            let fields = exact_fields(line, "ALPHEX_HEAP_OK", 2)?;
            Ok(Some(SerialEvent::HeapOk {
                heap_kib: field_u64(line, &fields, 0, "heap_kib=", "ALPHEX_HEAP_OK")?,
                reused: field_u64(line, &fields, 1, "reused=", "ALPHEX_HEAP_OK")?,
            }))
        }
        "ALPHEX_POLICY_OK" => {
            let fields = exact_fields(line, "ALPHEX_POLICY_OK", 3)?;
            Ok(Some(SerialEvent::PolicyOk {
                tasks: field_u64(line, &fields, 0, "tasks=", "ALPHEX_POLICY_OK")?,
                rules: field_u64(line, &fields, 1, "rules=", "ALPHEX_POLICY_OK")?,
                max_user_pages: field_u64(
                    line,
                    &fields,
                    2,
                    "max_user_pages=",
                    "ALPHEX_POLICY_OK",
                )?,
            }))
        }
        "ALPHEX_RAMFS_OK" => {
            let fields = exact_fields(line, "ALPHEX_RAMFS_OK", 2)?;
            Ok(Some(SerialEvent::RamfsOk {
                files: field_u64(line, &fields, 0, "files=", "ALPHEX_RAMFS_OK")?,
                handles: field_u64(line, &fields, 1, "handles=", "ALPHEX_RAMFS_OK")?,
            }))
        }
        "ALPHEX_ACPI_OK" => {
            let fields = exact_fields(line, "ALPHEX_ACPI_OK", 4)?;
            let rev = field_u64(line, &fields, 0, "rev=", "ALPHEX_ACPI_OK")?;
            let tables = field_u64(line, &fields, 1, "tables=", "ALPHEX_ACPI_OK")?;
            let lapic = field_hex(line, &fields, 2, "lapic=0x", "ALPHEX_ACPI_OK")?;
            let cpus = field_u64(line, &fields, 3, "cpus=", "ALPHEX_ACPI_OK")?;
            if rev > 2 || tables == 0 || lapic == 0 || cpus == 0 {
                return Err(format!("invalid ALPHEX_ACPI_OK values: {line}"));
            }
            Ok(Some(SerialEvent::AcpiOk {
                rev,
                tables,
                lapic,
                cpus,
            }))
        }
        "ALPHEX_BREAKPOINT_RECOVERED" if line == "ALPHEX_BREAKPOINT_RECOVERED" => {
            Ok(Some(SerialEvent::BreakpointRecovered))
        }
        "ALPHEX_TIMER_OK" => {
            let fields = exact_fields(line, "ALPHEX_TIMER_OK", 1)?;
            Ok(Some(SerialEvent::TimerOk {
                ticks: field_u64(line, &fields, 0, "ticks=", "ALPHEX_TIMER_OK")?,
            }))
        }
        "ALPHEX_BOOT_OK" if line == "ALPHEX_BOOT_OK" => Ok(Some(SerialEvent::BootOk)),
        "ALPHEX_USER_ENTER" if line == "ALPHEX_USER_ENTER" => {
            Ok(Some(SerialEvent::UserEnter))
        }
        "ALPHEX_USER_SYSCALL" => {
            let fields = exact_fields(line, "ALPHEX_USER_SYSCALL", 3)?;
            let seq = field_u64(line, &fields, 0, "seq=", "ALPHEX_USER_SYSCALL")?;
            let nr = field_u64(line, &fields, 1, "nr=", "ALPHEX_USER_SYSCALL")?;
            let cpl = field_u64(line, &fields, 2, "cpl=", "ALPHEX_USER_SYSCALL")?;
            if cpl != 3 {
                return Err(format!("ring-3 syscall line is not cpl=3: {line}"));
            }
            Ok(Some(SerialEvent::Syscall { seq, nr }))
        }
        "ALPHEX_SYSCALL_RETURN" => {
            let fields = exact_fields(line, "ALPHEX_SYSCALL_RETURN", 3)?;
            Ok(Some(SerialEvent::Return {
                seq: field_u64(line, &fields, 0, "seq=", "ALPHEX_SYSCALL_RETURN")?,
                nr: field_u64(line, &fields, 1, "nr=", "ALPHEX_SYSCALL_RETURN")?,
                ret: field_i64(line, &fields, 2, "ret=", "ALPHEX_SYSCALL_RETURN")?,
            }))
        }
        "ALPHEX_PROCESS_EXIT" => {
            let fields = exact_fields(line, "ALPHEX_PROCESS_EXIT", 2)?;
            let pid = field_u64(line, &fields, 0, "pid=", "ALPHEX_PROCESS_EXIT")?;
            let code = field_i64(line, &fields, 1, "code=", "ALPHEX_PROCESS_EXIT")?;
            if code != 0 {
                return Err(format!(
                    "nonzero process exit code: ALPHEX_PROCESS_EXIT pid={pid} code={code}"
                ));
            }
            Ok(Some(SerialEvent::ProcessExit { pid, code }))
        }
        "ALPHEX_USER_EXIT" => {
            let fields = exact_fields(line, "ALPHEX_USER_EXIT", 1)?;
            let code = field_u64(line, &fields, 0, "code=", "ALPHEX_USER_EXIT")?;
            if code != 0 {
                return Err(format!(
                    "nonzero ring-3 exit code: ALPHEX_USER_EXIT code={code}"
                ));
            }
            Ok(Some(SerialEvent::UserExit { code }))
        }
        "ALPHEX_ELF_LOAD" => {
            let fields = exact_fields(line, "ALPHEX_ELF_LOAD", 5)?;
            Ok(Some(SerialEvent::ElfLoad {
                pid: field_u64(line, &fields, 0, "pid=", "ALPHEX_ELF_LOAD")?,
                entry: field_hex(line, &fields, 1, "entry=0x", "ALPHEX_ELF_LOAD")?,
                segments: field_u64(line, &fields, 2, "segments=", "ALPHEX_ELF_LOAD")?,
                bytes: field_u64(line, &fields, 3, "bytes=", "ALPHEX_ELF_LOAD")?,
                cr3: field_hex(line, &fields, 4, "cr3=0x", "ALPHEX_ELF_LOAD")?,
            }))
        }
        "ALPHEX_KSTACK_LOAD" => {
            let fields = exact_fields(line, "ALPHEX_KSTACK_LOAD", 2)?;
            Ok(Some(SerialEvent::KstackLoad {
                pid: field_u64(line, &fields, 0, "pid=", "ALPHEX_KSTACK_LOAD")?,
                sp0: field_hex(line, &fields, 1, "sp0=0x", "ALPHEX_KSTACK_LOAD")?,
            }))
        }
        "ALPHEX_WX_PAGING" => {
            let fields = exact_fields(line, "ALPHEX_WX_PAGING", 1)?;
            Ok(Some(SerialEvent::WxPaging {
                active: field_u64(line, &fields, 0, "active=", "ALPHEX_WX_PAGING")?,
            }))
        }
        "ALPHEX_ELF_ENTER" => {
            let fields = exact_fields(line, "ALPHEX_ELF_ENTER", 1)?;
            Ok(Some(SerialEvent::ElfEnter {
                pid: field_u64(line, &fields, 0, "pid=", "ALPHEX_ELF_ENTER")?,
            }))
        }
        "ALPHEX_CR3_SWITCH" => {
            let fields = exact_fields(line, "ALPHEX_CR3_SWITCH", 2)?;
            Ok(Some(SerialEvent::Cr3Switch {
                pid: field_u64(line, &fields, 0, "pid=", "ALPHEX_CR3_SWITCH")?,
                cr3: field_hex(line, &fields, 1, "cr3=0x", "ALPHEX_CR3_SWITCH")?,
            }))
        }
        "ALPHEX_SCHED_SWITCH" => {
            let fields = exact_fields(line, "ALPHEX_SCHED_SWITCH", 3)?;
            let reason = match field_str(line, &fields, 2, "reason=", "ALPHEX_SCHED_SWITCH")? {
                "yield" => "yield",
                "wait" => "wait",
                "exit" => "exit",
                "timeout" => "timeout",
                other => return Err(format!("invalid scheduler switch reason: {other}")),
            };
            Ok(Some(SerialEvent::SchedSwitch {
                from: field_u64(line, &fields, 0, "from=", "ALPHEX_SCHED_SWITCH")?,
                to: field_u64(line, &fields, 1, "to=", "ALPHEX_SCHED_SWITCH")?,
                reason,
            }))
        }
        "ALPHEX_PREEMPT" => {
            let fields = exact_fields(line, "ALPHEX_PREEMPT", 2)?;
            Ok(Some(SerialEvent::Preempt {
                from: field_u64(line, &fields, 0, "from=", "ALPHEX_PREEMPT")?,
                to: field_u64(line, &fields, 1, "to=", "ALPHEX_PREEMPT")?,
            }))
        }
        "ALPHEX_POLICY_DENY" => {
            let fields = exact_fields(line, "ALPHEX_POLICY_DENY", 2)?;
            Ok(Some(SerialEvent::PolicyDeny {
                pid: field_u64(line, &fields, 0, "pid=", "ALPHEX_POLICY_DENY")?,
                nr: field_u64(line, &fields, 1, "nr=", "ALPHEX_POLICY_DENY")?,
            }))
        }
        "ALPHEX_FRAME_RECLAIM" => {
            let fields = exact_fields(line, "ALPHEX_FRAME_RECLAIM", 3)?;
            Ok(Some(SerialEvent::FrameReclaim {
                pid: field_u64(line, &fields, 0, "pid=", "ALPHEX_FRAME_RECLAIM")?,
                frames: field_u64(line, &fields, 1, "frames=", "ALPHEX_FRAME_RECLAIM")?,
                free: field_u64(line, &fields, 2, "free=", "ALPHEX_FRAME_RECLAIM")?,
            }))
        }
        "ALPHEX_WAIT_OK" => {
            let fields = exact_fields(line, "ALPHEX_WAIT_OK", 3)?;
            Ok(Some(SerialEvent::WaitOk {
                waiter: field_u64(line, &fields, 0, "waiter=", "ALPHEX_WAIT_OK")?,
                child: field_u64(line, &fields, 1, "child=", "ALPHEX_WAIT_OK")?,
                status: field_i64(line, &fields, 2, "status=", "ALPHEX_WAIT_OK")?,
            }))
        }
        "ALPHEX_WAIT_TIMEOUT" => {
            let fields = exact_fields(line, "ALPHEX_WAIT_TIMEOUT", 2)?;
            Ok(Some(SerialEvent::WaitTimeout {
                waiter: field_u64(line, &fields, 0, "waiter=", "ALPHEX_WAIT_TIMEOUT")?,
                child: field_u64(line, &fields, 1, "child=", "ALPHEX_WAIT_TIMEOUT")?,
            }))
        }
        "ALPHEX_IPC_SEND" => {
            let fields = exact_fields(line, "ALPHEX_IPC_SEND", 3)?;
            let from = field_u64(line, &fields, 0, "from=", "ALPHEX_IPC_SEND")?;
            let to = field_u64(line, &fields, 1, "to=", "ALPHEX_IPC_SEND")?;
            let len = field_u64(line, &fields, 2, "len=", "ALPHEX_IPC_SEND")?;
            if from == to || len == 0 || len > 64 {
                return Err(format!("invalid ALPHEX_IPC_SEND values: {line}"));
            }
            Ok(Some(SerialEvent::IpcSend { from, to, len }))
        }
        "ALPHEX_IPC_RECV" => {
            let fields = exact_fields(line, "ALPHEX_IPC_RECV", 3)?;
            let by = field_u64(line, &fields, 0, "by=", "ALPHEX_IPC_RECV")?;
            let from = field_u64(line, &fields, 1, "from=", "ALPHEX_IPC_RECV")?;
            let len = field_u64(line, &fields, 2, "len=", "ALPHEX_IPC_RECV")?;
            if by == from || len == 0 || len > 64 {
                return Err(format!("invalid ALPHEX_IPC_RECV values: {line}"));
            }
            Ok(Some(SerialEvent::IpcRecv { by, from, len }))
        }
        "ALPHEX_SCHED_IDLE" if line == "ALPHEX_SCHED_IDLE" => {
            Ok(Some(SerialEvent::SchedIdle))
        }
        "ALPHEX_BREAKPOINT_RECOVERED"
        | "ALPHEX_BOOT_OK"
        | "ALPHEX_USER_ENTER"
        | "ALPHEX_SCHED_IDLE" => Err(format!("malformed {name} line: {line}")),
        _ => {
            if line.contains("ALPHEX_") {
                Err(format!("unexpected ALPHEX line in M9 serial log: {line}"))
            } else {
                Ok(None)
            }
        }
    }
}

/// Verifies a serial boot log captured from the kernel.
///
/// Validates the deterministic M9 contract in exact line order:
///
/// 1. `ALPHEX_SYSCALL_MSR_OK lstar=0x<hex>` (non-zero), followed by
///    `ALPHEX_BOOT magic=0x<hex> mbi=0x<hex>` reporting the Multiboot1 boot
///    magic `0x2badb002`, `ALPHEX_MEMORY_MAP`, `ALPHEX_HEAP_OK`, the exact
///    `ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512` and
///    `ALPHEX_RAMFS_OK files=0 handles=0` lines, `ALPHEX_ACPI_OK`
///    (`rev<=2`, non-zero tables/lapic/cpus), `ALPHEX_BREAKPOINT_RECOVERED`,
///    `ALPHEX_TIMER_OK ticks=<n>` with `ticks >= 3`, `ALPHEX_BOOT_OK`, and
///    `ALPHEX_USER_ENTER`.
/// 2. A 56-syscall trace (`seq=1..=56`) at `cpl=3` with the M9 expected
///    `(seq, nr, ret)` values, payloads, process exits in `1, 3, 2` order,
///    ELF loads and matching kernel-stack loads for PID 2 and PID 3, W^X
///    paging, IPC send/receive and capability operations, anonymous
///    mmap/munmap results, the `ALPHEX_WAIT_TIMEOUT` expiry and deferred
///    `ALPHEX_WAIT_OK` completion, frame reclaims, scheduler switches for
///    yields/waits/timeout/exit, and final `ALPHEX_SCHED_IDLE`.
/// 3. Preemption pairs (`ALPHEX_PREEMPT` immediately followed by a matching
///    `ALPHEX_CR3_SWITCH`) may be interleaved only after the seq 32
///    policy-denial return and before the seq 52 blocking wait entry; at
///    least two pairs must appear with both `2->3` and `3->2` directions.
///    They are validated and removed before the exact expected event
///    sequence is compared.
///
/// Rejects `ALPHEX_SYSCALL_DENIED`, `ALPHEX_ELF_LOAD_FAIL`,
/// `ALPHEX_EXCEPTION`, `ALPHEX_KERNEL_PANIC`, and `ALPHEX_BOOT_BAD_MAGIC`
/// anywhere in the log, any extra non-empty line after `ALPHEX_SCHED_IDLE`,
/// and any missing, duplicated, reordered, or mismatched line in the
/// contract.
pub fn verify_serial_output(log: &str) -> Result<SerialReport, String> {
    for line in log.lines() {
        let line = line.trim();
        if line.contains("ALPHEX_EXCEPTION") {
            return Err(format!("kernel reported an exception: {line}"));
        }
        if line.contains("ALPHEX_KERNEL_PANIC") {
            return Err(format!("kernel panicked: {line}"));
        }
        if line.contains("ALPHEX_BOOT_BAD_MAGIC") {
            return Err("kernel reported a bad Multiboot magic".to_string());
        }
        if line.contains("ALPHEX_SYSCALL_DENIED") {
            return Err("kernel denied a ring-3 syscall (ALPHEX_SYSCALL_DENIED)".to_string());
        }
        if line.contains("ALPHEX_ELF_LOAD_FAIL") {
            return Err("kernel reported an ELF load failure (ALPHEX_ELF_LOAD_FAIL)".to_string());
        }
    }

    let mut events: Vec<SerialEvent> = Vec::new();
    let mut seen_idle = false;
    for line in log.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen_idle {
            return Err(format!(
                "unexpected non-empty line after ALPHEX_SCHED_IDLE: {trimmed}"
            ));
        }
        if trimmed == "ALPHEX_SCHED_IDLE" {
            seen_idle = true;
        }
        if let Some(event) = parse_serial_event(trimmed)? {
            events.push(event);
        }
    }

    // M9 `syscall`/`sysret` MSR setup record (emitted first at boot).
    let msr_events: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::SyscallMsrOk { lstar } => Some(*lstar),
            _ => None,
        })
        .collect();
    if msr_events.len() != 1 {
        return Err(format!(
            "expected 1 ALPHEX_SYSCALL_MSR_OK record, saw {}",
            msr_events.len()
        ));
    }
    let syscall_msr_lstar = msr_events[0];

    // Boot and M3 header lines.
    let boot_events: Vec<(u32, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::Boot { magic, mbi } => Some((*magic, *mbi)),
            _ => None,
        })
        .collect();
    if boot_events.is_empty() {
        return Err("missing ALPHEX_BOOT magic line".to_string());
    }
    let (magic, mbi) = boot_events[0];
    if magic != MULTIBOOT_BOOT_MAGIC {
        return Err(format!(
            "kernel reported magic 0x{magic:x}, expected 0x{MULTIBOOT_BOOT_MAGIC:x}"
        ));
    }
    let boot_ok = events
        .iter()
        .any(|event| matches!(event, SerialEvent::BootOk));
    if !boot_ok {
        return Err("missing ALPHEX_BOOT_OK marker".to_string());
    }

    let memory_maps: Vec<(u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::MemoryMap {
                regions,
                usable_kib,
            } => Some((*regions, *usable_kib)),
            _ => None,
        })
        .collect();
    if memory_maps.is_empty() {
        return Err("missing ALPHEX_MEMORY_MAP marker".to_string());
    }
    let (memory_regions, usable_kib) = memory_maps[0];
    if memory_regions == 0 || usable_kib == 0 {
        return Err(format!(
            "invalid ALPHEX_MEMORY_MAP values: regions={memory_regions} usable_kib={usable_kib}"
        ));
    }

    let heap_events: Vec<(u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::HeapOk { heap_kib, reused } => Some((*heap_kib, *reused)),
            _ => None,
        })
        .collect();
    if heap_events.is_empty() {
        return Err("missing ALPHEX_HEAP_OK marker".to_string());
    }
    let (heap_kib, heap_reused) = heap_events[0];
    if heap_kib == 0 || heap_reused == 0 {
        return Err(format!(
            "invalid ALPHEX_HEAP_OK values: heap_kib={heap_kib} reused={heap_reused}"
        ));
    }

    let policy_oks: Vec<(u64, u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::PolicyOk {
                tasks,
                rules,
                max_user_pages,
            } => Some((*tasks, *rules, *max_user_pages)),
            _ => None,
        })
        .collect();
    if policy_oks.is_empty() {
        return Err("missing ALPHEX_POLICY_OK marker".to_string());
    }
    let (policy_tasks, policy_rules, policy_max_user_pages) = policy_oks[0];
    if (policy_tasks, policy_rules, policy_max_user_pages) != (3, 36, 512) {
        return Err(format!(
            "invalid ALPHEX_POLICY_OK values: tasks={policy_tasks} rules={policy_rules} max_user_pages={policy_max_user_pages} (expected tasks=3 rules=36 max_user_pages=512)"
        ));
    }

    let ramfs_oks: Vec<(u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::RamfsOk { files, handles } => Some((*files, *handles)),
            _ => None,
        })
        .collect();
    if ramfs_oks.is_empty() {
        return Err("missing ALPHEX_RAMFS_OK marker".to_string());
    }
    let (ramfs_files, ramfs_handles) = ramfs_oks[0];
    if (ramfs_files, ramfs_handles) != (0, 0) {
        return Err(format!(
            "invalid ALPHEX_RAMFS_OK values: files={ramfs_files} handles={ramfs_handles} (expected files=0 handles=0)"
        ));
    }

    let acpi_records: Vec<(u64, u64, u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::AcpiOk {
                rev,
                tables,
                lapic,
                cpus,
            } => Some((*rev, *tables, *lapic, *cpus)),
            _ => None,
        })
        .collect();
    if acpi_records.len() != 1 {
        return Err(format!(
            "expected 1 ALPHEX_ACPI_OK record, saw {}",
            acpi_records.len()
        ));
    }
    let (acpi_rev, acpi_tables, acpi_lapic, acpi_cpus) = acpi_records[0];

    let breakpoint_recovered = events
        .iter()
        .any(|event| matches!(event, SerialEvent::BreakpointRecovered));
    if !breakpoint_recovered {
        return Err("missing ALPHEX_BREAKPOINT_RECOVERED marker".to_string());
    }

    let timer_events: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::TimerOk { ticks } => Some(*ticks),
            _ => None,
        })
        .collect();
    if timer_events.is_empty() {
        return Err("missing ALPHEX_TIMER_OK marker".to_string());
    }
    let timer_ticks = timer_events[0];
    if timer_ticks < MIN_TIMER_TICKS {
        return Err(format!(
            "invalid ALPHEX_TIMER_OK ticks={timer_ticks}, expected at least {MIN_TIMER_TICKS}"
        ));
    }

    let user_mode_entered = events
        .iter()
        .any(|event| matches!(event, SerialEvent::UserEnter));
    if !user_mode_entered {
        return Err("missing ALPHEX_USER_ENTER marker".to_string());
    }
    let user_mode_payload = events
        .iter()
        .any(|event| matches!(event, SerialEvent::Payload("ALPHEX_USER_MODE")));
    if !user_mode_payload {
        return Err("missing ALPHEX_USER_MODE payload from ring 3".to_string());
    }
    if !events.iter().any(|event| {
        matches!(
            event,
            SerialEvent::Payload("ALPHEX_USER_LOG ALPHEX_USER_DEBUG")
        )
    }) {
        return Err("missing debug_log payload ALPHEX_USER_LOG ALPHEX_USER_DEBUG".to_string());
    }

    // Syscall entry and return counts from the deterministic 56-call trace.
    let syscall_count = events
        .iter()
        .filter(|event| matches!(event, SerialEvent::Syscall { .. }))
        .count();
    if syscall_count != EXPECTED_ABI_SYSCALLS.len() {
        return Err(format!(
            "expected {} ring-3 ABI syscalls, saw {syscall_count}",
            EXPECTED_ABI_SYSCALLS.len()
        ));
    }
    let expected_returns = EXPECTED_ABI_SYSCALLS
        .iter()
        .filter(|entry| entry.2.is_some())
        .count();
    let return_count = events
        .iter()
        .filter(|event| matches!(event, SerialEvent::Return { .. }))
        .count();
    if return_count != expected_returns {
        return Err(format!(
            "expected {expected_returns} syscall return lines, saw {return_count}"
        ));
    }

    // Process and ring-3 exit records.
    let process_exits: Vec<(u64, i64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::ProcessExit { pid, code } => Some((*pid, *code)),
            _ => None,
        })
        .collect();
    if process_exits != vec![(1, 0), (3, 0), (2, 0)] {
        return Err(format!(
            "unexpected process exit sequence: {process_exits:?} (expected [(1, 0), (3, 0), (2, 0)])"
        ));
    }
    let user_exit_count = events
        .iter()
        .filter(|event| matches!(event, SerialEvent::UserExit { .. }))
        .count();
    if user_exit_count != 3 {
        return Err(format!(
            "expected 3 ALPHEX_USER_EXIT records (PID 1, PID 2, PID 3), saw {user_exit_count}"
        ));
    }
    let user_exit_code = 0;

    // Two embedded ELF processes with distinct, aligned, non-zero CR3 values.
    let elf_loads: Vec<(u64, u64, u64, u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::ElfLoad {
                pid,
                entry,
                segments,
                bytes,
                cr3,
            } => Some((*pid, *entry, *segments, *bytes, *cr3)),
            _ => None,
        })
        .collect();
    if elf_loads.is_empty() {
        return Err("missing ALPHEX_ELF_LOAD marker".to_string());
    }
    if elf_loads.len() != 2 {
        return Err(format!(
            "expected 2 ALPHEX_ELF_LOAD lines (PID 2 and PID 3), saw {}",
            elf_loads.len()
        ));
    }
    for (index, &(pid, entry, segments, bytes, cr3)) in elf_loads.iter().enumerate() {
        let expected_pid = if index == 0 { 2 } else { 3 };
        if pid != expected_pid {
            return Err(format!(
                "ELF load pid is {pid}, expected {expected_pid}"
            ));
        }
        if entry != 0x20_0000 {
            return Err(format!(
                "ELF load pid={pid} entry=0x{entry:x}, expected 0x200000"
            ));
        }
        if segments == 0 {
            return Err("ELF load reported zero segments".to_string());
        }
        if segments != 2 {
            return Err(format!(
                "ELF load pid={pid} segments={segments}, expected 2"
            ));
        }
        if bytes == 0 {
            return Err("ELF load reported zero file bytes".to_string());
        }
        if cr3 == 0 {
            return Err(format!("ELF load pid={pid} cr3 must be non-zero"));
        }
        if cr3 % 0x1000 != 0 {
            return Err(format!(
                "ELF load pid={pid} cr3 0x{cr3:x} is not page-aligned"
            ));
        }
    }
    if elf_loads[0].4 == elf_loads[1].4 {
        return Err(format!(
            "ELF processes PID 2 and PID 3 share cr3 0x{:x}",
            elf_loads[0].4
        ));
    }
    let cr3_pid2 = elf_loads[0].4;
    let cr3_pid3 = elf_loads[1].4;

    let wx_events: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::WxPaging { active } => Some(*active),
            _ => None,
        })
        .collect();
    if wx_events.is_empty() {
        return Err("missing ALPHEX_WX_PAGING marker".to_string());
    }
    if let Some(&active) = wx_events.iter().find(|&&active| active != 1) {
        return Err(format!(
            "ALPHEX_WX_PAGING active must be 1, saw {active}"
        ));
    }
    let wx_paging = true;

    let elf_enters: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::ElfEnter { pid } => Some(*pid),
            _ => None,
        })
        .collect();
    if elf_enters.is_empty() {
        return Err("missing ALPHEX_ELF_ENTER pid=2 marker".to_string());
    }
    if elf_enters[0] != 2 {
        return Err(format!(
            "ALPHEX_ELF_ENTER pid is {}, expected 2",
            elf_enters[0]
        ));
    }

    // Kernel stack loads for PID 2 and PID 3.
    let kstack_records: Vec<(u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::KstackLoad { pid, sp0 } => Some((*pid, *sp0)),
            _ => None,
        })
        .collect();
    if kstack_records.is_empty() {
        return Err("missing ALPHEX_KSTACK_LOAD marker".to_string());
    }
    if kstack_records.len() != 2 {
        return Err(format!(
            "expected 2 ALPHEX_KSTACK_LOAD lines (PID 2 and PID 3), saw {}",
            kstack_records.len()
        ));
    }
    for (index, &(pid, sp0)) in kstack_records.iter().enumerate() {
        let expected_pid = if index == 0 { 2 } else { 3 };
        if pid != expected_pid {
            return Err(format!(
                "KSTACK load pid is {pid}, expected {expected_pid}"
            ));
        }
        if sp0 == 0 {
            return Err(format!("KSTACK load pid={pid} sp0 must be non-zero"));
        }
        if sp0 % 16 != 0 {
            return Err(format!(
                "KSTACK load pid={pid} sp0 0x{sp0:x} is not 16-byte aligned"
            ));
        }
    }
    if kstack_records[0].1 == kstack_records[1].1 {
        return Err(format!(
            "KSTACK loads PID 2 and PID 3 share sp0 0x{:x}",
            kstack_records[0].1
        ));
    }
    let sp0_pid2 = kstack_records[0].1;
    let sp0_pid3 = kstack_records[1].1;

    // Policy denial records.
    let policy_deny_records: Vec<(u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::PolicyDeny { pid, nr } => Some((*pid, *nr)),
            _ => None,
        })
        .collect();
    if policy_deny_records != vec![(2, 16)] {
        return Err(format!(
            "unexpected ALPHEX_POLICY_DENY records: {policy_deny_records:?} (expected [(2, 16)])"
        ));
    }

    // Frame reclaim records.
    let frame_reclaim_records: Vec<(u64, u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::FrameReclaim { pid, frames, free } => Some((*pid, *frames, *free)),
            _ => None,
        })
        .collect();
    if frame_reclaim_records != vec![(3, 22, 22), (2, 22, 44)] {
        return Err(format!(
            "unexpected ALPHEX_FRAME_RECLAIM records: {frame_reclaim_records:?} (expected [(3, 22, 22), (2, 22, 44)])"
        ));
    }

    // Wait completion record.
    let wait_ok_records: Vec<(u64, u64, i64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::WaitOk {
                waiter,
                child,
                status,
            } => Some((*waiter, *child, *status)),
            _ => None,
        })
        .collect();
    if wait_ok_records != vec![(2, 3, 0)] {
        return Err(format!(
            "unexpected ALPHEX_WAIT_OK records: {wait_ok_records:?} (expected [(2, 3, 0)])"
        ));
    }

    // M9 IPC and wait-timeout records.
    let ipc_send_records: Vec<(u64, u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::IpcSend { from, to, len } => Some((*from, *to, *len)),
            _ => None,
        })
        .collect();
    if ipc_send_records != vec![(2, 3, 14)] {
        return Err(format!(
            "unexpected ALPHEX_IPC_SEND records: {ipc_send_records:?} (expected [(2, 3, 14)])"
        ));
    }
    let ipc_recv_records: Vec<(u64, u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::IpcRecv { by, from, len } => Some((*by, *from, *len)),
            _ => None,
        })
        .collect();
    if ipc_recv_records != vec![(3, 2, 14)] {
        return Err(format!(
            "unexpected ALPHEX_IPC_RECV records: {ipc_recv_records:?} (expected [(3, 2, 14)])"
        ));
    }
    let wait_timeout_records: Vec<(u64, u64)> = events
        .iter()
        .filter_map(|event| match event {
            SerialEvent::WaitTimeout { waiter, child } => Some((*waiter, *child)),
            _ => None,
        })
        .collect();
    if wait_timeout_records != vec![(2, 3)] {
        return Err(format!(
            "unexpected ALPHEX_WAIT_TIMEOUT records: {wait_timeout_records:?} (expected [(2, 3)])"
        ));
    }

    // Locate the only region where preemption pairs may be interleaved:
    // after the seq 32 policy-denial return (which arms timer preemption)
    // and before the seq 52 blocking wait entry (after which only one
    // process remains runnable).
    let seq32_return_end = events
        .iter()
        .position(|event| matches!(event, SerialEvent::Syscall { seq: 32, .. }))
        .and_then(|idx| {
            events[idx + 1..]
                .iter()
                .position(|event| matches!(event, SerialEvent::Return { seq: 32, .. }))
                .map(|relative| idx + 1 + relative + 1)
        });
    let seq52_start = seq32_return_end.and_then(|start| {
        events[start..]
            .iter()
            .position(|event| matches!(event, SerialEvent::Syscall { seq: 52, .. }))
            .map(|relative| start + relative)
    });
    let preempt_region = match (seq32_return_end, seq52_start) {
        (Some(start), Some(end)) if start <= end => Some((start, end)),
        _ => None,
    };

    for (index, event) in events.iter().enumerate() {
        if matches!(event, SerialEvent::Preempt { .. })
            && !preempt_region.is_some_and(|(start, end)| index >= start && index < end)
        {
            return Err(format!(
                "ALPHEX_PREEMPT pair outside allowed post-seq32/pre-seq52 region at event {}",
                index + 1
            ));
        }
    }

    let mut filtered_events: Vec<SerialEvent> = Vec::with_capacity(events.len());
    let mut preempt_switches = 0u64;
    let mut saw_preempt_2_to_3 = false;
    let mut saw_preempt_3_to_2 = false;
    if let Some((start, end)) = preempt_region {
        filtered_events.extend_from_slice(&events[..start]);
        let mut index = start;
        while index < end {
            match &events[index] {
                SerialEvent::Preempt { from, to } => {
                    let (from, to) = (*from, *to);
                    if !matches!((from, to), (2, 3) | (3, 2)) {
                        return Err(format!(
                            "malformed ALPHEX_PREEMPT pair: from={from} to={to} (expected 2->3 or 3->2)"
                        ));
                    }
                    if index + 1 >= end {
                        return Err(format!(
                            "lone ALPHEX_PREEMPT from={from} to={to} without following ALPHEX_CR3_SWITCH"
                        ));
                    }
                    let (pid, cr3) = match &events[index + 1] {
                        SerialEvent::Cr3Switch { pid, cr3 } => (*pid, *cr3),
                        other => {
                            return Err(format!(
                                "lone ALPHEX_PREEMPT from={from} to={to} without immediately following ALPHEX_CR3_SWITCH (saw {other:?})"
                            ));
                        }
                    };
                    let expected_cr3 = if to == 3 { cr3_pid3 } else { cr3_pid2 };
                    if pid != to || cr3 != expected_cr3 {
                        return Err(format!(
                            "malformed preemption pair from={from} to={to}: expected ALPHEX_CR3_SWITCH pid={to} cr3=0x{expected_cr3:x}, saw pid={pid} cr3=0x{cr3:x}"
                        ));
                    }
                    preempt_switches += 1;
                    if from == 2 {
                        saw_preempt_2_to_3 = true;
                    } else {
                        saw_preempt_3_to_2 = true;
                    }
                    index += 2;
                }
                other => {
                    filtered_events.push(other.clone());
                    index += 1;
                }
            }
        }
        filtered_events.extend_from_slice(&events[end..]);
    } else {
        filtered_events = events.clone();
    }
    events = filtered_events;

    if preempt_switches < 2 {
        return Err(format!(
            "expected at least 2 ALPHEX_PREEMPT pairs, saw {preempt_switches}"
        ));
    }
    if !(saw_preempt_2_to_3 && saw_preempt_3_to_2) {
        let missing = if saw_preempt_2_to_3 { "3->2" } else { "2->3" };
        return Err(format!(
            "missing ALPHEX_PREEMPT direction {missing} (need both 2->3 and 3->2)"
        ));
    }

    // Build the exact ordered M9 event contract and compare it against the log.
    let mut expected = Vec::new();
    expected.push(SerialEvent::SyscallMsrOk {
        lstar: syscall_msr_lstar,
    });
    expected.push(SerialEvent::Boot {
        magic: MULTIBOOT_BOOT_MAGIC,
        mbi,
    });
    expected.push(SerialEvent::MemoryMap {
        regions: memory_regions,
        usable_kib,
    });
    expected.push(SerialEvent::HeapOk {
        heap_kib,
        reused: heap_reused,
    });
    expected.push(SerialEvent::PolicyOk {
        tasks: 3,
        rules: 36,
        max_user_pages: 512,
    });
    expected.push(SerialEvent::RamfsOk {
        files: 0,
        handles: 0,
    });
    expected.push(SerialEvent::AcpiOk {
        rev: acpi_rev,
        tables: acpi_tables,
        lapic: acpi_lapic,
        cpus: acpi_cpus,
    });
    expected.push(SerialEvent::BreakpointRecovered);
    expected.push(SerialEvent::TimerOk {
        ticks: timer_ticks,
    });
    expected.push(SerialEvent::BootOk);
    expected.push(SerialEvent::UserEnter);
    for &(seq, nr, expected_ret) in EXPECTED_ABI_SYSCALLS {
        expected.push(SerialEvent::Syscall { seq, nr });
        if let Some(payload) = expected_payload(seq) {
            expected.push(SerialEvent::Payload(payload));
        }
        match seq {
            9 => expected.push(SerialEvent::IpcSend {
                from: 2,
                to: 3,
                len: 14,
            }),
            32 => expected.push(SerialEvent::PolicyDeny { pid: 2, nr: 16 }),
            43 => expected.push(SerialEvent::IpcRecv {
                by: 3,
                from: 2,
                len: 14,
            }),
            50 => {
                expected.push(SerialEvent::SchedSwitch {
                    from: 2,
                    to: 3,
                    reason: "wait",
                });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 3,
                    cr3: cr3_pid3,
                });
                expected.push(SerialEvent::SchedSwitch {
                    from: 3,
                    to: 2,
                    reason: "timeout",
                });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 2,
                    cr3: cr3_pid2,
                });
                expected.push(SerialEvent::WaitTimeout {
                    waiter: 2,
                    child: 3,
                });
            }
            52 => {
                expected.push(SerialEvent::SchedSwitch {
                    from: 2,
                    to: 3,
                    reason: "wait",
                });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 3,
                    cr3: cr3_pid3,
                });
            }
            _ => {}
        }
        if seq != 52 {
            if let Some(ret) = expected_ret {
                expected.push(SerialEvent::Return { seq, nr, ret });
            }
        }
        match seq {
            8 => {
                expected.push(SerialEvent::ProcessExit { pid: 1, code: 0 });
                expected.push(SerialEvent::UserExit { code: 0 });
                expected.push(SerialEvent::ElfLoad {
                    pid: 2,
                    entry: elf_loads[0].1,
                    segments: elf_loads[0].2,
                    bytes: elf_loads[0].3,
                    cr3: cr3_pid2,
                });
                expected.push(SerialEvent::ElfLoad {
                    pid: 3,
                    entry: elf_loads[1].1,
                    segments: elf_loads[1].2,
                    bytes: elf_loads[1].3,
                    cr3: cr3_pid3,
                });
                expected.push(SerialEvent::KstackLoad {
                    pid: 2,
                    sp0: sp0_pid2,
                });
                expected.push(SerialEvent::KstackLoad {
                    pid: 3,
                    sp0: sp0_pid3,
                });
                expected.push(SerialEvent::WxPaging { active: 1 });
                expected.push(SerialEvent::ElfEnter { pid: 2 });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 2,
                    cr3: cr3_pid2,
                });
            }
            15 | 19 | 49 => {
                expected.push(SerialEvent::SchedSwitch {
                    from: 2,
                    to: 3,
                    reason: "yield",
                });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 3,
                    cr3: cr3_pid3,
                });
            }
            17 | 21 => {
                expected.push(SerialEvent::SchedSwitch {
                    from: 3,
                    to: 2,
                    reason: "yield",
                });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 2,
                    cr3: cr3_pid2,
                });
            }
            54 => {
                expected.push(SerialEvent::ProcessExit { pid: 3, code: 0 });
                expected.push(SerialEvent::UserExit { code: 0 });
                expected.push(SerialEvent::SchedSwitch {
                    from: 3,
                    to: 2,
                    reason: "exit",
                });
                expected.push(SerialEvent::Cr3Switch {
                    pid: 2,
                    cr3: cr3_pid2,
                });
                expected.push(SerialEvent::FrameReclaim {
                    pid: 3,
                    frames: 22,
                    free: 22,
                });
                expected.push(SerialEvent::WaitOk {
                    waiter: 2,
                    child: 3,
                    status: 0,
                });
                expected.push(SerialEvent::Return {
                    seq: 52,
                    nr: 9,
                    ret: 0,
                });
            }
            56 => {
                expected.push(SerialEvent::ProcessExit { pid: 2, code: 0 });
                expected.push(SerialEvent::UserExit { code: 0 });
                expected.push(SerialEvent::FrameReclaim {
                    pid: 2,
                    frames: 22,
                    free: 44,
                });
                expected.push(SerialEvent::SchedIdle);
            }
            _ => {}
        }
    }

    if events != expected {
        for (index, (saw, want)) in events.iter().zip(expected.iter()).enumerate() {
            if saw != want {
                return Err(format!(
                    "M9 serial trace mismatch at event {}: expected {want:?}, saw {saw:?}",
                    index + 1
                ));
            }
        }
        return Err(format!(
            "M9 serial trace length mismatch: expected {} events, saw {}",
            expected.len(),
            events.len()
        ));
    }

    let sched_switches = events
        .iter()
        .filter(|event| matches!(event, SerialEvent::SchedSwitch { .. }))
        .count() as u64;
    let mut cr3_switches = 0u64;
    let mut after_sched_switch = false;
    for event in &events {
        match event {
            SerialEvent::SchedSwitch { .. } => after_sched_switch = true,
            SerialEvent::Cr3Switch { .. } if after_sched_switch => {
                cr3_switches += 1;
                after_sched_switch = false;
            }
            _ => after_sched_switch = false,
        }
    }
    let non_preempt_cr3_switches = events
        .iter()
        .filter(|event| matches!(event, SerialEvent::Cr3Switch { .. }))
        .count() as u64;
    if non_preempt_cr3_switches != 10 {
        return Err(format!(
            "expected 10 non-preempt CR3 switch lines, saw {non_preempt_cr3_switches}"
        ));
    }
    let elf_payload = events.iter().any(|event| {
        matches!(
            event,
            SerialEvent::Payload(
                "ALPHEX_P2_A"
                    | "ALPHEX_P2_B"
                    | "ALPHEX_P2_C"
                    | "ALPHEX_P2_FS_OK"
                    | "ALPHEX_P2_SPIN"
                    | "ALPHEX_P2_TIMEOUT_OK"
                    | "ALPHEX_P2_WAIT_OK"
                    | "ALPHEX_P3_A"
                    | "ALPHEX_P3_B"
                    | "ALPHEX_P3_C"
                    | "ALPHEX_P3_FS_OK"
                    | "ALPHEX_P3_SPIN"
            )
        )
    });

    Ok(SerialReport {
        reported_magic: magic,
        reported_mbi: mbi,
        boot_ok,
        memory_regions,
        usable_kib,
        heap_kib,
        heap_reused,
        breakpoint_recovered,
        timer_ticks,
        user_mode_entered,
        user_mode_payload,
        user_exit_code,
        abi_syscalls: syscall_count as u64,
        elf_entry: elf_loads[0].1,
        elf_segments: elf_loads[0].2,
        elf_file_bytes: elf_loads[0].3,
        elf_payload,
        process_exits: process_exits.len() as u64,
        elf_processes: elf_loads.len() as u64,
        sched_switches,
        cr3_switches,
        wx_paging,
        policy_denies: policy_deny_records.len() as u64,
        preempt_switches,
        frame_reclaims: frame_reclaim_records.len() as u64,
        wait_ok: wait_ok_records == vec![(2, 3, 0)],
        kstack_loads: kstack_records.len() as u64,
        syscall_msr_lstar,
        acpi_ok: true,
        acpi_tables,
        acpi_cpus,
        ipc_sends: ipc_send_records.len() as u64,
        ipc_recvs: ipc_recv_records.len() as u64,
        wait_timeouts: wait_timeout_records.len() as u64,
    })
}
