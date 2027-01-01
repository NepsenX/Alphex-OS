//! Architecture-independent page permission flags and mapping validation.

use crate::{KernelError, PhysAddr, VirtAddr};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageFlags(u64);

impl PageFlags {
    pub const NONE: Self = Self(0);
    pub const PRESENT: Self = Self(1 << 0);
    pub const WRITABLE: Self = Self(1 << 1);
    pub const USER: Self = Self(1 << 2);
    pub const NO_EXECUTE: Self = Self(1 << 3);
    pub const GLOBAL: Self = Self(1 << 4);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    /// W^X validation for user mappings.
    pub const fn is_valid_user_mapping(self) -> bool {
        !(self.contains(Self::WRITABLE) && !self.contains(Self::NO_EXECUTE))
    }

    pub const fn bits(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageMapping {
    pub virt: VirtAddr,
    pub phys: PhysAddr,
    pub flags: PageFlags,
}

impl PageMapping {
    pub fn new(virt: VirtAddr, phys: PhysAddr, flags: PageFlags) -> Result<Self, KernelError> {
        if !virt.is_page_aligned() || !phys.is_page_aligned() {
            return Err(KernelError::OutOfBounds);
        }
        if !flags.contains(PageFlags::PRESENT) {
            return Err(KernelError::InvalidRights);
        }
        Ok(Self { virt, phys, flags })
    }

    pub const fn is_writable(&self) -> bool {
        self.flags.contains(PageFlags::WRITABLE)
    }

    pub const fn is_user(&self) -> bool {
        self.flags.contains(PageFlags::USER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PAGE_SIZE;

    #[test]
    fn page_mapping_requires_alignment_and_present() {
        let flags = PageFlags::PRESENT.union(PageFlags::USER).union(PageFlags::NO_EXECUTE);
        assert!(PageMapping::new(VirtAddr::new(0), PhysAddr::new(0), flags).is_ok());
        assert!(PageMapping::new(VirtAddr::new(1), PhysAddr::new(0), flags).is_err());
        assert!(PageMapping::new(VirtAddr::new(0), PhysAddr::new(PAGE_SIZE as u64), flags).is_ok());
        assert!(PageMapping::new(VirtAddr::new(0), PhysAddr::new(0), PageFlags::NONE).is_err());
    }

    #[test]
    fn wx_policy_rejects_writable_executable_pages() {
        let wx = PageFlags::PRESENT.union(PageFlags::WRITABLE);
        assert!(!wx.is_valid_user_mapping());
        let rw = PageFlags::PRESENT
            .union(PageFlags::WRITABLE)
            .union(PageFlags::NO_EXECUTE);
        assert!(rw.is_valid_user_mapping());
        let rx = PageFlags::PRESENT.union(PageFlags::NO_EXECUTE);
        assert!(rx.is_valid_user_mapping());
    }
}
