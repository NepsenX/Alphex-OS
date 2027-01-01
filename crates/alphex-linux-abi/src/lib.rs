//! # alphex-linux-abi
//!
//! Linux x86-64 syscall translation layer for Alphex OS.
//!
//! This crate translates a raw Linux x86-64 syscall invocation
//! (`RAX` number plus `RDI, RSI, RDX, R10, R8, R9` arguments) into a typed,
//! fully validated [`alphex_abi::Syscall`], so that a Linux binary
//! compatibility runtime can eventually route supported Linux system calls
//! through the native Alphex ABI instead of re-implementing them.
//!
//! ## Design rules
//!
//! - **Fail closed.** An unsupported syscall returns
//!   [`TranslateError::Unsupported`]; unsupported flags, clock ids, access
//!   modes, or malformed paths return [`TranslateError::InvalidArgument`] or
//!   [`TranslateError::Fault`]. Nothing is silently ignored except flags
//!   documented as inert (`O_CLOEXEC`, `O_LARGEFILE`) and the `open` mode
//!   argument, which native ABI version 1 does not carry.
//! - **Every translation is re-validated by `alphex-abi`.** The translator
//!   constructs a candidate [`Syscall`], encodes it, and decodes it through
//!   [`alphex_abi::Syscall::decode`], so the returned value is guaranteed to
//!   satisfy the same bounds, reserved-argument, flag, and canonical-pointer
//!   checks as a native syscall. Actual page mapping and permissions are
//!   still validated later by `Syscall::validate_memory` in the kernel.
//! - **Paths are read through [`UserMemoryReader`].** Linux passes
//!   NUL-terminated path pointers; the translator scans a bounded copy
//!   (at most [`alphex_abi::MAX_PATH_LEN`] bytes) to derive the explicit
//!   path length the native `open` syscall expects. `open`/`openat` are only
//!   translated for `AT_FDCWD` (or relative paths, which are resolved
//!   against the caller's current directory by the runtime).
//! - **Error codes match Linux `errno` values** (`alphex-abi` uses the same
//!   numeric codes), so a native [`alphex_abi::SyscallError`] can be returned
//!   to the Linux program unchanged.
//!
//! ## Supported Linux x86-64 syscalls
//!
//! | Linux `RAX` | Name | Native Alphex syscall |
//! |---:|---|---|
//! | 0 | `read` | `read` |
//! | 1 | `write` | `write` |
//! | 2 | `open` | `open` (flags translated, path length scanned) |
//! | 3 | `close` | `close` |
//! | 9 | `mmap` | `mmap` (anonymous only, flags/prot translated) |
//! | 11 | `munmap` | `munmap` |
//! | 24 | `sched_yield` | `yield` |
//! | 39 | `getpid` | `getpid` |
//! | 60 | `exit` | `exit` (low 32 bits) |
//! | 228 | `clock_gettime` | `clock` (16-byte timespec matches) |
//! | 231 | `exit_group` | `exit` (low 32 bits) |
//! | 257 | `openat` | `open` (`AT_FDCWD` only) |
//!
//! `fstat`/`stat` are intentionally not translated because the Linux
//! `struct stat` layout differs from the native 32-byte `stat` record.
//! Common unsupported Linux syscalls are classified with a typed
//! [`UnsupportedReason`] (see [`unsupported_reason`]) so callers receive
//! deterministic diagnostics rather than a generic unknown-syscall error.
//! `gettid` is deliberately not mapped to `GetPid` because Linux thread ids
//! differ from process ids for non-leader threads.
//!
//! ## Honest scope
//!
//! This crate is a pure model layer. It does not access user memory
//! directly, does not switch privilege rings, and is not yet wired into the
//! booted kernel image. The syscall ABI itself is described in
//! `kernel/abi/syscall.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod translate;

#[cfg(test)]
mod tests;

pub use translate::{
    linux_syscall_name, translate, translate_open_flags, unsupported_reason, LinuxSyscallRequest,
    TranslateError, UnsupportedReason, LINUX_AT_FDCWD, LINUX_CLOCK_BOOTTIME,
    LINUX_CLOCK_MONOTONIC, LINUX_CLOCK_REALTIME,
};

use alphex_abi::SyscallError;

