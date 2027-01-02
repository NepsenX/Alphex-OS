//! Linux x86-64 syscall compatibility dispatcher model.
//!
//! Raw Linux x86-64 syscall requests are translated through
//! [`alphex_linux_abi::translate`] into validated native
//! [`alphex_abi::Syscall`] values, validated against an in-memory user
//! address-space model, and dispatched to an [`AlphexSyscallHost`].
//!
//! Errors are explicit and fail closed:
//! - unsupported Linux syscalls return typed [`DispatchError::Unsupported`]
//!   (mapped to Linux `-ENOSYS` by [`DispatchError::linux_errno`]);
//! - malformed arguments map to `-EINVAL`;
//! - bad user pointers/copies map to `-EFAULT`;
//! - host results map through [`SyscallResponse`] using Linux-compatible
//!   negative errno values.

use std::collections::BTreeMap;
use std::fmt;

use alphex_abi::{
    AbiError, Access, Syscall, SyscallError, SyscallResponse, UserMemory, USER_ADDRESS_LIMIT,
    USER_MIN_ADDR,
};
use alphex_linux_abi::{
    LinuxSyscallRequest, TranslateError, UnsupportedReason, UserMemoryReader, linux_syscall_name,
    translate,
};

/// Linux `-ENOSYS` raw error value.
pub const LINUX_ENOSYS: i64 = -38;
/// Linux `-EINVAL` raw error value.
pub const LINUX_EINVAL: i64 = -22;
/// Linux `-EFAULT` raw error value.
pub const LINUX_EFAULT: i64 = -14;
/// Linux `-EOVERFLOW` raw error value.
pub const LINUX_EOVERFLOW: i64 = -75;

/// User-memory model sufficient for foreign syscall translation and dispatch.
pub trait ForeignMemory: UserMemory + UserMemoryReader {
    /// Copy `len` bytes starting at `addr` out of user memory.
    fn copy_in(&self, addr: u64, len: u64) -> Option<Vec<u8>>;
    /// Copy `data` into user memory at `addr`, returning `false` on failure.
    fn copy_out(&mut self, addr: u64, data: &[u8]) -> bool;
    /// Total modeled addressable bytes.
    fn mapped_len(&self) -> usize;
}

/// Simple in-memory user address space for host tests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InMemoryUserSpace {
    base: u64,
    bytes: Vec<u8>,
}

impl InMemoryUserSpace {
    /// Create a zero-filled mapped region at `base` with `size` bytes.
    ///
    /// Returns `None` when the range is below [`USER_MIN_ADDR`], overflows,
    /// or crosses [`USER_ADDRESS_LIMIT`].
    pub fn new(base: u64, size: usize) -> Option<Self> {
        let len = u64::try_from(size).ok()?;
        let end = base.checked_add(len)?;
        if base < USER_MIN_ADDR || end > USER_ADDRESS_LIMIT {
            return None;
        }
        Some(Self {
            base,
            bytes: vec![0u8; size],
        })
    }

    /// Create a user-space region initialized from `bytes`.
    pub fn from_bytes(base: u64, bytes: Vec<u8>) -> Option<Self> {
        let len = u64::try_from(bytes.len()).ok()?;
        let end = base.checked_add(len)?;
        if base < USER_MIN_ADDR || end > USER_ADDRESS_LIMIT {
            return None;
        }
        Some(Self { base, bytes })
    }

    /// Base virtual address of the mapped region.
    pub const fn base(&self) -> u64 {
        self.base
    }

    /// Current raw bytes of the mapped region.
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    /// Mutable raw bytes of the mapped region.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    fn range(&self, addr: u64, len: u64) -> Option<(usize, usize)> {
        if len == 0 {
            return Some((0, 0));
        }
        let end = addr.checked_add(len)?;
        let base_end = self.base.checked_add(u64::try_from(self.bytes.len()).ok()?)?;
        if addr < self.base || end > base_end {
            return None;
        }
        let start = usize::try_from(addr - self.base).ok()?;
        let end = usize::try_from(end - self.base).ok()?;
        if end > self.bytes.len() {
            return None;
        }
        Some((start, end))
    }
}

impl UserMemoryReader for InMemoryUserSpace {
    fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool {
        if out.is_empty() {
            return true;
        }
        let Some((start, end)) = self.range(addr, out.len() as u64) else {
            return false;
        };
        let Some(slice) = self.bytes.get(start..end) else {
            return false;
        };
        out.copy_from_slice(slice);
        true
    }
}

