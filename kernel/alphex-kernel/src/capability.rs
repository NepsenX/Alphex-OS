//! In-kernel capability table: explicit typed grants, derivation and revocation.

use crate::{Capability, KernelError, Rights};

/// Maximum live capability slots per table in this early scaffold.
pub const MAX_CAPABILITIES: usize = 64;

/// Fixed-size capability table with no heap allocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapabilityTable {
    slots: [Option<Capability>; MAX_CAPABILITIES],
}

impl CapabilityTable {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_CAPABILITIES],
        }
    }

    pub const fn capacity(&self) -> usize {
        MAX_CAPABILITIES
    }

    /// Grant a new capability. `Rights::NONE` is rejected.
    pub fn grant(&mut self, object: u64, rights: Rights) -> Result<u16, KernelError> {
        if rights == Rights::NONE {
            return Err(KernelError::InvalidRights);
        }
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(Capability::new(object, rights));
                return Ok(index as u16);
            }
        }
        Err(KernelError::CapacityExceeded)
    }

    /// Look up a capability handle.
    pub fn lookup(&self, handle: u16) -> Option<Capability> {
        self.slots.get(handle as usize).copied().flatten()
    }

    /// Derive a weaker capability from an existing handle.
    pub fn derive(&mut self, handle: u16, requested: Rights) -> Result<u16, KernelError> {
        if requested == Rights::NONE {
            return Err(KernelError::InvalidRights);
        }
        let source = self.lookup(handle).ok_or(KernelError::NotAllocated)?;
        if !source.allows(Rights::GRANT) || !source.allows(requested) {
            return Err(KernelError::InvalidRights);
        }
        self.grant(source.object, requested)
    }

    /// Revoke a capability handle and return the removed capability.
    pub fn revoke(&mut self, handle: u16) -> Result<Capability, KernelError> {
        let slot = self
            .slots
            .get_mut(handle as usize)
            .ok_or(KernelError::NotAllocated)?;
        slot.take().ok_or(KernelError::NotAllocated)
    }

    pub fn active_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_some()).count()
    }
}

impl Default for CapabilityTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_lookup_and_revoke() {
        let mut table = CapabilityTable::new();
        let handle = table.grant(42, Rights::READ.union(Rights::WRITE)).unwrap();
        let cap = table.lookup(handle).unwrap();
        assert_eq!(cap.object, 42);
        assert!(cap.allows(Rights::READ));
        assert_eq!(table.active_count(), 1);

        let removed = table.revoke(handle).unwrap();
        assert_eq!(removed.object, 42);
        assert!(table.lookup(handle).is_none());
        assert_eq!(table.revoke(handle), Err(KernelError::NotAllocated));
    }

    #[test]
    fn derive_cannot_escalate_rights() {
        let mut table = CapabilityTable::new();
        let root = table.grant(9, Rights::READ.union(Rights::GRANT)).unwrap();
        let child = table.derive(root, Rights::READ).unwrap();
        assert_eq!(table.lookup(child).unwrap().rights, Rights::READ);
        assert_eq!(table.derive(root, Rights::WRITE), Err(KernelError::InvalidRights));
        assert_eq!(table.grant(1, Rights::NONE), Err(KernelError::InvalidRights));
    }

    #[test]
    fn derive_requires_grant_right_on_source() {
        let mut table = CapabilityTable::new();
        let read_only = table.grant(5, Rights::READ).unwrap();
        assert_eq!(
            table.derive(read_only, Rights::READ),
            Err(KernelError::InvalidRights)
        );
        assert_eq!(table.active_count(), 1);

        let root = table.grant(5, Rights::READ.union(Rights::GRANT)).unwrap();
        let child = table.derive(root, Rights::READ.union(Rights::GRANT)).unwrap();
        assert_eq!(
            table.lookup(child).unwrap().rights,
            Rights::READ.union(Rights::GRANT)
        );
        assert!(table.derive(root, Rights::READ).is_ok());
    }

    #[test]
    fn capacity_is_bounded() {
        let mut table = CapabilityTable::new();
        for _ in 0..MAX_CAPABILITIES {
            table.grant(1, Rights::READ).unwrap();
        }
        assert_eq!(table.grant(1, Rights::READ), Err(KernelError::CapacityExceeded));
    }
}
