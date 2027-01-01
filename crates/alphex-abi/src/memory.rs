//! Canonical user address-space checks and user-memory permission validation.

use crate::SyscallError;

/// Lowest user-accessible address; the null page `[0, 0x1000)` is reserved.
pub const USER_MIN_ADDR: u64 = 0x1000;

/// Exclusive upper bound of the canonical x86-64 lower (user) half:
/// user addresses must be `< 0x0000_8000_0000_0000`.
pub const USER_ADDRESS_LIMIT: u64 = 0x0000_8000_0000_0000;

/// Memory access type requested by a syscall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    /// User memory is read by the kernel (input buffer).
    Read,
    /// User memory is written by the kernel (output buffer).
    Write,
    /// User memory is executed (not used by current syscalls; reserved for
    /// future mapping/execution checks).
    Execute,
}

impl Access {
    /// Stable lowercase name for diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Execute => "execute",
        }
    }
}

/// Permission and mapping model used to validate user buffers before a copy.
///
/// Implementations must return `true` only when the entire range
/// `[addr, addr + len)` is mapped in the caller's address space with the
/// requested permission. `validate_user_buffer` performs canonical-range and
/// overflow checks first, so implementers can trust that the range is
/// syntactically valid, but must still reject unmapped gap pages.
///
/// A zero-length buffer is never passed to [`UserMemory::is_accessible`];
/// callers validate only the pointer value for empty buffers.
pub trait UserMemory {
    /// Returns whether `[addr, addr + len)` is mapped with `access`.
    fn is_accessible(&self, addr: u64, len: u64, access: Access) -> bool;
}

/// Validates that `[ptr, ptr + len)` lies inside the canonical user range.
///
/// Rules:
/// - if `len == 0`, `ptr` must still be below [`USER_ADDRESS_LIMIT`] (it may
///   be `0`, which is conventional for empty buffers);
/// - if `len > 0`, `ptr` must be at least [`USER_MIN_ADDR`], below
///   [`USER_ADDRESS_LIMIT`], and `ptr + len` must not overflow or exceed the
///   limit;
///
/// Violations return [`SyscallError::Fault`].
pub fn validate_user_range(ptr: u64, len: u64) -> Result<(), SyscallError> {
    if len == 0 {
        return if ptr < USER_ADDRESS_LIMIT {
            Ok(())
        } else {
            Err(SyscallError::Fault)
        };
    }
    if ptr < USER_MIN_ADDR || ptr >= USER_ADDRESS_LIMIT {
        return Err(SyscallError::Fault);
    }
    match ptr.checked_add(len) {
        Some(end) if end <= USER_ADDRESS_LIMIT => Ok(()),
        _ => Err(SyscallError::Fault),
    }
}

/// Validates that `ptr` is a canonical, non-null user address.
///
/// This checks one addressable byte at `ptr`; struct outputs additionally
/// check their required alignment at decode time.
pub fn validate_user_pointer(ptr: u64) -> Result<(), SyscallError> {
    validate_user_range(ptr, 1)
}

/// Validates canonical range and actual mapping/permissions of a user buffer.
///
/// For zero-length buffers only the canonical pointer check is performed.
/// Non-zero buffers call [`UserMemory::is_accessible`] with `access` and
/// return [`SyscallError::Fault`] when the range is not accessible.
pub fn validate_user_buffer(
    memory: &dyn UserMemory,
    ptr: u64,
    len: u64,
    access: Access,
) -> Result<(), SyscallError> {
    validate_user_range(ptr, len)?;
    if len == 0 {
        return Ok(());
    }
    if memory.is_accessible(ptr, len, access) {
        Ok(())
    } else {
        Err(SyscallError::Fault)
    }
}
