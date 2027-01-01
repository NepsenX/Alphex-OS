//! Translation logic from Linux x86-64 syscalls to the Alphex native ABI.

use std::fmt;

use alphex_abi::{
    validate_user_range, AbiError, ClockKind, MapFlags, OpenFlags, Prot, Syscall, MAX_IO_LEN,
    MAX_PATH_LEN, PAGE_SIZE,
};

use crate::{
    linux_map_flags, linux_nr, linux_open_flags, linux_prot, UserMemoryReader,
};

/// Linux `AT_FDCWD` pseudo file descriptor (`-100`).
pub const LINUX_AT_FDCWD: u64 = (-100i64) as u64;

/// Linux `CLOCK_REALTIME` identifier.
pub const LINUX_CLOCK_REALTIME: u64 = 0;
/// Linux `CLOCK_MONOTONIC` identifier.
pub const LINUX_CLOCK_MONOTONIC: u64 = 1;
/// Linux `CLOCK_BOOTTIME` identifier.
pub const LINUX_CLOCK_BOOTTIME: u64 = 7;

/// Raw Linux x86-64 syscall invocation.
///
/// `number` is `RAX`; `args` is `[RDI, RSI, RDX, R10, R8, R9]` in argument
/// order (the fourth argument occupies `R10`, matching both the Linux
/// x86-64 and the native Alphex register convention).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LinuxSyscallRequest {
    /// Linux syscall number (`RAX`).
    pub number: u64,
    /// Six register arguments (`RDI, RSI, RDX, R10, R8, R9`).
    pub args: [u64; 6],
}

impl LinuxSyscallRequest {
    /// Builds a raw Linux syscall request.
    #[must_use]
    pub const fn new(number: u64, args: [u64; 6]) -> Self {
        Self { number, args }
    }
}

/// Typed reason a Linux x86-64 syscall is not translated by this crate.
///
/// A known Linux syscall always receives an explicit category so a runtime
/// can distinguish "valid Linux call with no native ABI v1 equivalent" from
/// an unknown or misspelled syscall number, without parsing strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsupportedReason {
    /// The number is not present in the supported or classified Linux
    /// x86-64 syscall table.
    UnknownSyscall,
    /// The syscall is a valid Linux call, but native ABI version 1 has no
    /// equivalent operation.
    NoNativeEquivalent,
    /// The Linux result structure layout differs from the native ABI v1
    /// record (`stat`, `fstat`, `lstat`, `newfstatat`, `statx`).
    StructLayoutMismatch,
    /// The memory-management operation has no native ABI v1 equivalent.
    MemoryManagement,
    /// The filesystem path, metadata, vector-I/O, or directory operation
    /// has no native ABI v1 equivalent.
    FilesystemOperation,
    /// The file-descriptor table operation has no native ABI v1 equivalent.
    DescriptorControl,
    /// The process, thread, identity, or execution-control operation has no
    /// native ABI v1 equivalent.
    ProcessControl,
    /// The signal-handling operation is not available in native ABI v1.
    SignalHandling,
    /// The clock, timer, or sleep operation cannot be represented with
    /// native ABI v1 clock semantics.
    TimeOperation,
    /// The blocking wait or event-notification operation is not representable
    /// in native ABI v1 (the native `Wait` syscall does not expose Linux
    /// wait-status, options, or `rusage` semantics).
    WaitOperation,
    /// The networking operation is not available in native ABI v1.
    Networking,
    /// The synchronization primitive is not available in native ABI v1.
    Synchronization,
    /// The kernel, device, or process-introspection operation is not
    /// available in native ABI v1.
    KernelControl,
    /// The randomness source is not available in native ABI v1.
    Randomness,
}

impl UnsupportedReason {
    /// Stable human-readable description used in diagnostics.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::UnknownSyscall => "not a recognized Linux x86-64 syscall",
            Self::NoNativeEquivalent => "no native ABI v1 equivalent",
            Self::StructLayoutMismatch => "Linux structure layout differs from native ABI v1",
            Self::MemoryManagement => "memory-management operation has no native ABI v1 equivalent",
            Self::FilesystemOperation => {
                "filesystem operation has no native ABI v1 equivalent"
            }
            Self::DescriptorControl => {
                "file-descriptor operation has no native ABI v1 equivalent"
            }
            Self::ProcessControl => {
                "process, thread, or execution control has no native ABI v1 equivalent"
            }
            Self::SignalHandling => "signal handling is not available in native ABI v1",
            Self::TimeOperation => {
                "clock, timer, or sleep operation is not representable in native ABI v1"
            }
            Self::WaitOperation => {
                "wait or event notification semantics are not representable in native ABI v1"
            }
            Self::Networking => "networking is not available in native ABI v1",
            Self::Synchronization => {
                "synchronization primitive is not available in native ABI v1"
            }
            Self::KernelControl => {
                "kernel, device, or process control is not available in native ABI v1"
            }
            Self::Randomness => "randomness source is not available in native ABI v1",
        }
    }
}

