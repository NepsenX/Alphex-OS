//! Syscall request/response encoding, typed decoding, and argument validation.

use crate::memory::{
    validate_user_buffer, validate_user_range, Access, UserMemory, USER_ADDRESS_LIMIT,
    USER_MIN_ADDR,
};
use crate::{
    AbiError, AbiResult, SyscallError, SyscallNumber, MAX_CAPABILITY_EXCLUSIVE,
    MAX_CHANNEL_EXCLUSIVE, MAX_FD_EXCLUSIVE, MAX_HANDLE_EXCLUSIVE, MAX_IPC_LEN, MAX_IO_LEN,
    MAX_LOG_LEN, MAX_MMAP_LEN, MAX_PATH_LEN, MAX_TASK_EXCLUSIVE, PAGE_SIZE, SYSCALL_ARG_COUNT,
};

/// Fixed encoded size of a [`SyscallRequest`] in bytes.
pub const SYSCALL_REQUEST_LEN: usize = 8 + SYSCALL_ARG_COUNT * 8;

/// Fixed encoded size of a [`SyscallResponse`] in bytes.
pub const SYSCALL_RESPONSE_LEN: usize = 8;

/// Size of the user buffer written by `stat` in ABI version 1.
pub const STAT_BUFFER_LEN: u64 = 32;

/// Size of the user buffer written by `clock` in ABI version 1.
pub const CLOCK_BUFFER_LEN: u64 = 16;

/// Flags accepted by `open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OpenFlags(u32);

impl OpenFlags {
    /// Open for reading.
    pub const READ: Self = Self(1 << 0);
    /// Open for writing.
    pub const WRITE: Self = Self(1 << 1);
    /// Create the file if it does not exist.
    pub const CREATE: Self = Self(1 << 2);
    /// Truncate an existing file to zero length.
    pub const TRUNCATE: Self = Self(1 << 3);
    /// Append writes at end of file.
    pub const APPEND: Self = Self(1 << 4);
    /// Require the target to be a directory.
    pub const DIRECTORY: Self = Self(1 << 5);
    /// Mask of all flags defined in ABI version 1.
    pub const ALL: u32 = 0x3f;

    /// Builds flags from raw bits, rejecting undefined bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Option<Self> {
        if bits > Self::ALL as u64 {
            None
        } else {
            Some(Self(bits as u32))
        }
    }

    /// Returns the raw flag bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns whether every bit in `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether the flags are non-empty, request at least one of
    /// `READ`/`WRITE`, and contain no undefined bits.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.0 != 0
            && self.0 & !Self::ALL == 0
            && (self.0 & (Self::READ.0 | Self::WRITE.0)) != 0
    }
}

/// Capability rights bitmask used by `cap_grant`, `cap_revoke`, and
/// `cap_query`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rights(u32);

impl Rights {
    /// Read access.
    pub const READ: Self = Self(1 << 0);
    /// Write access.
    pub const WRITE: Self = Self(1 << 1);
    /// Execute access.
    pub const EXECUTE: Self = Self(1 << 2);
    /// Permission to grant derived rights to another task.
    pub const GRANT: Self = Self(1 << 3);
    /// Permission to revoke the capability.
    pub const REVOKE: Self = Self(1 << 4);
    /// Permission to map memory through the capability.
    pub const MAP: Self = Self(1 << 5);
    /// Mask of all rights defined in ABI version 1.
    pub const ALL: u32 = 0x3f;

    /// Builds rights from raw bits, rejecting undefined bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Option<Self> {
        if bits > Self::ALL as u64 {
            None
        } else {
            Some(Self(bits as u32))
        }
    }

    /// Returns the raw rights bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns whether the rights set is non-empty and undefined bits are
    /// clear.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.0 != 0 && self.0 & !Self::ALL == 0
    }

    /// Returns whether every right in `other` is held.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// Memory protection bits accepted by `mmap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Prot(u32);

