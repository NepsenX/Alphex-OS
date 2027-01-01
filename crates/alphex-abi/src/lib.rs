//! # alphex-abi
//!
//! Versioned native syscall ABI for Alphex OS (ABI version 1).
//!
//! This crate is a pure, `#![forbid(unsafe_code)]` definition and validation
//! layer shared by the kernel, userland stubs, and host-side tests. It does
//! not perform syscalls or access user memory itself; it defines:
//!
//! - stable syscall numbers ([`SyscallNumber`], [`nr`]);
//! - the six-argument register calling convention ([`SyscallRequest`]);
//! - negative errno-style results ([`SyscallError`], [`SyscallResponse`]);
//! - canonical x86-64 user address-space bounds and checked pointer ranges
//!   ([`validate_user_range`], [`validate_user_pointer`]);
//! - a [`UserMemory`] permission trait used to validate user buffers before
//!   the kernel copies to or from them ([`Syscall::validate_memory`]);
//! - typed decoding of raw register arguments into [`Syscall`] with strict
//!   validation of lengths, flags, reserved arguments, and pointers.
//!
//! ## Register convention (x86-64)
//!
//! | Register | Role |
//! |---|---|
//! | `RAX` | syscall number on entry, signed result on return |
//! | `RDI` | argument 0 |
//! | `RSI` | argument 1 |
//! | `RDX` | argument 2 |
//! | `R10` | argument 3 (used instead of `RCX`, which `syscall` clobbers) |
//! | `R8` | argument 4 |
//! | `R9` | argument 5 |
//!
//! `RCX` and `R11` are clobbered by the hardware `syscall` instruction and
//! must not be used for arguments. Reserved argument slots must be zero on
//! entry; decoding rejects non-zero reserved slots to catch ABI drift early.
//! Return values are non-negative `i64` on success and negative errno codes
//! from [`SyscallError::code`] on failure. A successful value must fit in
//! `i64::MAX`; larger values are rejected with [`AbiError::ValueOutOfRange`].
//!
//! ## User address space
//!
//! User pointers must address the canonical lower half of the x86-64 address
//! space: `ptr >= 0x1000` (null page prohibited) and
//! `ptr + len <= 0x0000_8000_0000_0000` with overflow rejected. Lengths are
//! capped per operation (see [`MAX_IO_LEN`], [`MAX_IPC_LEN`],
//! [`MAX_LOG_LEN`], [`MAX_PATH_LEN`], [`MAX_MMAP_LEN`]). Pointer validation is
//! split into syntax/canonical checks at decode time and actual mapping and
//! permission checks through [`UserMemory`] before any copy.
//!
//! ## Versioning
//!
//! [`ABI_VERSION`] is part of the specification and of encoded handshake
//! messages. Adding syscalls or flag bits is backward compatible; changing
//! the meaning of existing numbers, argument positions, or error codes
//! requires a new major ABI version.
//!
//! The human-readable specification lives in `kernel/abi/syscall.md`.
//!
//! ## Honest scope
//!
//! This crate validates syscall requests and models user-memory checks; it
//! is `no_std` when built without the default `std` feature so the bare-metal
//! `kernel/alphex-boot` image can link it. The kernel entry path, actual
//! user-memory copy, and ring-3 transition live in `kernel/alphex-boot`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
// The crate is `no_std` when used by the bare-metal kernel; host builds and
// tests enable `std` (default Cargo feature) for `std::error::Error` impls.
#![cfg_attr(not(any(test, feature = "std")), no_std)]

mod memory;
mod request;

#[cfg(test)]
mod tests;

use core::fmt;

pub use memory::{
    validate_user_buffer, validate_user_pointer, validate_user_range, Access, UserMemory,
    USER_ADDRESS_LIMIT, USER_MIN_ADDR,
};
pub use request::{
    encode_result, require_non_null_user_pointer, ClockKind, MapFlags, OpenFlags, Prot, Rights,
    Syscall, SyscallRequest, SyscallResponse, CLOCK_BUFFER_LEN, STAT_BUFFER_LEN,
    SYSCALL_REQUEST_LEN, SYSCALL_RESPONSE_LEN,
};

/// Current native syscall ABI version.
pub const ABI_VERSION: u16 = 1;