impl UserMemory for InMemoryUserSpace {
    fn is_accessible(&self, addr: u64, len: u64, access: Access) -> bool {
        match access {
            Access::Read | Access::Write => self.range(addr, len).is_some(),
            Access::Execute => false,
        }
    }
}

impl ForeignMemory for InMemoryUserSpace {
    fn copy_in(&self, addr: u64, len: u64) -> Option<Vec<u8>> {
        if len == 0 {
            return Some(Vec::new());
        }
        let (start, end) = self.range(addr, len)?;
        Some(self.bytes.get(start..end)?.to_vec())
    }

    fn copy_out(&mut self, addr: u64, data: &[u8]) -> bool {
        if data.is_empty() {
            return true;
        }
        let Some((start, end)) = self.range(addr, data.len() as u64) else {
            return false;
        };
        let Some(slice) = self.bytes.get_mut(start..end) else {
            return false;
        };
        slice.copy_from_slice(data);
        true
    }

    fn mapped_len(&self) -> usize {
        self.bytes.len()
    }
}

/// Host trait receiving validated native Alphex syscalls.
///
/// A real kernel adapter or an in-memory mock can implement this trait.
pub trait AlphexSyscallHost {
    /// Execute one validated native syscall.
    ///
    /// Returning `Ok(value)` models a successful Linux-compatible result;
    /// returning `Err(error)` models a negative errno in `RAX`.
    fn dispatch(
        &mut self,
        syscall: &Syscall,
        memory: &mut dyn ForeignMemory,
    ) -> Result<u64, SyscallError>;
}

/// Typed failure from Linux syscall translation or dispatch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DispatchError {
    /// Linux syscall number is valid or unknown but has no supported
    /// translation; fail closed with a typed reason.
    Unsupported {
        /// Raw Linux x86-64 syscall number (`RAX`).
        number: u64,
        /// Linux syscall name or `"unknown"`.
        name: &'static str,
        /// Typed classification reason.
        reason: UnsupportedReason,
    },
    /// Argument was malformed or used an unsupported option.
    InvalidArgument {
        /// Linux syscall name.
        syscall: &'static str,
        /// Why the argument was rejected.
        reason: &'static str,
    },
    /// User pointer could not be read or was outside user range.
    Fault {
        /// Linux syscall name.
        syscall: &'static str,
        /// Why the pointer failed.
        reason: &'static str,
    },
    /// Memory accessibility validation failed before host dispatch.
    MemoryValidation {
        /// Linux syscall name.
        syscall: &'static str,
        /// Native memory validation error.
        error: SyscallError,
    },
    /// Native response encoding rejected the host's return value.
    Response(AbiError),
}

impl DispatchError {
    /// Raw Linux-compatible `RAX` value for this failure.
    pub fn linux_errno(&self) -> i64 {
        match self {
            Self::Unsupported { .. } => LINUX_ENOSYS,
            Self::InvalidArgument { .. } => LINUX_EINVAL,
            Self::Fault { .. } => LINUX_EFAULT,
            Self::MemoryValidation { error, .. } => error.code(),
            Self::Response(error) => match error {
                AbiError::ValueOutOfRange(_) => LINUX_EOVERFLOW,
                _ => LINUX_EINVAL,
            },
        }
    }

    /// Stable human-readable label for this failure.
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Unsupported { .. } => "unsupported",
            Self::InvalidArgument { .. } => "invalid-argument",
            Self::Fault { .. } => "fault",
            Self::MemoryValidation { .. } => "memory-validation",
            Self::Response(_) => "response",
        }
    }
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported {
                number,
                name,
                reason,
            } => write!(f, "unsupported Linux syscall {number} ({name}): {reason}"),
            Self::InvalidArgument { syscall, reason } => {
                write!(f, "invalid argument to Linux {syscall}: {reason}")
            }
            Self::Fault { syscall, reason } => {
                write!(f, "fault reading Linux {syscall} argument: {reason}")
            }
            Self::MemoryValidation { syscall, error } => {
                write!(f, "memory validation failed for Linux {syscall}: {error}")
            }
            Self::Response(error) => write!(f, "syscall response encoding failed: {error}"),
        }
    }
}

impl std::error::Error for DispatchError {}

/// Result of one translated and dispatched foreign syscall.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DispatchOutcome {
    /// Validated native Alphex syscall that was dispatched.
    pub syscall: Syscall,
    /// Linux-compatible raw response (`RAX`).
    pub response: SyscallResponse,
}