impl Prot {
    /// Readable mapping.
    pub const READ: Self = Self(1 << 0);
    /// Writable mapping.
    pub const WRITE: Self = Self(1 << 1);
    /// Executable mapping.
    pub const EXECUTE: Self = Self(1 << 2);
    /// Mask of all protection bits defined in ABI version 1.
    pub const ALL: u32 = 0x7;

    /// Builds protection bits from raw bits, rejecting undefined bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Option<Self> {
        if bits > Self::ALL as u64 {
            None
        } else {
            Some(Self(bits as u32))
        }
    }

    /// Returns the raw protection bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns whether every bit in `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// Mapping flags accepted by `mmap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MapFlags(u32);

impl MapFlags {
    /// Changes are private to the caller (copy-on-write).
    pub const PRIVATE: Self = Self(1 << 0);
    /// Changes are shared with other mappings.
    pub const SHARED: Self = Self(1 << 1);
    /// Map at exactly `addr_hint` (requires page alignment).
    pub const FIXED: Self = Self(1 << 2);
    /// Anonymous mapping (no file descriptor backing).
    pub const ANONYMOUS: Self = Self(1 << 3);
    /// Mask of all flags defined in ABI version 1.
    pub const ALL: u32 = 0x0f;

    /// Builds flags from raw bits, rejecting undefined bits.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Option<Self> {
        if bits > Self::ALL as u64 {
            None
        } else {
            Some(Self(bits as u32))
        }
    }

    /// Returns the raw flag bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns whether the flags are valid for ABI version 1: exactly one of
    /// `PRIVATE`/`SHARED`, `ANONYMOUS` required, and no undefined bits.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        let privacy = self.0 & (Self::PRIVATE.0 | Self::SHARED.0);
        let exactly_one = privacy == Self::PRIVATE.0 || privacy == Self::SHARED.0;
        self.0 & !Self::ALL == 0 && exactly_one && self.0 & Self::ANONYMOUS.0 != 0
    }

    /// Returns whether every bit in `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// Clock selected by the `clock` syscall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClockKind {
    /// Monotonic clock that never jumps backwards.
    Monotonic,
    /// Wall-clock time (UTC since the Unix epoch).
    Realtime,
    /// Time since boot excluding suspend.
    Boottime,
}

impl ClockKind {
    /// Parses the raw clock identifier used in argument 0.
    pub fn from_raw(raw: u64) -> Result<Self, AbiError> {
        match raw {
            0 => Ok(Self::Monotonic),
            1 => Ok(Self::Realtime),
            2 => Ok(Self::Boottime),
            _ => Err(AbiError::InvalidArgument("unknown clock kind")),
        }
    }

    /// Returns the raw clock identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        match self {
            Self::Monotonic => 0,
            Self::Realtime => 1,
            Self::Boottime => 2,
        }
    }
}

/// Raw register arguments of one syscall invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyscallRequest {
    /// Raw syscall number (`RAX` on x86-64).
    pub number: u64,
    /// Six raw argument words (`RDI, RSI, RDX, R10, R8, R9`).
    pub args: [u64; SYSCALL_ARG_COUNT],
}

impl SyscallRequest {
    /// Encodes the request as 56 little-endian bytes (number then 6 args).
    #[must_use]
    pub fn encode(&self) -> [u8; SYSCALL_REQUEST_LEN] {
        let mut out = [0u8; SYSCALL_REQUEST_LEN];
        out[0..8].copy_from_slice(&self.number.to_le_bytes());
        for (index, arg) in self.args.iter().enumerate() {
            let start = 8 + index * 8;
            out[start..start + 8].copy_from_slice(&arg.to_le_bytes());
        }
        out
    }