impl fmt::Display for UnsupportedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.description())
    }
}

/// Error returned when a Linux syscall cannot be translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslateError {
    /// The Linux syscall number has no native translation.
    Unsupported {
        /// Raw Linux syscall number.
        number: u64,
        /// Human-readable Linux syscall name, or `"unknown"`.
        name: &'static str,
        /// Typed reason the syscall is not translated.
        reason: UnsupportedReason,
    },
    /// One of the syscall's arguments is malformed or uses an unsupported
    /// option.
    InvalidArgument {
        /// Linux syscall name.
        syscall: &'static str,
        /// Why the argument was rejected.
        reason: &'static str,
    },
    /// A user pointer could not be read while scanning a path argument.
    Fault {
        /// Linux syscall name.
        syscall: &'static str,
        /// Why the pointer could not be read.
        reason: &'static str,
    },
}

impl fmt::Display for TranslateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported {
                number,
                name,
                reason,
            } => {
                write!(f, "unsupported Linux syscall {number} ({name}): {reason}")
            }
            Self::InvalidArgument { syscall, reason } => {
                write!(f, "invalid argument to Linux {syscall}: {reason}")
            }
            Self::Fault { syscall, reason } => {
                write!(f, "fault reading argument of Linux {syscall}: {reason}")
            }
        }
    }
}

impl std::error::Error for TranslateError {}

