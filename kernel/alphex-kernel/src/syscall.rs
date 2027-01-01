//! Draft native syscall identifiers and structured errors.

#[repr(u64)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyscallNumber {
    Yield = 0,
    Exit = 1,
    CapabilityLookup = 2,
    CapabilityRevoke = 3,
    IpcSend = 4,
    IpcReceive = 5,
    MemoryMap = 6,
    MemoryUnmap = 7,
    ClockMonotonic = 8,
    TelemetryRead = 9,
}

impl SyscallNumber {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Yield),
            1 => Some(Self::Exit),
            2 => Some(Self::CapabilityLookup),
            3 => Some(Self::CapabilityRevoke),
            4 => Some(Self::IpcSend),
            5 => Some(Self::IpcReceive),
            6 => Some(Self::MemoryMap),
            7 => Some(Self::MemoryUnmap),
            8 => Some(Self::ClockMonotonic),
            9 => Some(Self::TelemetryRead),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyscallError {
    NotImplemented,
    InvalidArgument,
    PermissionDenied,
    NotFound,
    OutOfMemory,
    CapacityExceeded,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syscall_numbers_are_stable() {
        assert_eq!(SyscallNumber::from_raw(0), Some(SyscallNumber::Yield));
        assert_eq!(SyscallNumber::from_raw(9), Some(SyscallNumber::TelemetryRead));
        assert_eq!(SyscallNumber::from_raw(10), None);
        assert_eq!(SyscallNumber::Exit as u64, 1);
    }
}