    /// Decodes exactly 56 little-endian bytes into a request.
    pub fn decode(bytes: &[u8]) -> AbiResult<Self> {
        if bytes.len() < SYSCALL_REQUEST_LEN {
            return Err(AbiError::Truncated {
                expected: SYSCALL_REQUEST_LEN,
                actual: bytes.len(),
            });
        }
        if bytes.len() > SYSCALL_REQUEST_LEN {
            return Err(AbiError::InvalidArgument(
                "trailing bytes after syscall request",
            ));
        }
        let mut number_bytes = [0u8; 8];
        number_bytes.copy_from_slice(&bytes[0..8]);
        let number = u64::from_le_bytes(number_bytes);
        let mut args = [0u64; SYSCALL_ARG_COUNT];
        for (index, arg) in args.iter_mut().enumerate() {
            let start = 8 + index * 8;
            let mut word = [0u8; 8];
            word.copy_from_slice(&bytes[start..start + 8]);
            *arg = u64::from_le_bytes(word);
        }
        Ok(Self { number, args })
    }

    /// Decodes and validates the request into a typed [`Syscall`].
    pub fn decode_syscall(&self) -> AbiResult<Syscall> {
        Syscall::decode(self)
    }
}

/// Typed, validated syscall request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Syscall {
    /// Read bytes from `fd` into the user buffer at `ptr` (`len` bytes).
    Read {
        /// File descriptor.
        fd: u32,
        /// User output buffer address.
        ptr: u64,
        /// Number of bytes to read (`<= MAX_IO_LEN`).
        len: u64,
    },
    /// Write `len` bytes from the user buffer at `ptr` to `fd`.
    Write {
        /// File descriptor.
        fd: u32,
        /// User input buffer address.
        ptr: u64,
        /// Number of bytes to write (`<= MAX_IO_LEN`).
        len: u64,
    },
    /// Open a path in the caller's VFS namespace.
    Open {
        /// User input path address (not NUL-terminated; length-bounded).
        path_ptr: u64,
        /// Path length in bytes (`1..=MAX_PATH_LEN`).
        path_len: u64,
        /// Access and creation flags.
        flags: OpenFlags,
    },
    /// Close a file descriptor.
    Close {
        /// File descriptor.
        fd: u32,
    },
    /// Write the file status record (`STAT_BUFFER_LEN` bytes) for `fd`.
    Stat {
        /// File descriptor.
        fd: u32,
        /// 8-byte aligned user output buffer (`STAT_BUFFER_LEN` bytes).
        out_ptr: u64,
    },
    /// Return the caller's task identifier.
    GetPid,
    /// Terminate the calling task with `code`.
    Exit {
        /// Exit status code (low 32 bits interpreted as signed `i32`).
        code: i32,
    },
    /// Voluntarily yield the processor.
    Yield,
    /// Wait for a child task.
    Wait {
        /// Child task id, or `0` to wait for any child.
        pid: u32,
        /// Timeout in milliseconds (`0` polls).
        timeout_ms: u32,
    },
    /// Send one IPC message on `channel` from the user buffer at `ptr`.
    IpcSend {
        /// Channel identifier.
        channel: u32,
        /// User input buffer address.
        ptr: u64,
        /// Message length (`<= MAX_IPC_LEN`).
        len: u64,
    },
    /// Receive one IPC message from `channel` into the user buffer at `ptr`.
    IpcRecv {
        /// Channel identifier.
        channel: u32,
        /// User output buffer address.
        ptr: u64,
        /// Capacity in bytes (`<= MAX_IPC_LEN`).
        len: u64,
    },
    /// Grant a capability right to another task.
    CapGrant {
        /// Target task identifier (non-zero).
        task: u32,
        /// Capability identifier.
        capability: u16,
        /// Rights to grant (non-empty).
        rights: Rights,
    },
    /// Revoke a capability handle from another task.
    CapRevoke {
        /// Target task identifier (non-zero).
        task: u32,
        /// Capability handle.
        handle: u32,
    },
    /// Query the rights of a capability handle held by the caller.
    CapQuery {
        /// Capability handle.
        handle: u32,
    },
    /// Map anonymous memory in the caller's address space.
    Mmap {
        /// Requested address hint (`0` or page-aligned; page-aligned and
        /// mapped range required with `MapFlags::FIXED`).
        addr_hint: u64,
        /// Length in bytes (`1..=MAX_MMAP_LEN`).
        len: u64,
        /// Protection bits.
        prot: Prot,
        /// Mapping flags.
        flags: MapFlags,
    },
    /// Unmap previously mapped user memory.
    Munmap {
        /// Page-aligned mapping start.
        addr: u64,
        /// Length in bytes (`1..=MAX_MMAP_LEN`).
        len: u64,
    },
    /// Read a kernel clock into the user buffer at `out_ptr`.
    Clock {
        /// Clock selection.
        kind: ClockKind,
        /// 8-byte aligned user output buffer (`CLOCK_BUFFER_LEN` bytes).
        out_ptr: u64,
    },
    /// Emit a bounded debug log message from the user buffer at `ptr`.
    DebugLog {
        /// User input buffer address.
        ptr: u64,
        /// Message length (`<= MAX_LOG_LEN`).
        len: u64,
    },
}