/// Returns `(name, unsupported_reason)` for a Linux x86-64 syscall number.
///
/// Translated syscalls have a name and `None`; classified unsupported
/// syscalls have a name and `Some(reason)`; every other number returns
/// `("unknown", None)`. Duplicate entries are rejected by the compiler as
/// unreachable patterns.
fn syscall_info(number: u64) -> (&'static str, Option<UnsupportedReason>) {
    use UnsupportedReason as R;
    match number {
        // Translated syscalls.
        0 => ("read", None),
        1 => ("write", None),
        2 => ("open", None),
        3 => ("close", None),
        9 => ("mmap", None),
        11 => ("munmap", None),
        24 => ("sched_yield", None),
        39 => ("getpid", None),
        60 => ("exit", None),
        228 => ("clock_gettime", None),
        231 => ("exit_group", None),
        257 => ("openat", None),

        // Stat family: Linux struct layout differs from native ABI v1.
        4 => ("stat", Some(R::StructLayoutMismatch)),
        5 => ("fstat", Some(R::StructLayoutMismatch)),
        6 => ("lstat", Some(R::StructLayoutMismatch)),
        262 => ("newfstatat", Some(R::StructLayoutMismatch)),
        332 => ("statx", Some(R::StructLayoutMismatch)),

        // Memory management.
        10 => ("mprotect", Some(R::MemoryManagement)),
        12 => ("brk", Some(R::MemoryManagement)),
        25 => ("mremap", Some(R::MemoryManagement)),
        26 => ("msync", Some(R::MemoryManagement)),
        27 => ("mincore", Some(R::MemoryManagement)),
        28 => ("madvise", Some(R::MemoryManagement)),
        149 => ("mlock", Some(R::MemoryManagement)),
        150 => ("munlock", Some(R::MemoryManagement)),
        151 => ("mlockall", Some(R::MemoryManagement)),
        152 => ("munlockall", Some(R::MemoryManagement)),
        216 => ("remap_file_pages", Some(R::MemoryManagement)),
        221 => ("fadvise64", Some(R::MemoryManagement)),
        323 => ("userfaultfd", Some(R::MemoryManagement)),
        325 => ("mlock2", Some(R::MemoryManagement)),
        329 => ("pkey_mprotect", Some(R::MemoryManagement)),
        330 => ("pkey_alloc", Some(R::MemoryManagement)),
        331 => ("pkey_free", Some(R::MemoryManagement)),
        440 => ("process_madvise", Some(R::MemoryManagement)),

        // Filesystem operations.
        8 => ("lseek", Some(R::FilesystemOperation)),
        17 => ("pread64", Some(R::FilesystemOperation)),
        18 => ("pwrite64", Some(R::FilesystemOperation)),
        19 => ("readv", Some(R::FilesystemOperation)),
        20 => ("writev", Some(R::FilesystemOperation)),
        21 => ("access", Some(R::FilesystemOperation)),
        40 => ("sendfile", Some(R::FilesystemOperation)),
        73 => ("flock", Some(R::FilesystemOperation)),
        74 => ("fsync", Some(R::FilesystemOperation)),
        75 => ("fdatasync", Some(R::FilesystemOperation)),
        76 => ("truncate", Some(R::FilesystemOperation)),
        77 => ("ftruncate", Some(R::FilesystemOperation)),
        78 => ("getdents", Some(R::FilesystemOperation)),
        79 => ("getcwd", Some(R::FilesystemOperation)),
        80 => ("chdir", Some(R::FilesystemOperation)),
        81 => ("fchdir", Some(R::FilesystemOperation)),
        82 => ("rename", Some(R::FilesystemOperation)),
        83 => ("mkdir", Some(R::FilesystemOperation)),
        84 => ("rmdir", Some(R::FilesystemOperation)),
        85 => ("creat", Some(R::FilesystemOperation)),
        86 => ("link", Some(R::FilesystemOperation)),
        87 => ("unlink", Some(R::FilesystemOperation)),
        88 => ("symlink", Some(R::FilesystemOperation)),
        89 => ("readlink", Some(R::FilesystemOperation)),
        90 => ("chmod", Some(R::FilesystemOperation)),
        91 => ("fchmod", Some(R::FilesystemOperation)),
        92 => ("chown", Some(R::FilesystemOperation)),
        93 => ("fchown", Some(R::FilesystemOperation)),
        94 => ("lchown", Some(R::FilesystemOperation)),
        95 => ("umask", Some(R::FilesystemOperation)),
        133 => ("mknod", Some(R::FilesystemOperation)),
        137 => ("statfs", Some(R::FilesystemOperation)),
        138 => ("fstatfs", Some(R::FilesystemOperation)),
        162 => ("sync", Some(R::FilesystemOperation)),
        188 => ("setxattr", Some(R::FilesystemOperation)),
        189 => ("lsetxattr", Some(R::FilesystemOperation)),
        190 => ("fsetxattr", Some(R::FilesystemOperation)),
        191 => ("getxattr", Some(R::FilesystemOperation)),
        192 => ("lgetxattr", Some(R::FilesystemOperation)),
        193 => ("fgetxattr", Some(R::FilesystemOperation)),
        194 => ("listxattr", Some(R::FilesystemOperation)),
        195 => ("llistxattr", Some(R::FilesystemOperation)),
        196 => ("flistxattr", Some(R::FilesystemOperation)),
        197 => ("removexattr", Some(R::FilesystemOperation)),
        198 => ("lremovexattr", Some(R::FilesystemOperation)),
        199 => ("fremovexattr", Some(R::FilesystemOperation)),
        217 => ("getdents64", Some(R::FilesystemOperation)),
        235 => ("utimes", Some(R::FilesystemOperation)),
        258 => ("mkdirat", Some(R::FilesystemOperation)),
        259 => ("mknodat", Some(R::FilesystemOperation)),
        260 => ("fchownat", Some(R::FilesystemOperation)),
        261 => ("futimesat", Some(R::FilesystemOperation)),
        263 => ("unlinkat", Some(R::FilesystemOperation)),
        264 => ("renameat", Some(R::FilesystemOperation)),
        265 => ("linkat", Some(R::FilesystemOperation)),
        266 => ("symlinkat", Some(R::FilesystemOperation)),
        267 => ("readlinkat", Some(R::FilesystemOperation)),
        268 => ("fchmodat", Some(R::FilesystemOperation)),
        269 => ("faccessat", Some(R::FilesystemOperation)),
        275 => ("splice", Some(R::FilesystemOperation)),
        276 => ("tee", Some(R::FilesystemOperation)),
        277 => ("sync_file_range", Some(R::FilesystemOperation)),
        278 => ("vmsplice", Some(R::FilesystemOperation)),
        280 => ("utimensat", Some(R::FilesystemOperation)),
        285 => ("fallocate", Some(R::FilesystemOperation)),
        295 => ("preadv", Some(R::FilesystemOperation)),
        296 => ("pwritev", Some(R::FilesystemOperation)),
        303 => ("name_to_handle_at", Some(R::FilesystemOperation)),
        304 => ("open_by_handle_at", Some(R::FilesystemOperation)),
        306 => ("syncfs", Some(R::FilesystemOperation)),
        316 => ("renameat2", Some(R::FilesystemOperation)),
        326 => ("copy_file_range", Some(R::FilesystemOperation)),
        327 => ("preadv2", Some(R::FilesystemOperation)),
        328 => ("pwritev2", Some(R::FilesystemOperation)),
        437 => ("openat2", Some(R::FilesystemOperation)),
        439 => ("faccessat2", Some(R::FilesystemOperation)),

        // File-descriptor table operations.
        22 => ("pipe", Some(R::DescriptorControl)),
        32 => ("dup", Some(R::DescriptorControl)),
        33 => ("dup2", Some(R::DescriptorControl)),
        72 => ("fcntl", Some(R::DescriptorControl)),
        292 => ("dup3", Some(R::DescriptorControl)),
        293 => ("pipe2", Some(R::DescriptorControl)),
        319 => ("memfd_create", Some(R::DescriptorControl)),
        436 => ("close_range", Some(R::DescriptorControl)),

        // Process, thread, identity, and execution control.
        56 => ("clone", Some(R::ProcessControl)),
        57 => ("fork", Some(R::ProcessControl)),
        58 => ("vfork", Some(R::ProcessControl)),
        59 => ("execve", Some(R::ProcessControl)),
        97 => ("getrlimit", Some(R::ProcessControl)),
        98 => ("getrusage", Some(R::ProcessControl)),
        102 => ("getuid", Some(R::ProcessControl)),
        104 => ("getgid", Some(R::ProcessControl)),
        107 => ("geteuid", Some(R::ProcessControl)),
        108 => ("getegid", Some(R::ProcessControl)),
        110 => ("getppid", Some(R::ProcessControl)),
        111 => ("getpgrp", Some(R::ProcessControl)),
        112 => ("setsid", Some(R::ProcessControl)),
        115 => ("getgroups", Some(R::ProcessControl)),
        116 => ("setgroups", Some(R::ProcessControl)),
        121 => ("getpgid", Some(R::ProcessControl)),
        124 => ("getsid", Some(R::ProcessControl)),
        142 => ("sched_setparam", Some(R::ProcessControl)),
        143 => ("sched_getparam", Some(R::ProcessControl)),
        144 => ("sched_setscheduler", Some(R::ProcessControl)),
        145 => ("sched_getscheduler", Some(R::ProcessControl)),
        160 => ("setrlimit", Some(R::ProcessControl)),
        186 => ("gettid", Some(R::ProcessControl)),
        203 => ("sched_setaffinity", Some(R::ProcessControl)),
        204 => ("sched_getaffinity", Some(R::ProcessControl)),
        218 => ("set_tid_address", Some(R::ProcessControl)),
        272 => ("unshare", Some(R::ProcessControl)),
        302 => ("prlimit64", Some(R::ProcessControl)),
        308 => ("setns", Some(R::ProcessControl)),
        322 => ("execveat", Some(R::ProcessControl)),
        435 => ("clone3", Some(R::ProcessControl)),

        // Signals.
        13 => ("rt_sigaction", Some(R::SignalHandling)),
        14 => ("rt_sigprocmask", Some(R::SignalHandling)),
        15 => ("rt_sigreturn", Some(R::SignalHandling)),
        34 => ("pause", Some(R::SignalHandling)),
        62 => ("kill", Some(R::SignalHandling)),
        127 => ("rt_sigpending", Some(R::SignalHandling)),
        128 => ("rt_sigtimedwait", Some(R::SignalHandling)),
        129 => ("rt_sigqueueinfo", Some(R::SignalHandling)),
        130 => ("rt_sigsuspend", Some(R::SignalHandling)),
        131 => ("sigaltstack", Some(R::SignalHandling)),
        200 => ("tkill", Some(R::SignalHandling)),
        234 => ("tgkill", Some(R::SignalHandling)),
        282 => ("signalfd", Some(R::SignalHandling)),
        289 => ("signalfd4", Some(R::SignalHandling)),
        297 => ("rt_tgsigqueueinfo", Some(R::SignalHandling)),
        424 => ("pidfd_send_signal", Some(R::SignalHandling)),

        // Time, timers, and sleeps.
        35 => ("nanosleep", Some(R::TimeOperation)),
        96 => ("gettimeofday", Some(R::TimeOperation)),
        100 => ("times", Some(R::TimeOperation)),
        164 => ("settimeofday", Some(R::TimeOperation)),
        201 => ("time", Some(R::TimeOperation)),
        222 => ("timer_create", Some(R::TimeOperation)),
        223 => ("timer_settime", Some(R::TimeOperation)),
        224 => ("timer_gettime", Some(R::TimeOperation)),
        225 => ("timer_getoverrun", Some(R::TimeOperation)),
        226 => ("timer_delete", Some(R::TimeOperation)),
        227 => ("clock_settime", Some(R::TimeOperation)),
        229 => ("clock_getres", Some(R::TimeOperation)),
        230 => ("clock_nanosleep", Some(R::TimeOperation)),
        283 => ("timerfd_create", Some(R::TimeOperation)),
        286 => ("timerfd_settime", Some(R::TimeOperation)),
        287 => ("timerfd_gettime", Some(R::TimeOperation)),
        305 => ("clock_adjtime", Some(R::TimeOperation)),

        // Blocking waits and event notification.
        7 => ("poll", Some(R::WaitOperation)),
        23 => ("select", Some(R::WaitOperation)),
        61 => ("wait4", Some(R::WaitOperation)),
        213 => ("epoll_create", Some(R::WaitOperation)),
        232 => ("epoll_wait", Some(R::WaitOperation)),
        233 => ("epoll_ctl", Some(R::WaitOperation)),
        247 => ("waitid", Some(R::WaitOperation)),
        270 => ("pselect6", Some(R::WaitOperation)),
        271 => ("ppoll", Some(R::WaitOperation)),
        281 => ("epoll_pwait", Some(R::WaitOperation)),
        291 => ("epoll_create1", Some(R::WaitOperation)),
        441 => ("epoll_pwait2", Some(R::WaitOperation)),

        // Networking.
        41 => ("socket", Some(R::Networking)),
        42 => ("connect", Some(R::Networking)),
        43 => ("accept", Some(R::Networking)),
        44 => ("sendto", Some(R::Networking)),
        45 => ("recvfrom", Some(R::Networking)),
        46 => ("sendmsg", Some(R::Networking)),
        47 => ("recvmsg", Some(R::Networking)),
        48 => ("shutdown", Some(R::Networking)),
        49 => ("bind", Some(R::Networking)),
        50 => ("listen", Some(R::Networking)),
        51 => ("getsockname", Some(R::Networking)),
        52 => ("getpeername", Some(R::Networking)),
        53 => ("socketpair", Some(R::Networking)),
        54 => ("setsockopt", Some(R::Networking)),
        55 => ("getsockopt", Some(R::Networking)),
        288 => ("accept4", Some(R::Networking)),
        299 => ("recvmmsg", Some(R::Networking)),
        307 => ("sendmmsg", Some(R::Networking)),

        // Synchronization primitives and event counters.
        202 => ("futex", Some(R::Synchronization)),
        273 => ("set_robust_list", Some(R::Synchronization)),
        274 => ("get_robust_list", Some(R::Synchronization)),
        284 => ("eventfd", Some(R::Synchronization)),
        290 => ("eventfd2", Some(R::Synchronization)),
        324 => ("membarrier", Some(R::Synchronization)),
        334 => ("rseq", Some(R::Synchronization)),
        449 => ("futex_waitv", Some(R::Synchronization)),

        // Kernel, device, and process introspection control.
        16 => ("ioctl", Some(R::KernelControl)),
        63 => ("uname", Some(R::KernelControl)),
        99 => ("sysinfo", Some(R::KernelControl)),
        101 => ("ptrace", Some(R::KernelControl)),
        103 => ("syslog", Some(R::KernelControl)),
        135 => ("personality", Some(R::KernelControl)),
        157 => ("prctl", Some(R::KernelControl)),
        158 => ("arch_prctl", Some(R::KernelControl)),
        169 => ("reboot", Some(R::KernelControl)),
        172 => ("iopl", Some(R::KernelControl)),
        173 => ("ioperm", Some(R::KernelControl)),
        298 => ("perf_event_open", Some(R::KernelControl)),
        317 => ("seccomp", Some(R::KernelControl)),
        321 => ("bpf", Some(R::KernelControl)),

        // Randomness.
        318 => ("getrandom", Some(R::Randomness)),

        // Valid Linux syscalls without a dedicated category above.
        206 => ("io_setup", Some(R::NoNativeEquivalent)),
        207 => ("io_destroy", Some(R::NoNativeEquivalent)),
        208 => ("io_getevents", Some(R::NoNativeEquivalent)),
        209 => ("io_submit", Some(R::NoNativeEquivalent)),
        210 => ("io_cancel", Some(R::NoNativeEquivalent)),
        219 => ("restart_syscall", Some(R::NoNativeEquivalent)),
        310 => ("process_vm_readv", Some(R::NoNativeEquivalent)),
        311 => ("process_vm_writev", Some(R::NoNativeEquivalent)),
        312 => ("kcmp", Some(R::NoNativeEquivalent)),
        425 => ("io_uring_setup", Some(R::NoNativeEquivalent)),
        426 => ("io_uring_enter", Some(R::NoNativeEquivalent)),
        427 => ("io_uring_register", Some(R::NoNativeEquivalent)),

        _ => ("unknown", None),
    }
}