/// Maximum number of arguments passed in registers.
pub const SYSCALL_ARG_COUNT: usize = 6;

/// Maximum bytes for a single `read`/`write` syscall buffer (1 MiB).
pub const MAX_IO_LEN: u64 = 1024 * 1024;

/// Maximum bytes for a single IPC message (64 KiB, matching `alphex-p2p`).
pub const MAX_IPC_LEN: u64 = 64 * 1024;

/// Maximum bytes for a single debug log syscall (64 KiB).
pub const MAX_LOG_LEN: u64 = 64 * 1024;

/// Maximum path length accepted by `open` (4095 bytes plus NUL-free bytes).
pub const MAX_PATH_LEN: u64 = 4095;

/// Maximum length for a single `mmap`/`munmap` request (1 GiB).
pub const MAX_MMAP_LEN: u64 = 1024 * 1024 * 1024;

/// Highest accepted file-descriptor value (exclusive).
pub const MAX_FD_EXCLUSIVE: u32 = 1 << 20;

/// Highest accepted process/task identifier (exclusive).
pub const MAX_TASK_EXCLUSIVE: u32 = 1 << 20;

/// Highest accepted IPC channel identifier (exclusive).
pub const MAX_CHANNEL_EXCLUSIVE: u32 = 1 << 16;

/// Highest accepted capability handle (exclusive).
pub const MAX_HANDLE_EXCLUSIVE: u32 = 1 << 16;

/// Highest accepted capability identifier (exclusive).
pub const MAX_CAPABILITY_EXCLUSIVE: u64 = 1 << 16;

/// Page size used for `mmap`/`munmap` alignment validation.
pub const PAGE_SIZE: u64 = 4096;

/// Stable native syscall numbers.
///
/// Numeric values are part of ABI version 1 and must not be reused or
/// reordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyscallNumber {
    /// Read bytes from a file descriptor into a user buffer.
    Read,
    /// Write bytes from a user buffer to a file descriptor.
    Write,
    /// Open a path relative to the service's VFS namespace.
    Open,
    /// Close a file descriptor.
    Close,
    /// Write file status for an open descriptor into a user buffer.
    Stat,
    /// Return the caller's task identifier.
    GetPid,
    /// Terminate the calling task with an exit code.
    Exit,
    /// Voluntarily yield the CPU.
    Yield,
    /// Wait for a child task to exit.
    Wait,
    /// Send one bounded IPC message on a channel.
    IpcSend,
    /// Receive one bounded IPC message from a channel.
    IpcRecv,
    /// Grant a capability right to another task (requires `Rights::GRANT`).
    CapGrant,
    /// Revoke a capability handle from another task.
    CapRevoke,
    /// Query the rights of a capability handle.
    CapQuery,
    /// Map anonymous user memory.
    Mmap,
    /// Unmap user memory.
    Munmap,
    /// Read a kernel clock into a user buffer.
    Clock,
    /// Emit a bounded debug log message to the kernel console.
    DebugLog,
}

impl SyscallNumber {
    /// Numeric value of the syscall in ABI version 1.
    #[must_use]
    pub const fn number(self) -> u64 {
        match self {
            Self::Read => nr::READ,
            Self::Write => nr::WRITE,
            Self::Open => nr::OPEN,
            Self::Close => nr::CLOSE,
            Self::Stat => nr::STAT,
            Self::GetPid => nr::GETPID,
            Self::Exit => nr::EXIT,
            Self::Yield => nr::YIELD,
            Self::Wait => nr::WAIT,
            Self::IpcSend => nr::IPC_SEND,
            Self::IpcRecv => nr::IPC_RECV,
            Self::CapGrant => nr::CAP_GRANT,
            Self::CapRevoke => nr::CAP_REVOKE,
            Self::CapQuery => nr::CAP_QUERY,
            Self::Mmap => nr::MMAP,
            Self::Munmap => nr::MUNMAP,
            Self::Clock => nr::CLOCK,
            Self::DebugLog => nr::DEBUG_LOG,
        }
    }