fn ensure_reserved_zero(args: &[u64; SYSCALL_ARG_COUNT], from: usize) -> AbiResult<()> {
    if args[from..].iter().any(|&arg| arg != 0) {
        return Err(AbiError::InvalidArgument(
            "reserved argument slot must be zero",
        ));
    }
    Ok(())
}

fn bounded_u32(value: u64, exclusive_max: u32, what: &'static str) -> AbiResult<u32> {
    if value >= u64::from(exclusive_max) {
        Err(AbiError::InvalidArgument(what))
    } else {
        Ok(value as u32)
    }
}

fn bounded_len(value: u64, max: u64, what: &'static str) -> AbiResult<u64> {
    if value > max {
        Err(AbiError::InvalidArgument(what))
    } else {
        Ok(value)
    }
}

fn check_user_range(ptr: u64, len: u64) -> AbiResult<()> {
    validate_user_range(ptr, len)
        .map_err(|_| AbiError::Fault("user buffer outside canonical user range"))
}

fn check_out_buffer(ptr: u64, len: u64) -> AbiResult<()> {
    if ptr % 8 != 0 {
        return Err(AbiError::InvalidArgument(
            "output buffer must be 8-byte aligned",
        ));
    }
    check_user_range(ptr, len)
}

impl Syscall {
    /// Decodes raw request registers into a validated typed syscall.
    ///
    /// This checks syscall number, scalar bounds, flag/bitmask validity,
    /// reserved-zero slots, and canonical user pointer ranges. Actual page
    /// mapping and read/write permissions are checked separately with
    /// [`Syscall::validate_memory`].
    pub fn decode(request: &SyscallRequest) -> AbiResult<Self> {
        let args = &request.args;
        let number = SyscallNumber::from_number(request.number)
            .map_err(|_| AbiError::UnknownSyscall(request.number))?;
        match number {
            SyscallNumber::Read => {
                let fd = bounded_u32(args[0], MAX_FD_EXCLUSIVE, "file descriptor out of range")?;
                let len = bounded_len(args[2], MAX_IO_LEN, "IO length exceeds MAX_IO_LEN")?;
                check_user_range(args[1], len)?;
                ensure_reserved_zero(args, 3)?;
                Ok(Self::Read {
                    fd,
                    ptr: args[1],
                    len,
                })
            }
            SyscallNumber::Write => {
                let fd = bounded_u32(args[0], MAX_FD_EXCLUSIVE, "file descriptor out of range")?;
                let len = bounded_len(args[2], MAX_IO_LEN, "IO length exceeds MAX_IO_LEN")?;
                check_user_range(args[1], len)?;
                ensure_reserved_zero(args, 3)?;
                Ok(Self::Write {
                    fd,
                    ptr: args[1],
                    len,
                })
            }
            SyscallNumber::Open => {
                let path_len = args[1];
                if path_len == 0 || path_len > MAX_PATH_LEN {
                    return Err(AbiError::InvalidArgument(
                        "path length must be in 1..=MAX_PATH_LEN",
                    ));
                }
                check_user_range(args[0], path_len)?;
                let flags = OpenFlags::from_bits(args[2])
                    .filter(|flags| flags.is_valid())
                    .ok_or(AbiError::InvalidArgument("invalid open flags"))?;
                ensure_reserved_zero(args, 3)?;
                Ok(Self::Open {
                    path_ptr: args[0],
                    path_len,
                    flags,
                })
            }
            SyscallNumber::Close => {
                let fd = bounded_u32(args[0], MAX_FD_EXCLUSIVE, "file descriptor out of range")?;
                ensure_reserved_zero(args, 1)?;
                Ok(Self::Close { fd })
            }
            SyscallNumber::Stat => {
                let fd = bounded_u32(args[0], MAX_FD_EXCLUSIVE, "file descriptor out of range")?;
                check_out_buffer(args[1], STAT_BUFFER_LEN)?;
                ensure_reserved_zero(args, 2)?;
                Ok(Self::Stat {
                    fd,
                    out_ptr: args[1],
                })
            }
            SyscallNumber::GetPid => {
                ensure_reserved_zero(args, 0)?;
                Ok(Self::GetPid)
            }
            SyscallNumber::Exit => {
                if args[0] > u64::from(u32::MAX) {
                    return Err(AbiError::InvalidArgument("exit code out of range"));
                }
                ensure_reserved_zero(args, 1)?;
                Ok(Self::Exit {
                    code: args[0] as u32 as i32,
                })
            }
            SyscallNumber::Yield => {
                ensure_reserved_zero(args, 0)?;
                Ok(Self::Yield)
            }
            SyscallNumber::Wait => {
                let pid = bounded_u32(args[0], MAX_TASK_EXCLUSIVE, "task id out of range")?;
                let timeout_ms = u32::try_from(args[1])
                    .map_err(|_| AbiError::InvalidArgument("timeout out of range"))?;
                ensure_reserved_zero(args, 2)?;
                Ok(Self::Wait { pid, timeout_ms })
            }
            SyscallNumber::IpcSend | SyscallNumber::IpcRecv => {
                let channel =
                    bounded_u32(args[0], MAX_CHANNEL_EXCLUSIVE, "channel id out of range")?;
                let len = bounded_len(args[2], MAX_IPC_LEN, "IPC length exceeds MAX_IPC_LEN")?;
                check_user_range(args[1], len)?;
                ensure_reserved_zero(args, 3)?;
                if matches!(number, SyscallNumber::IpcSend) {
                    Ok(Self::IpcSend {
                        channel,
                        ptr: args[1],
                        len,
                    })
                } else {
                    Ok(Self::IpcRecv {
                        channel,
                        ptr: args[1],
                        len,
                    })
                }
            }
            SyscallNumber::CapGrant => {
                let task = bounded_u32(args[0], MAX_TASK_EXCLUSIVE, "task id out of range")?;
                if task == 0 {
                    return Err(AbiError::InvalidArgument("target task must be non-zero"));
                }
                let capability = bounded_u32(
                    args[1],
                    MAX_CAPABILITY_EXCLUSIVE as u32,
                    "capability id out of range",
                )? as u16;
                let rights = Rights::from_bits(args[2])
                    .filter(|rights| rights.is_valid())
                    .ok_or(AbiError::InvalidArgument("invalid capability rights"))?;
                ensure_reserved_zero(args, 3)?;
                Ok(Self::CapGrant {
                    task,
                    capability,
                    rights,
                })
            }
            SyscallNumber::CapRevoke => {
                let task = bounded_u32(args[0], MAX_TASK_EXCLUSIVE, "task id out of range")?;
                if task == 0 {
                    return Err(AbiError::InvalidArgument("target task must be non-zero"));
                }
                let handle =
                    bounded_u32(args[1], MAX_HANDLE_EXCLUSIVE, "capability handle out of range")?;
                ensure_reserved_zero(args, 2)?;
                Ok(Self::CapRevoke { task, handle })
            }
            SyscallNumber::CapQuery => {
                let handle =
                    bounded_u32(args[0], MAX_HANDLE_EXCLUSIVE, "capability handle out of range")?;
                ensure_reserved_zero(args, 1)?;
                Ok(Self::CapQuery { handle })
            }
            SyscallNumber::Mmap => {
                let prot = Prot::from_bits(args[2])
                    .ok_or(AbiError::InvalidArgument("invalid mmap protection bits"))?;
                let flags = MapFlags::from_bits(args[3])
                    .filter(|flags| flags.is_valid())
                    .ok_or(AbiError::InvalidArgument("invalid mmap flags"))?;
                if flags.contains(MapFlags::FIXED) && args[0] < USER_MIN_ADDR {
                    return Err(AbiError::InvalidArgument(
                        "fixed mmap address must be non-null user address",
                    ));
                }
                if args[0] != 0 && args[0] % PAGE_SIZE != 0 {
                    return Err(AbiError::InvalidArgument(
                        "mmap address hint must be page-aligned",
                    ));
                }
                if args[1] == 0 {
                    return Err(AbiError::InvalidArgument("mmap length must be non-zero"));
                }
                bounded_len(args[1], MAX_MMAP_LEN, "mmap length exceeds MAX_MMAP_LEN")?;
                if args[0] != 0 {
                    check_user_range(args[0], args[1])?;
                }
                ensure_reserved_zero(args, 4)?;
                Ok(Self::Mmap {
                    addr_hint: args[0],
                    len: args[1],
                    prot,
                    flags,
                })
            }
            SyscallNumber::Munmap => {
                if args[0] % PAGE_SIZE != 0 {
                    return Err(AbiError::InvalidArgument(
                        "munmap address must be page-aligned",
                    ));
                }
                if args[1] == 0 {
                    return Err(AbiError::InvalidArgument("munmap length must be non-zero"));
                }
                bounded_len(args[1], MAX_MMAP_LEN, "munmap length exceeds MAX_MMAP_LEN")?;
                check_user_range(args[0], args[1])?;
                ensure_reserved_zero(args, 2)?;
                Ok(Self::Munmap {
                    addr: args[0],
                    len: args[1],
                })
            }
            SyscallNumber::Clock => {
                let kind = ClockKind::from_raw(args[0])?;
                check_out_buffer(args[1], CLOCK_BUFFER_LEN)?;
                ensure_reserved_zero(args, 2)?;
                Ok(Self::Clock {
                    kind,
                    out_ptr: args[1],
                })
            }
            SyscallNumber::DebugLog => {
                let len = bounded_len(args[1], MAX_LOG_LEN, "log length exceeds MAX_LOG_LEN")?;
                check_user_range(args[0], len)?;
                ensure_reserved_zero(args, 2)?;
                Ok(Self::DebugLog {
                    ptr: args[0],
                    len,
                })
            }
        }
    }

