//! Shared contracts for Alphex Desktop and Alphex Server.
pub use alphex_kernel_core::{Capability, CapabilitySet, ResourceBudget, TaskState};

pub const VERSION: &str = match option_env!("CARGO_PKG_VERSION") {
    Some(version) => version,
    None => "1.2.0",
};
pub const RAM_TARGET_BYTES: u64 = 128 * 1024 * 1024;
pub const STORAGE_TARGET_BYTES: u64 = 200 * 1024 * 1024;
pub const KERNEL_BOOTABLE: bool = false;
pub const ASI_RUNTIME_AVAILABLE: bool = false;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edition { Desktop, Server }
impl Edition {
    pub const fn label(self) -> &'static str {
        match self { Self::Desktop => "Desktop", Self::Server => "Server" }
    }
}

pub const fn target_envelope() -> ResourceBudget {
    ResourceBudget { memory_bytes: RAM_TARGET_BYTES, cpu_millis: 1000, storage_bytes: STORAGE_TARGET_BYTES }
}
pub fn target_budget_is_valid() -> bool { target_envelope().is_nonzero() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_edition_contract() {
        assert!(target_budget_is_valid());
        assert!(!KERNEL_BOOTABLE);
        assert!(!ASI_RUNTIME_AVAILABLE);
        assert_eq!(Edition::Desktop.label(), "Desktop");
        assert_eq!(Edition::Server.label(), "Server");
    }
    #[test]
    fn version_and_target_envelope_are_consistent() {
        assert!(!VERSION.is_empty());
        assert!(VERSION.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
        assert_eq!(RAM_TARGET_BYTES, 128 * 1024 * 1024);
        assert_eq!(STORAGE_TARGET_BYTES, 200 * 1024 * 1024);
        let envelope = target_envelope();
        assert_eq!(envelope.memory_bytes, RAM_TARGET_BYTES);
        assert_eq!(envelope.storage_bytes, STORAGE_TARGET_BYTES);
        assert!(envelope.is_nonzero());
        assert!(envelope.fits_within(envelope));
        assert_eq!(Edition::Desktop, Edition::Desktop);
        assert_ne!(Edition::Desktop, Edition::Server);
    }
}