    /// Stable lowercase name used in logs and diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Open => "open",
            Self::Close => "close",
            Self::Stat => "stat",
            Self::GetPid => "getpid",
            Self::Exit => "exit",
            Self::Yield => "yield",
            Self::Wait => "wait",
            Self::IpcSend => "ipc_send",
            Self::IpcRecv => "ipc_recv",
            Self::CapGrant => "cap_grant",
            Self::CapRevoke => "cap_revoke",
            Self::CapQuery => "cap_query",
            Self::Mmap => "mmap",
            Self::Munmap => "munmap",
            Self::Clock => "clock",
            Self::DebugLog => "debug_log",
        }
    }

    /// Parses a raw syscall number, returning what was seen on failure.
    pub fn from_number(number: u64) -> Result<Self, u64> {
        match number {
            nr::READ => Ok(Self::Read),
            nr::WRITE => Ok(Self::Write),
            nr::OPEN => Ok(Self::Open),
            nr::CLOSE => Ok(Self::Close),
            nr::STAT => Ok(Self::Stat),
            nr::GETPID => Ok(Self::GetPid),
            nr::EXIT => Ok(Self::Exit),
            nr::YIELD => Ok(Self::Yield),
            nr::WAIT => Ok(Self::Wait),
            nr::IPC_SEND => Ok(Self::IpcSend),
            nr::IPC_RECV => Ok(Self::IpcRecv),
            nr::CAP_GRANT => Ok(Self::CapGrant),
            nr::CAP_REVOKE => Ok(Self::CapRevoke),
            nr::CAP_QUERY => Ok(Self::CapQuery),
            nr::MMAP => Ok(Self::Mmap),
            nr::MUNMAP => Ok(Self::Munmap),
            nr::CLOCK => Ok(Self::Clock),
            nr::DEBUG_LOG => Ok(Self::DebugLog),
            other => Err(other),
        }
    }
}

/// Raw syscall number constants for ABI version 1.
pub mod nr {
    /// `read(fd, ptr, len)`.
    pub const READ: u64 = 1;
    /// `write(fd, ptr, len)`.
    pub const WRITE: u64 = 2;
    /// `open(path_ptr, path_len, flags)`.
    pub const OPEN: u64 = 3;
    /// `close(fd)`.
    pub const CLOSE: u64 = 4;
    /// `stat(fd, out_ptr)`.
    pub const STAT: u64 = 5;
    /// `getpid()`.
    pub const GETPID: u64 = 6;
    /// `exit(code)`.
    pub const EXIT: u64 = 7;
    /// `yield()`.
    pub const YIELD: u64 = 8;
    /// `wait(pid, timeout_ms)`.
    pub const WAIT: u64 = 9;
    /// `ipc_send(channel, ptr, len)`.
    pub const IPC_SEND: u64 = 10;
    /// `ipc_recv(channel, ptr, len)`.
    pub const IPC_RECV: u64 = 11;
    /// `cap_grant(task, capability, rights)`.
    pub const CAP_GRANT: u64 = 12;
    /// `cap_revoke(task, handle)`.
    pub const CAP_REVOKE: u64 = 13;
    /// `cap_query(handle)`.
    pub const CAP_QUERY: u64 = 14;
    /// `mmap(addr_hint, len, prot, flags)`.
    pub const MMAP: u64 = 15;
    /// `munmap(addr, len)`.
    pub const MUNMAP: u64 = 16;
    /// `clock(kind, out_ptr)`.
    pub const CLOCK: u64 = 17;
    /// `debug_log(ptr, len)`.
    pub const DEBUG_LOG: u64 = 18;
}

/// Negative errno-style syscall error codes.
///
/// Numeric codes match Linux x86-64 errno values where a matching condition
/// exists, so a future Linux ABI compatibility layer can translate them
/// directly. [`SyscallError::Unknown`] preserves unrecognized negative codes
/// returned across a boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyscallError {
    /// Caller lacks a required capability (`EPERM`, -1).
    PermissionDenied,
    /// Target object does not exist (`ENOENT`, -2).
    NotFound,
    /// Underlying I/O failure (`EIO`, -5).
    Io,
    /// File descriptor or handle is invalid (`EBADF`, -9).
    BadDescriptor,
    /// Operation would block (`EAGAIN`, -11).
    Again,
    /// Allocation or quota exhausted (`ENOMEM`, -12).
    OutOfMemory,
    /// Access to the object is denied (`EACCES`, -13).
    AccessDenied,
    /// User pointer is invalid or unmapped (`EFAULT`, -14).
    Fault,
    /// Argument is out of range or malformed (`EINVAL`, -22).
    InvalidArgument,
    /// Syscall number is not implemented (`ENOSYS`, -38).
    NotImplemented,
    /// Result or size does not fit the ABI type (`EOVERFLOW`, -75).
    Overflow,
    /// Timeout expired while waiting (`ETIMEDOUT`, -110).
    TimedOut,
    /// Negative error code not known to this ABI version.
    Unknown(i64),
}