    /// Encodes a typed syscall back into raw request registers.
    #[must_use]
    pub fn encode_request(&self) -> SyscallRequest {
        let mut args = [0u64; SYSCALL_ARG_COUNT];
        let number = self.number();
        match self {
            Self::Read { fd, ptr, len } => {
                args[0] = u64::from(*fd);
                args[1] = *ptr;
                args[2] = *len;
            }
            Self::Write { fd, ptr, len } => {
                args[0] = u64::from(*fd);
                args[1] = *ptr;
                args[2] = *len;
            }
            Self::Open {
                path_ptr,
                path_len,
                flags,
            } => {
                args[0] = *path_ptr;
                args[1] = *path_len;
                args[2] = u64::from(flags.bits());
            }
            Self::Close { fd } => args[0] = u64::from(*fd),
            Self::Stat { fd, out_ptr } => {
                args[0] = u64::from(*fd);
                args[1] = *out_ptr;
            }
            Self::GetPid => {}
            Self::Exit { code } => args[0] = u64::from(*code as u32),
            Self::Yield => {}
            Self::Wait { pid, timeout_ms } => {
                args[0] = u64::from(*pid);
                args[1] = u64::from(*timeout_ms);
            }
            Self::IpcSend { channel, ptr, len } | Self::IpcRecv { channel, ptr, len } => {
                args[0] = u64::from(*channel);
                args[1] = *ptr;
                args[2] = *len;
            }
            Self::CapGrant {
                task,
                capability,
                rights,
            } => {
                args[0] = u64::from(*task);
                args[1] = u64::from(*capability);
                args[2] = u64::from(rights.bits());
            }
            Self::CapRevoke { task, handle } => {
                args[0] = u64::from(*task);
                args[1] = u64::from(*handle);
            }
            Self::CapQuery { handle } => args[0] = u64::from(*handle),
            Self::Mmap {
                addr_hint,
                len,
                prot,
                flags,
            } => {
                args[0] = *addr_hint;
                args[1] = *len;
                args[2] = u64::from(prot.bits());
                args[3] = u64::from(flags.bits());
            }
            Self::Munmap { addr, len } => {
                args[0] = *addr;
                args[1] = *len;
            }
            Self::Clock { kind, out_ptr } => {
                args[0] = kind.raw();
                args[1] = *out_ptr;
            }
            Self::DebugLog { ptr, len } => {
                args[0] = *ptr;
                args[1] = *len;
            }
        }
        SyscallRequest {
            number: number.number(),
            args,
        }
    }