/// Returns a human-readable name for a Linux x86-64 syscall number.
///
/// The table covers every translated syscall and a set of commonly seen
/// classified unsupported syscalls (for diagnostics); all other numbers
/// return `"unknown"`.
#[must_use]
pub fn linux_syscall_name(number: u64) -> &'static str {
    syscall_info(number).0
}

/// Returns the typed classification reason for a syscall number that is
/// recognized as valid Linux but explicitly unsupported.
///
/// Translated syscalls and numbers outside the table return `None`.
#[must_use]
pub fn unsupported_reason(number: u64) -> Option<UnsupportedReason> {
    syscall_info(number).1
}

fn invalid(syscall: &'static str, reason: &'static str) -> TranslateError {
    TranslateError::InvalidArgument { syscall, reason }
}

fn fault(syscall: &'static str, reason: &'static str) -> TranslateError {
    TranslateError::Fault { syscall, reason }
}

fn non_negative_fd(raw: u64, syscall: &'static str) -> Result<u32, TranslateError> {
    if (raw as i64) < 0 {
        return Err(invalid(syscall, "negative file descriptor"));
    }
    u32::try_from(raw).map_err(|_| invalid(syscall, "file descriptor out of range"))
}

fn check_io_len(len: u64, syscall: &'static str) -> Result<(), TranslateError> {
    if len > MAX_IO_LEN {
        Err(invalid(syscall, "IO length exceeds MAX_IO_LEN"))
    } else {
        Ok(())
    }
}