impl SyscallError {
    /// Returns the ABI error code (always a negative `i64`).
    #[must_use]
    pub const fn code(self) -> i64 {
        match self {
            Self::PermissionDenied => -1,
            Self::NotFound => -2,
            Self::Io => -5,
            Self::BadDescriptor => -9,
            Self::Again => -11,
            Self::OutOfMemory => -12,
            Self::AccessDenied => -13,
            Self::Fault => -14,
            Self::InvalidArgument => -22,
            Self::NotImplemented => -38,
            Self::Overflow => -75,
            Self::TimedOut => -110,
            Self::Unknown(code) => code,
        }
    }

    /// Maps a negative raw error code back to a [`SyscallError`].
    ///
    /// Non-negative inputs are preserved as [`SyscallError::Unknown`]; callers
    /// should only pass negative error codes from [`SyscallError::code`].
    #[must_use]
    pub const fn from_code(code: i64) -> Self {
        match code {
            -1 => Self::PermissionDenied,
            -2 => Self::NotFound,
            -5 => Self::Io,
            -9 => Self::BadDescriptor,
            -11 => Self::Again,
            -12 => Self::OutOfMemory,
            -13 => Self::AccessDenied,
            -14 => Self::Fault,
            -22 => Self::InvalidArgument,
            -38 => Self::NotImplemented,
            -75 => Self::Overflow,
            -110 => Self::TimedOut,
            other => Self::Unknown(other),
        }
    }

    /// Stable lowercase name used in logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::Io => "io",
            Self::BadDescriptor => "bad_descriptor",
            Self::Again => "again",
            Self::OutOfMemory => "out_of_memory",
            Self::AccessDenied => "access_denied",
            Self::Fault => "fault",
            Self::InvalidArgument => "invalid_argument",
            Self::NotImplemented => "not_implemented",
            Self::Overflow => "overflow",
            Self::TimedOut => "timed_out",
            Self::Unknown(_) => "unknown",
        }
    }
}

impl fmt::Display for SyscallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(code) => write!(f, "unknown syscall error ({code})"),
            other => write!(f, "{} ({})", other.name(), other.code()),
        }
    }
}

#[cfg(any(test, feature = "std"))]
impl std::error::Error for SyscallError {}

/// Error while encoding, decoding, or validating an ABI message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbiError {
    /// The syscall number is not part of ABI version 1.
    UnknownSyscall(u64),
    /// A scalar argument is malformed or out of range.
    InvalidArgument(&'static str),
    /// A user pointer failed the canonical user-range check (`EFAULT`).
    Fault(&'static str),
    /// The encoded byte slice is shorter than the required fixed size.
    Truncated {
        /// Required bytes.
        expected: usize,
        /// Bytes supplied.
        actual: usize,
    },
    /// A success value does not fit in a non-negative `i64`.
    ValueOutOfRange(u64),
    /// An encoded error code was not negative.
    InvalidErrorCode(i64),
}

impl fmt::Display for AbiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSyscall(number) => write!(f, "unknown syscall number {number}"),
            Self::InvalidArgument(reason) => write!(f, "invalid syscall argument: {reason}"),
            Self::Fault(reason) => write!(f, "invalid user pointer: {reason}"),
            Self::Truncated { expected, actual } => {
                write!(f, "truncated ABI encoding: need {expected} bytes, got {actual}")
            }
            Self::ValueOutOfRange(value) => {
                write!(f, "success value {value} does not fit in a non-negative i64")
            }
            Self::InvalidErrorCode(code) => {
                write!(f, "encoded error code {code} is not negative")
            }
        }
    }
}

#[cfg(any(test, feature = "std"))]
impl std::error::Error for AbiError {}

/// Result type for ABI-level encoding and validation errors.
pub type AbiResult<T> = Result<T, AbiError>;