impl DispatchOutcome {
    /// Raw signed `RAX` value (non-negative success or negative errno).
    pub const fn raw_rax(self) -> i64 {
        self.response.raw()
    }

    /// Typed decoded result.
    pub fn result(self) -> Result<u64, SyscallError> {
        self.response.to_result()
    }
}

impl From<TranslateError> for DispatchError {
    fn from(error: TranslateError) -> Self {
        match error {
            TranslateError::Unsupported {
                number,
                name,
                reason,
            } => Self::Unsupported {
                number,
                name,
                reason,
            },
            TranslateError::InvalidArgument { syscall, reason } => {
                Self::InvalidArgument { syscall, reason }
            }
            TranslateError::Fault { syscall, reason } => Self::Fault { syscall, reason },
        }
    }
}

/// Translate, validate, and dispatch one Linux x86-64 syscall against `host`.
///
/// Unsupported syscalls fail closed with a typed [`DispatchError::Unsupported`]
/// before host dispatch. Host `Err(errno)` values become negative Linux-style
/// responses in [`DispatchOutcome::response`].
pub fn dispatch_linux<H: AlphexSyscallHost + ?Sized>(
    request: &LinuxSyscallRequest,
    memory: &mut dyn ForeignMemory,
    host: &mut H,
) -> Result<DispatchOutcome, DispatchError> {
    let syscall = translate(request, memory)?;
    let name = linux_syscall_name(request.number);
    if let Err(error) = syscall.validate_memory(memory) {
        return Err(DispatchError::MemoryValidation {
            syscall: name,
            error,
        });
    }
    let host_result = host.dispatch(&syscall, memory);
    let response = SyscallResponse::from_result(host_result).map_err(DispatchError::Response)?;
    Ok(DispatchOutcome { syscall, response })
}

/// Convenience variant returning the raw Linux `RAX` value directly.
///
/// Translation/dispatch failures are converted to Linux-compatible negative
/// errno values using [`DispatchError::linux_errno`].
pub fn dispatch_linux_raw<H: AlphexSyscallHost + ?Sized>(
    request: &LinuxSyscallRequest,
    memory: &mut dyn ForeignMemory,
    host: &mut H,
) -> i64 {
    match dispatch_linux(request, memory, host) {
        Ok(outcome) => outcome.raw_rax(),
        Err(error) => error.linux_errno(),
    }
}