/// Translates Linux `open`/`openat` flags (and `mode`) into native
/// [`OpenFlags`].
///
/// Translates the access mode (`O_RDONLY`, `O_WRONLY`, `O_RDWR`), `O_CREAT`,
/// `O_TRUNC`, `O_APPEND`, and `O_DIRECTORY`. `O_CLOEXEC` and `O_LARGEFILE`
/// are accepted and ignored at the ABI boundary (close-on-exec is a
/// descriptor property recorded by the runtime; `O_LARGEFILE` is inert on
/// x86-64). Every other flag bit, including `O_EXCL`, `O_NONBLOCK`,
/// `O_NOFOLLOW`, `O_DIRECT`, `O_SYNC`, `O_PATH`, and `O_TMPFILE`, is rejected
/// with [`TranslateError::InvalidArgument`] because native ABI version 1 has
/// no corresponding behavior.
///
/// `mode` is validated only when `O_CREAT` is set: bits outside `0o7777`
/// are rejected. Native ABI version 1 `open` carries no file mode, so an
/// accepted creation mode is not forwarded; the kernel applies its default
/// service file mode. Documented honestly as an ABI v1 limitation.
pub fn translate_open_flags(raw_flags: u64, mode: u64) -> Result<OpenFlags, TranslateError> {
    translate_open_flags_for("open", raw_flags, mode)
}