    /// Returns the typed syscall number.
    #[must_use]
    pub const fn number(&self) -> SyscallNumber {
        match self {
            Self::Read { .. } => SyscallNumber::Read,
            Self::Write { .. } => SyscallNumber::Write,
            Self::Open { .. } => SyscallNumber::Open,
            Self::Close { .. } => SyscallNumber::Close,
            Self::Stat { .. } => SyscallNumber::Stat,
            Self::GetPid => SyscallNumber::GetPid,
            Self::Exit { .. } => SyscallNumber::Exit,
            Self::Yield => SyscallNumber::Yield,
            Self::Wait { .. } => SyscallNumber::Wait,
            Self::IpcSend { .. } => SyscallNumber::IpcSend,
            Self::IpcRecv { .. } => SyscallNumber::IpcRecv,
            Self::CapGrant { .. } => SyscallNumber::CapGrant,
            Self::CapRevoke { .. } => SyscallNumber::CapRevoke,
            Self::CapQuery { .. } => SyscallNumber::CapQuery,
            Self::Mmap { .. } => SyscallNumber::Mmap,
            Self::Munmap { .. } => SyscallNumber::Munmap,
            Self::Clock { .. } => SyscallNumber::Clock,
            Self::DebugLog { .. } => SyscallNumber::DebugLog,
        }
    }