/// Supported Linux x86-64 syscall numbers.
pub mod linux_nr {
    /// `read(fd, buf, count)`.
    pub const READ: u64 = 0;
    /// `write(fd, buf, count)`.
    pub const WRITE: u64 = 1;
    /// `open(pathname, flags, mode)`.
    pub const OPEN: u64 = 2;
    /// `close(fd)`.
    pub const CLOSE: u64 = 3;
    /// `mmap(addr, len, prot, flags, fd, offset)`.
    pub const MMAP: u64 = 9;
    /// `munmap(addr, len)`.
    pub const MUNMAP: u64 = 11;
    /// `sched_yield()`.
    pub const SCHED_YIELD: u64 = 24;
    /// `getpid()`.
    pub const GETPID: u64 = 39;
    /// `exit(error_code)`.
    pub const EXIT: u64 = 60;
    /// `clock_gettime(clockid, timespec)`.
    pub const CLOCK_GETTIME: u64 = 228;
    /// `exit_group(error_code)`.
    pub const EXIT_GROUP: u64 = 231;
    /// `openat(dirfd, pathname, flags, mode)`.
    pub const OPENAT: u64 = 257;
}

/// Linux `open`/`openat` flag bits translated by this crate.
pub mod linux_open_flags {
    /// Access mode mask.
    pub const O_ACCMODE: u64 = 0o3;
    /// Read-only access mode.
    pub const O_RDONLY: u64 = 0;
    /// Write-only access mode.
    pub const O_WRONLY: u64 = 0o1;
    /// Read-write access mode.
    pub const O_RDWR: u64 = 0o2;
    /// Create the file if it does not exist.
    pub const O_CREAT: u64 = 0o100;
    /// Exclusive create (not supported by native ABI v1).
    pub const O_EXCL: u64 = 0o200;
    /// No controlling terminal.
    pub const O_NOCTTY: u64 = 0o400;
    /// Truncate to zero length.
    pub const O_TRUNC: u64 = 0o1000;
    /// Append writes at end of file.
    pub const O_APPEND: u64 = 0o2000;
    /// Non-blocking mode.
    pub const O_NONBLOCK: u64 = 0o4000;
    /// Synchronized data writes.
    pub const O_DSYNC: u64 = 0o10000;
    /// Direct I/O.
    pub const O_DIRECT: u64 = 0o40000;
    /// Large file support (inert on x86-64).
    pub const O_LARGEFILE: u64 = 0o100000;
    /// Require a directory.
    pub const O_DIRECTORY: u64 = 0o200000;
    /// Do not follow symlinks.
    pub const O_NOFOLLOW: u64 = 0o400000;
    /// No atime updates.
    pub const O_NOATIME: u64 = 0o1000000;
    /// Set close-on-exec (inert at the ABI boundary; recorded by runtime).
    pub const O_CLOEXEC: u64 = 0o2000000;
    /// Synchronized writes.
    pub const O_SYNC: u64 = 0o4010000;
    /// Obtain a file descriptor for path resolution only.
    pub const O_PATH: u64 = 0o10000000;
    /// Temporary unnamed file.
    pub const O_TMPFILE: u64 = 0o20200000;
}

/// Linux `mmap` protection bits.
pub mod linux_prot {
    /// Pages may be read.
    pub const PROT_READ: u64 = 0x1;
    /// Pages may be written.
    pub const PROT_WRITE: u64 = 0x2;
    /// Pages may be executed.
    pub const PROT_EXEC: u64 = 0x4;
}

/// Linux `mmap` flag bits.
pub mod linux_map_flags {
    /// Shared mapping.
    pub const MAP_SHARED: u64 = 0x01;
    /// Private copy-on-write mapping.
    pub const MAP_PRIVATE: u64 = 0x02;
    /// Map at exactly the requested address.
    pub const MAP_FIXED: u64 = 0x10;
    /// Anonymous mapping.
    pub const MAP_ANONYMOUS: u64 = 0x20;
}

/// Model of readable user memory used to scan NUL-terminated Linux path
/// strings without any `unsafe` code.
///
/// Implementations must return `true` only when all `out.len()` bytes at
/// `addr` are readable user memory and copied into `out`. A kernel or
/// runtime implementation should use a checked, fault-tolerant copy; a
/// host-side test implementation can read from a byte buffer.
pub trait UserMemoryReader {
    /// Copies `out.len()` bytes from `addr` into `out`, returning `false`
    /// when any byte is not readable.
    fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool;
}

/// Converts an Alphex native syscall error into the raw Linux `errno` value
/// suitable for returning in `RAX`.
///
/// Alphex ABI error codes are numerically identical to Linux x86-64 errno
/// values, so this is a checked sign-preserving conversion.
#[must_use]
pub const fn to_linux_errno(error: SyscallError) -> i64 {
    error.code()
}