fn translate_open_flags_for(
    syscall: &'static str,
    raw_flags: u64,
    mode: u64,
) -> Result<OpenFlags, TranslateError> {
    let accepted = linux_open_flags::O_ACCMODE
        | linux_open_flags::O_CREAT
        | linux_open_flags::O_TRUNC
        | linux_open_flags::O_APPEND
        | linux_open_flags::O_DIRECTORY
        | linux_open_flags::O_LARGEFILE
        | linux_open_flags::O_CLOEXEC;
    if raw_flags & !accepted != 0 {
        return Err(invalid(syscall, "unsupported open flags"));
    }
    if raw_flags & linux_open_flags::O_CREAT != 0 && mode & !0o7777 != 0 {
        return Err(invalid(syscall, "invalid file mode bits"));
    }
    let mut bits = match raw_flags & linux_open_flags::O_ACCMODE {
        linux_open_flags::O_RDONLY => OpenFlags::READ.bits(),
        linux_open_flags::O_WRONLY => OpenFlags::WRITE.bits(),
        linux_open_flags::O_RDWR => OpenFlags::READ.bits() | OpenFlags::WRITE.bits(),
        _ => return Err(invalid(syscall, "invalid open access mode")),
    };
    if raw_flags & linux_open_flags::O_CREAT != 0 {
        bits |= OpenFlags::CREATE.bits();
    }
    if raw_flags & linux_open_flags::O_TRUNC != 0 {
        bits |= OpenFlags::TRUNCATE.bits();
    }
    if raw_flags & linux_open_flags::O_APPEND != 0 {
        bits |= OpenFlags::APPEND.bits();
    }
    if raw_flags & linux_open_flags::O_DIRECTORY != 0 {
        bits |= OpenFlags::DIRECTORY.bits();
    }
    OpenFlags::from_bits(u64::from(bits))
        .ok_or(invalid(syscall, "translated open flags are not representable"))
}