/// In-memory mock of an Alphex syscall host.
///
/// Models basic descriptor I/O, `open`/`close`, `getpid`, `exit`/`exit_group`,
/// `yield`, and `clock_gettime` over an in-memory descriptor table. Memory
/// mapping syscalls return `NotImplemented`, preserving fail-closed behavior.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MockSyscallHost {
    pid: u32,
    next_fd: u32,
    fds: BTreeMap<u32, MockFd>,
    exit_code: Option<i32>,
    clock_secs: u64,
    clock_nsecs: u64,
    yields: u64,
    dispatch_count: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MockFdKind {
    Stdin,
    Stdout,
    Stderr,
    File,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct MockFd {
    kind: MockFdKind,
    data: Vec<u8>,
    offset: usize,
}

impl MockSyscallHost {
    /// Create a mock host with the given process id and empty standard streams.
    pub fn new(pid: u32) -> Self {
        let mut fds = BTreeMap::new();
        fds.insert(
            0,
            MockFd {
                kind: MockFdKind::Stdin,
                data: Vec::new(),
                offset: 0,
            },
        );
        fds.insert(
            1,
            MockFd {
                kind: MockFdKind::Stdout,
                data: Vec::new(),
                offset: 0,
            },
        );
        fds.insert(
            2,
            MockFd {
                kind: MockFdKind::Stderr,
                data: Vec::new(),
                offset: 0,
            },
        );
        Self {
            pid,
            next_fd: 3,
            fds,
            exit_code: None,
            clock_secs: 1_700_000_000,
            clock_nsecs: 0,
            yields: 0,
            dispatch_count: 0,
        }
    }

    /// Create a mock host whose standard input is preloaded with `stdin`.
    pub fn with_stdin(pid: u32, stdin: &[u8]) -> Self {
        let mut host = Self::new(pid);
        if let Some(fd) = host.fds.get_mut(&0) {
            fd.data.extend_from_slice(stdin);
        }
        host
    }

    /// Configure the fixed clock value returned by `clock_gettime`.
    pub fn with_clock(mut self, secs: u64, nsecs: u64) -> Self {
        self.clock_secs = secs;
        self.clock_nsecs = nsecs;
        self
    }

    /// Process id returned by `getpid`.
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// Exit code recorded by `exit`/`exit_group`, if any.
    pub const fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    /// Whether an exit syscall has been dispatched.
    pub const fn is_exited(&self) -> bool {
        self.exit_code.is_some()
    }

    /// Bytes written to descriptor 1.
    pub fn stdout(&self) -> &[u8] {
        self.fds.get(&1).map_or(&[], |fd| fd.data.as_slice())
    }

    /// Bytes written to descriptor 2.
    pub fn stderr(&self) -> &[u8] {
        self.fds.get(&2).map_or(&[], |fd| fd.data.as_slice())
    }

    /// Number of `sched_yield` calls dispatched.
    pub const fn yields(&self) -> u64 {
        self.yields
    }

    /// Total number of syscalls dispatched to this host.
    pub const fn dispatch_count(&self) -> u64 {
        self.dispatch_count
    }

    fn active_fd_mut(&mut self, fd: u32) -> Option<&mut MockFd> {
        self.fds.get_mut(&fd)
    }
}

impl AlphexSyscallHost for MockSyscallHost {
    fn dispatch(
        &mut self,
        syscall: &Syscall,
        memory: &mut dyn ForeignMemory,
    ) -> Result<u64, SyscallError> {
        self.dispatch_count = self.dispatch_count.saturating_add(1);
        match syscall {
            Syscall::Read { fd, ptr, len } => {
                let Some(entry) = self.fds.get_mut(fd) else {
                    return Err(SyscallError::BadDescriptor);
                };
                match entry.kind {
                    MockFdKind::Stdin | MockFdKind::File => {
                        let remaining = entry.data.len().saturating_sub(entry.offset);
                        let count = usize::try_from((*len).min(remaining as u64))
                            .map_err(|_| SyscallError::InvalidArgument)?;
                        let start = entry.offset;
                        let end = start.saturating_add(count);
                        let chunk = entry
                            .data
                            .get(start..end)
                            .ok_or(SyscallError::Io)?
                            .to_vec();
                        entry.offset = end;
                        if !memory.copy_out(*ptr, &chunk) {
                            return Err(SyscallError::Fault);
                        }
                        Ok(count as u64)
                    }
                    MockFdKind::Stdout | MockFdKind::Stderr => {
                        Err(SyscallError::BadDescriptor)
                    }
                }
            }
            Syscall::Write { fd, ptr, len } => {
                let Some(entry) = self.fds.get(fd) else {
                    return Err(SyscallError::BadDescriptor);
                };
                if entry.kind == MockFdKind::Stdin {
                    return Err(SyscallError::BadDescriptor);
                }
                let bytes = memory.copy_in(*ptr, *len).ok_or(SyscallError::Fault)?;
                let Some(entry) = self.active_fd_mut(*fd) else {
                    return Err(SyscallError::BadDescriptor);
                };
                entry.data.extend_from_slice(&bytes);
                Ok(bytes.len() as u64)
            }
            Syscall::Open {
                path_ptr,
                path_len,
                ..
            } => {
                let _path = memory
                    .copy_in(*path_ptr, *path_len)
                    .ok_or(SyscallError::Fault)?;
                let fd = self.next_fd;
                self.next_fd = self.next_fd.saturating_add(1);
                self.fds.insert(
                    fd,
                    MockFd {
                        kind: MockFdKind::File,
                        data: Vec::new(),
                        offset: 0,
                    },
                );
                Ok(u64::from(fd))
            }
            Syscall::Close { fd } => {
                if self.fds.remove(fd).is_some() {
                    Ok(0)
                } else {
                    Err(SyscallError::BadDescriptor)
                }
            }
            Syscall::GetPid => Ok(u64::from(self.pid)),
            Syscall::Exit { code } => {
                self.exit_code = Some(*code);
                Ok(0)
            }
            Syscall::Yield => {
                self.yields = self.yields.saturating_add(1);
                Ok(0)
            }
            Syscall::Clock { out_ptr, .. } => {
                let mut buffer = [0u8; 16];
                buffer[0..8].copy_from_slice(&self.clock_secs.to_le_bytes());
                buffer[8..16].copy_from_slice(&self.clock_nsecs.to_le_bytes());
                if !memory.copy_out(*out_ptr, &buffer) {
                    return Err(SyscallError::Fault);
                }
                Ok(0)
            }
            _ => Err(SyscallError::NotImplemented),
        }
    }
}