    /// Validates actual mapping and permissions of every user buffer used by
    /// this syscall through `memory`.
    ///
    /// Buffer directions follow the kernel's perspective: kernel reads user
    /// input buffers (`Read` permission) and writes user output buffers
    /// (`Write` permission). Zero-length buffers skip the mapping check.
    pub fn validate_memory(&self, memory: &dyn UserMemory) -> Result<(), SyscallError> {
        match self {
            Self::Read { ptr, len, .. } => {
                validate_user_buffer(memory, *ptr, *len, Access::Write)
            }
            Self::Write { ptr, len, .. } => {
                validate_user_buffer(memory, *ptr, *len, Access::Read)
            }
            Self::Open {
                path_ptr, path_len, ..
            } => validate_user_buffer(memory, *path_ptr, *path_len, Access::Read),
            Self::Stat { out_ptr, .. } => {
                validate_user_buffer(memory, *out_ptr, STAT_BUFFER_LEN, Access::Write)
            }
            Self::IpcSend { ptr, len, .. } => {
                validate_user_buffer(memory, *ptr, *len, Access::Read)
            }
            Self::IpcRecv { ptr, len, .. } => {
                validate_user_buffer(memory, *ptr, *len, Access::Write)
            }
            Self::Clock { out_ptr, .. } => {
                validate_user_buffer(memory, *out_ptr, CLOCK_BUFFER_LEN, Access::Write)
            }
            Self::DebugLog { ptr, len } => {
                validate_user_buffer(memory, *ptr, *len, Access::Read)
            }
            Self::Close { .. }
            | Self::GetPid
            | Self::Exit { .. }
            | Self::Yield
            | Self::Wait { .. }
            | Self::CapGrant { .. }
            | Self::CapRevoke { .. }
            | Self::CapQuery { .. }
            | Self::Mmap { .. }
            | Self::Munmap { .. } => Ok(()),
        }
    }
}