/// Scans a NUL-terminated Linux path string and returns its length in bytes,
/// excluding the NUL terminator.
fn scan_path_length(
    memory: &dyn UserMemoryReader,
    path_ptr: u64,
    syscall: &'static str,
) -> Result<usize, TranslateError> {
    validate_user_range(path_ptr, 1)
        .map_err(|_| fault(syscall, "path pointer is not a valid user address"))?;
    let max_len = MAX_PATH_LEN as usize;
    let mut len = 0usize;
    loop {
        let addr = path_ptr
            .checked_add(len as u64)
            .ok_or_else(|| fault(syscall, "path pointer overflows"))?;
        if validate_user_range(addr, 1).is_err() {
            return Err(fault(syscall, "path crosses the user address limit"));
        }
        let mut byte = [0u8; 1];
        if !memory.read_bytes(addr, &mut byte) {
            return Err(fault(syscall, "path string is not readable"));
        }
        if byte[0] == 0 {
            if len == 0 {
                return Err(invalid(syscall, "path must not be empty"));
            }
            return Ok(len);
        }
        if len == max_len {
            return Err(invalid(syscall, "path exceeds MAX_PATH_LEN"));
        }
        len += 1;
    }
}

fn translate_open(
    flags_raw: u64,
    mode: u64,
    path_ptr: u64,
    memory: &dyn UserMemoryReader,
    syscall: &'static str,
) -> Result<Syscall, TranslateError> {
    let flags = translate_open_flags_for(syscall, flags_raw, mode)?;
    let path_len = scan_path_length(memory, path_ptr, syscall)?;
    Ok(Syscall::Open {
        path_ptr,
        path_len: path_len as u64,
        flags,
    })
}

fn translate_mmap(args: &[u64; 6]) -> Result<Syscall, TranslateError> {
    const SYSCALL: &str = "mmap";
    const ACCEPTED_MAP_FLAGS: u64 = linux_map_flags::MAP_SHARED
        | linux_map_flags::MAP_PRIVATE
        | linux_map_flags::MAP_FIXED
        | linux_map_flags::MAP_ANONYMOUS;
    const ACCEPTED_PROT: u64 = linux_prot::PROT_READ | linux_prot::PROT_WRITE | linux_prot::PROT_EXEC;

    let raw_addr = args[0];
    let len = args[1];
    let prot_raw = args[2];
    let flags_raw = args[3];
    let offset = args[5];

    if prot_raw & !ACCEPTED_PROT != 0 {
        return Err(invalid(SYSCALL, "unsupported mmap protection bits"));
    }
    if flags_raw & !ACCEPTED_MAP_FLAGS != 0 {
        return Err(invalid(SYSCALL, "unsupported mmap flags"));
    }
    if flags_raw & linux_map_flags::MAP_ANONYMOUS == 0 {
        return Err(invalid(SYSCALL, "file-backed mmap is not supported"));
    }
    if offset != 0 {
        return Err(invalid(SYSCALL, "anonymous mmap requires offset 0"));
    }
    let is_fixed = flags_raw & linux_map_flags::MAP_FIXED != 0;
    let addr_hint = if is_fixed {
        if raw_addr % PAGE_SIZE != 0 {
            return Err(invalid(SYSCALL, "fixed mmap address must be page-aligned"));
        }
        raw_addr
    } else if raw_addr == 0 {
        0
    } else {
        // Linux rounds a non-fixed hint down to a page boundary (and the
        // kernel may ignore the hint entirely).
        raw_addr & !(PAGE_SIZE - 1)
    };
    let mut flag_bits = MapFlags::ANONYMOUS.bits();
    if flags_raw & linux_map_flags::MAP_PRIVATE != 0 {
        flag_bits |= MapFlags::PRIVATE.bits();
    }
    if flags_raw & linux_map_flags::MAP_SHARED != 0 {
        flag_bits |= MapFlags::SHARED.bits();
    }
    if is_fixed {
        flag_bits |= MapFlags::FIXED.bits();
    }
    let flags = MapFlags::from_bits(u64::from(flag_bits))
        .ok_or(invalid(SYSCALL, "translated mmap flags are not representable"))?;
    let prot = Prot::from_bits(prot_raw)
        .ok_or(invalid(SYSCALL, "unsupported mmap protection bits"))?;
    Ok(Syscall::Mmap {
        addr_hint,
        len,
        prot,
        flags,
    })
}

