#![no_std]
//! UPUP's Rust observation contract. It only represents values exposed by ADI providers.
//! Missing telemetry remains Unknown; this crate does not read hardware registers.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnknownReason {
    NotExposed,
    Unsupported,
    TemporarilyUnavailable,
    PermissionDenied,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Observation<T> {
    Value(T),
    Unknown(UnknownReason),
}
impl<T> Observation<T> {
    pub const fn is_known(&self) -> bool { matches!(self, Self::Value(_)) }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdiSnapshot {
    pub provider_id: [u8; 16],
    pub timestamp_ms: u64,
    pub cpu_load_permille: Observation<u16>,
    pub memory_used_bytes: Observation<u64>,
    pub memory_total_bytes: Observation<u64>,
    pub storage_used_bytes: Observation<u64>,
    pub storage_total_bytes: Observation<u64>,
    pub gpu_load_permille: Observation<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RejectReason {
    MissingTimestamp,
    InvalidCpuLoad,
    InvalidGpuLoad,
    UsedMemoryExceedsTotal,
    UsedStorageExceedsTotal,
}
impl AdiSnapshot {
    pub const fn validate(self) -> Result<Self, RejectReason> {
        if self.timestamp_ms == 0 { return Err(RejectReason::MissingTimestamp); }
        if let Observation::Value(value) = self.cpu_load_permille {
            if value > 1000 { return Err(RejectReason::InvalidCpuLoad); }
        }
        if let Observation::Value(value) = self.gpu_load_permille {
            if value > 1000 { return Err(RejectReason::InvalidGpuLoad); }
        }
        if let (Observation::Value(used), Observation::Value(total)) =
            (self.memory_used_bytes, self.memory_total_bytes) {
            if used > total { return Err(RejectReason::UsedMemoryExceedsTotal); }
        }
        if let (Observation::Value(used), Observation::Value(total)) =
            (self.storage_used_bytes, self.storage_total_bytes) {
            if used > total { return Err(RejectReason::UsedStorageExceedsTotal); }
        }
        Ok(self)
    }
}

pub trait AdiProvider {
    type Error;
    fn snapshot(&mut self, timestamp_ms: u64) -> Result<AdiSnapshot, Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> AdiSnapshot {
        AdiSnapshot {
            provider_id: [1; 16], timestamp_ms: 1,
            cpu_load_permille: Observation::Value(400),
            memory_used_bytes: Observation::Value(4),
            memory_total_bytes: Observation::Value(8),
            storage_used_bytes: Observation::Unknown(UnknownReason::NotExposed),
            storage_total_bytes: Observation::Unknown(UnknownReason::NotExposed),
            gpu_load_permille: Observation::Unknown(UnknownReason::Unsupported),
        }
    }
    #[test]
    fn missing_data_stays_unknown() {
        let frame = example().validate().unwrap();
        assert!(!frame.gpu_load_permille.is_known());
        assert!(!frame.storage_used_bytes.is_known());
    }
    #[test]
    fn impossible_usage_is_rejected() {
        let mut frame = example();
        frame.memory_used_bytes = Observation::Value(9);
        assert_eq!(frame.validate(), Err(RejectReason::UsedMemoryExceedsTotal));
    }
    #[test]
    fn invalid_load_and_timestamp_are_rejected() {
        let mut frame = example();
        frame.cpu_load_permille = Observation::Value(1001);
        assert_eq!(frame.validate(), Err(RejectReason::InvalidCpuLoad));
        frame = example();
        frame.timestamp_ms = 0;
        assert_eq!(frame.validate(), Err(RejectReason::MissingTimestamp));
    }
}