/// Signed syscall return value in `RAX`.
///
/// Non-negative values are successful results; negative values are errno
/// codes from [`SyscallError::code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SyscallResponse {
    raw: i64,
}

impl SyscallResponse {
    /// Wraps a raw signed return value (for example straight from `RAX`).
    #[must_use]
    pub const fn from_raw(raw: i64) -> Self {
        Self { raw }
    }

    /// Returns the raw signed return value for `RAX`.
    #[must_use]
    pub const fn raw(self) -> i64 {
        self.raw
    }

    /// Builds a response from a typed syscall result.
    ///
    /// Success values larger than `i64::MAX` are rejected with
    /// [`AbiError::ValueOutOfRange`] so they cannot collide with negative
    /// error codes. Error codes must be negative.
    pub fn from_result(result: Result<u64, SyscallError>) -> AbiResult<Self> {
        match result {
            Ok(value) => {
                if value > i64::MAX as u64 {
                    Err(AbiError::ValueOutOfRange(value))
                } else {
                    Ok(Self { raw: value as i64 })
                }
            }
            Err(error) => Self::from_error(error),
        }
    }

    /// Builds an error response from a [`SyscallError`].
    ///
    /// Rejects non-negative error codes with [`AbiError::InvalidErrorCode`].
    pub fn from_error(error: SyscallError) -> AbiResult<Self> {
        let code = error.code();
        if code >= 0 {
            Err(AbiError::InvalidErrorCode(code))
        } else {
            Ok(Self { raw: code })
        }
    }

    /// Decodes the raw return value into a typed result.
    ///
    /// Non-negative values become `Ok(value)`; negative values are mapped
    /// back to [`SyscallError`], preserving unknown negative codes as
    /// [`SyscallError::Unknown`].
    pub fn to_result(self) -> Result<u64, SyscallError> {
        if self.raw >= 0 {
            Ok(self.raw as u64)
        } else {
            Err(SyscallError::from_code(self.raw))
        }
    }

    /// Encodes the response as 8 little-endian bytes.
    #[must_use]
    pub fn encode(self) -> [u8; SYSCALL_RESPONSE_LEN] {
        self.raw.to_le_bytes()
    }

    /// Decodes exactly 8 little-endian bytes into a response.
    pub fn decode(bytes: &[u8]) -> AbiResult<Self> {
        if bytes.len() < SYSCALL_RESPONSE_LEN {
            return Err(AbiError::Truncated {
                expected: SYSCALL_RESPONSE_LEN,
                actual: bytes.len(),
            });
        }
        if bytes.len() > SYSCALL_RESPONSE_LEN {
            return Err(AbiError::InvalidArgument(
                "trailing bytes after syscall response",
            ));
        }
        let mut word = [0u8; 8];
        word.copy_from_slice(&bytes[0..8]);
        Ok(Self {
            raw: i64::from_le_bytes(word),
        })
    }
}

/// Encodes a success/error pair into a raw response, rejecting success values
/// above `i64::MAX`.
pub fn encode_result(result: Result<u64, SyscallError>) -> AbiResult<SyscallResponse> {
    SyscallResponse::from_result(result)
}

/// Reserved for forward compatibility: validates that a canonical user
/// pointer is non-zero when a buffer is required.
///
/// This helper is public so userland stubs can share the exact null check; it
/// returns [`SyscallError::Fault`] for null or kernel-half addresses.
pub fn require_non_null_user_pointer(ptr: u64) -> Result<(), SyscallError> {
    if ptr >= USER_MIN_ADDR && ptr < USER_ADDRESS_LIMIT {
        Ok(())
    } else {
        Err(SyscallError::Fault)
    }
}