fn abi_reason(error: &AbiError) -> &'static str {
    match error {
        AbiError::UnknownSyscall(_) => "unknown native syscall",
        AbiError::InvalidArgument(reason) | AbiError::Fault(reason) => reason,
        AbiError::Truncated { .. } => "invalid encoded syscall length",
        AbiError::ValueOutOfRange(_) => "translated value out of range",
        AbiError::InvalidErrorCode(_) => "invalid error code",
    }
}

/// Translates one raw Linux x86-64 syscall into a validated native Alphex
/// syscall.
///
/// The returned [`Syscall`] is re-validated through the native ABI decoder,
/// so it is safe to feed into [`alphex_abi::Syscall::encode_request`] and
/// later into `validate_memory` in the kernel. Memory-backed arguments are
/// only inspected for `open`/`openat` path strings; buffer mappings and
/// permissions are checked by the kernel per syscall.
///
/// # Errors
///
/// - [`TranslateError::Unsupported`] when the Linux syscall has no native
///   translation.
/// - [`TranslateError::InvalidArgument`] when an argument is malformed,
///   out of bounds, or uses an unsupported option.
/// - [`TranslateError::Fault`] when a path string cannot be read from user
///   memory (unmapped, beyond the user limit, or missing a NUL terminator).
pub fn translate(
    request: &LinuxSyscallRequest,
    memory: &dyn UserMemoryReader,
) -> Result<Syscall, TranslateError> {
    let number = request.number;
    let name = linux_syscall_name(number);
    let args = &request.args;
    let candidate = match number {
        linux_nr::READ => {
            let fd = non_negative_fd(args[0], name)?;
            check_io_len(args[2], name)?;
            Syscall::Read {
                fd,
                ptr: args[1],
                len: args[2],
            }
        }
        linux_nr::WRITE => {
            let fd = non_negative_fd(args[0], name)?;
            check_io_len(args[2], name)?;
            Syscall::Write {
                fd,
                ptr: args[1],
                len: args[2],
            }
        }
        linux_nr::OPEN => translate_open(args[1], args[2], args[0], memory, name)?,
        linux_nr::OPENAT => {
            let dirfd = args[0] as i32;
            if dirfd != -100 {
                return Err(invalid(name, "openat requires AT_FDCWD"));
            }
            translate_open(args[2], args[3], args[1], memory, name)?
        }
        linux_nr::CLOSE => {
            let fd = non_negative_fd(args[0], name)?;
            Syscall::Close { fd }
        }
        linux_nr::MMAP => translate_mmap(args)?,
        linux_nr::MUNMAP => Syscall::Munmap {
            addr: args[0],
            len: args[1],
        },
        linux_nr::SCHED_YIELD => Syscall::Yield,
        linux_nr::GETPID => Syscall::GetPid,
        linux_nr::EXIT | linux_nr::EXIT_GROUP => Syscall::Exit {
            // Linux reads the exit status from the low 32 bits (`int`).
            code: args[0] as u32 as i32,
        },
        linux_nr::CLOCK_GETTIME => {
            let kind = match args[0] as u32 {
                id if id == LINUX_CLOCK_REALTIME as u32 => ClockKind::Realtime,
                id if id == LINUX_CLOCK_MONOTONIC as u32 => ClockKind::Monotonic,
                id if id == LINUX_CLOCK_BOOTTIME as u32 => ClockKind::Boottime,
                _ => return Err(invalid(name, "unsupported clock id")),
            };
            Syscall::Clock {
                kind,
                out_ptr: args[1],
            }
        }
        _ => {
            let reason = unsupported_reason(number).unwrap_or(UnsupportedReason::UnknownSyscall);
            return Err(TranslateError::Unsupported {
                number,
                name,
                reason,
            });
        }
    };

    // Re-validate through the native ABI so translation can never mint a
    // syscall that the native decoder would reject.
    let encoded = candidate.encode_request();
    match Syscall::decode(&encoded) {
        Ok(decoded) => Ok(decoded),
        Err(error) => Err(invalid(name, abi_reason(&error))),
    }
}
