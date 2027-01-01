//! Bounded software model of x86_64 4-level page tables.
//!
//! This module is a host-testable, allocation-free model of the virtual
//! address translation metadata used by the x86_64 paging hardware. It does
//! not touch real hardware page tables; instead it stores at most
//! [`MAX_MAPPINGS`] page mappings in a fixed array and validates the invariants
//! the kernel will rely on when it programs real page tables in later
//! milestones.
//!
//! Policy summary:
//! - Virtual and physical addresses must be page-aligned.
//! - Virtual addresses must be canonical (bits 63..48 all equal bit 47).
//! - Every mapping must be `PRESENT`.
//! - User mappings must satisfy W^X (`WRITABLE` implies `NO_EXECUTE`).
//! - A virtual page may be mapped only once.
//! - A physical page may be mapped only once (conservative no-alias policy).

use crate::paging::{PageFlags, PageMapping};
use crate::{KernelError, PhysAddr, VirtAddr, PAGE_SIZE};

/// Maximum number of page mappings tracked by a [`PageTableModel`].
pub const MAX_MAPPINGS: usize = 256;

const PAGE_MASK: u64 = !(PAGE_SIZE as u64 - 1);
const PAGE_OFFSET_MASK: u64 = PAGE_SIZE as u64 - 1;
const INDEX_MASK: u64 = 0x1ff;

/// PML4 (level 4) index: bits 47..39 of a canonical virtual address.
pub const fn pml4_index(addr: VirtAddr) -> usize {
    ((addr.raw() >> 39) & INDEX_MASK) as usize
}

/// PDPT (level 3) index: bits 38..30 of a canonical virtual address.
pub const fn pdpt_index(addr: VirtAddr) -> usize {
    ((addr.raw() >> 30) & INDEX_MASK) as usize
}

/// PD (level 2) index: bits 29..21 of a canonical virtual address.
pub const fn pd_index(addr: VirtAddr) -> usize {
    ((addr.raw() >> 21) & INDEX_MASK) as usize
}

/// PT (level 1) index: bits 20..12 of a canonical virtual address.
pub const fn pt_index(addr: VirtAddr) -> usize {
    ((addr.raw() >> 12) & INDEX_MASK) as usize
}

/// Returns `true` when bits 63..48 all equal bit 47.
pub const fn is_canonical(addr: VirtAddr) -> bool {
    let raw = addr.raw();
    let upper = raw >> 48;
    if ((raw >> 47) & 1) == 0 {
        upper == 0
    } else {
        upper == 0xffff
    }
}

/// Validate that `addr` is canonical, returning it unchanged on success.
pub const fn canonicalize(addr: VirtAddr) -> Result<VirtAddr, KernelError> {
    if is_canonical(addr) {
        Ok(addr)
    } else {
        Err(KernelError::NonCanonical)
    }
}

const fn page_base(addr: VirtAddr) -> VirtAddr {
    VirtAddr::new(addr.raw() & PAGE_MASK)
}

const fn page_offset(addr: VirtAddr) -> u64 {
    addr.raw() & PAGE_OFFSET_MASK
}

fn validate_flags(flags: PageFlags) -> Result<(), KernelError> {
    if !flags.contains(PageFlags::PRESENT) {
        return Err(KernelError::InvalidRights);
    }
    if flags.contains(PageFlags::USER) && !flags.is_valid_user_mapping() {
        return Err(KernelError::InvalidRights);
    }
    Ok(())
}

/// One page mapping with precomputed 4-level x86_64 page-table indices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mapping {
    pub virt_page: VirtAddr,
    pub phys_page: PhysAddr,
    pub flags: PageFlags,
    pub pml4: u16,
    pub pdpt: u16,
    pub pd: u16,
    pub pt: u16,
}

impl Mapping {
    fn new(virt_page: VirtAddr, phys_page: PhysAddr, flags: PageFlags) -> Self {
        Self {
            virt_page,
            phys_page,
            flags,
            pml4: pml4_index(virt_page) as u16,
            pdpt: pdpt_index(virt_page) as u16,
            pd: pd_index(virt_page) as u16,
            pt: pt_index(virt_page) as u16,
        }
    }
}

/// Fixed-capacity software page-table model.
///
/// Insertion order is preserved; unmapping shifts later entries so the active
/// slice remains contiguous.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageTableModel {
    entries: [Option<Mapping>; MAX_MAPPINGS],
    len: usize,
}

impl PageTableModel {
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_MAPPINGS],
            len: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn capacity(&self) -> usize {
        MAX_MAPPINGS
    }

    /// Iterate over active mappings in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &Mapping> {
        self.entries[..self.len]
            .iter()
            .filter_map(|entry| entry.as_ref())
    }

    fn find_index(&self, virt_page: VirtAddr) -> Option<usize> {
        self.entries[..self.len]
            .iter()
            .position(|entry| entry.is_some_and(|mapping| mapping.virt_page == virt_page))
    }

    fn find_mapping(&self, virt_page: VirtAddr) -> Option<&Mapping> {
        let index = self.find_index(virt_page)?;
        self.entries[index].as_ref()
    }

    fn has_phys_page(&self, phys_page: PhysAddr) -> bool {
        self.iter().any(|mapping| mapping.phys_page == phys_page)
    }

    /// Map one 4 KiB page.
    ///
    /// Errors:
    /// - `OutOfBounds` when `virt` or `phys` is not page-aligned.
    /// - `NonCanonical` when `virt` is not a canonical x86_64 address.
    /// - `InvalidRights` when `flags` lacks `PRESENT` or violates user W^X.
    /// - `AlreadyManaged` when the virtual page or physical page is already
    ///   mapped (this model forbids physical aliasing).
    /// - `CapacityExceeded` when [`MAX_MAPPINGS`] entries are already present.
    pub fn map(
        &mut self,
        virt: VirtAddr,
        phys: PhysAddr,
        flags: PageFlags,
    ) -> Result<(), KernelError> {
        if !virt.is_page_aligned() || !phys.is_page_aligned() {
            return Err(KernelError::OutOfBounds);
        }
        canonicalize(virt)?;
        validate_flags(flags)?;
        if self.find_index(virt).is_some() || self.has_phys_page(phys) {
            return Err(KernelError::AlreadyManaged);
        }
        if self.len == MAX_MAPPINGS {
            return Err(KernelError::CapacityExceeded);
        }
        self.entries[self.len] = Some(Mapping::new(virt, phys, flags));
        self.len += 1;
        Ok(())
    }

    /// Remove the mapping for the page containing `virt`.
    ///
    /// Returns `NotAllocated` when no mapping exists for that page and
    /// `NonCanonical` when `virt` is not canonical.
    pub fn unmap(&mut self, virt: VirtAddr) -> Result<PageMapping, KernelError> {
        canonicalize(virt)?;
        let page = page_base(virt);
        let index = self
            .find_index(page)
            .ok_or(KernelError::NotAllocated)?;
        let mapping = self.entries[index].take().ok_or(KernelError::NotAllocated)?;
        let mut cursor = index;
        while cursor + 1 < self.len {
            self.entries[cursor] = self.entries[cursor + 1];
            cursor += 1;
        }
        self.entries[self.len - 1] = None;
        self.len -= 1;
        Ok(PageMapping {
            virt: mapping.virt_page,
            phys: mapping.phys_page,
            flags: mapping.flags,
        })
    }

    /// Replace the flags of the mapping for the page containing `virt`.
    ///
    /// The replacement flags are validated with the same rules as [`map`].
    pub fn protect(&mut self, virt: VirtAddr, flags: PageFlags) -> Result<(), KernelError> {
        canonicalize(virt)?;
        validate_flags(flags)?;
        let page = page_base(virt);
        let index = self
            .find_index(page)
            .ok_or(KernelError::NotAllocated)?;
        let mapping = self.entries[index]
            .as_mut()
            .ok_or(KernelError::NotAllocated)?;
        mapping.flags = flags;
        Ok(())
    }

    /// Look up the mapping for the page containing `virt`.
    pub fn lookup(&self, virt: VirtAddr) -> Option<PageMapping> {
        if !is_canonical(virt) {
            return None;
        }
        let mapping = self.find_mapping(page_base(virt))?;
        Some(PageMapping {
            virt: mapping.virt_page,
            phys: mapping.phys_page,
            flags: mapping.flags,
        })
    }

    /// Translate a virtual address to a physical address, preserving the page
    /// offset. Returns `None` when unmapped, non-canonical, or when adding the
    /// offset would overflow the physical address space.
    pub fn translate(&self, virt: VirtAddr) -> Option<PhysAddr> {
        if !is_canonical(virt) {
            return None;
        }
        let mapping = self.find_mapping(page_base(virt))?;
        mapping.phys_page.checked_add(page_offset(virt))
    }
}

impl Default for PageTableModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Convenience alias for callers that model virtual address spaces.
pub type AddressSpace = PageTableModel;

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: u64 = PAGE_SIZE as u64;

    fn present() -> PageFlags {
        PageFlags::PRESENT
    }

    fn kernel_rw() -> PageFlags {
        PageFlags::PRESENT
            .union(PageFlags::WRITABLE)
            .union(PageFlags::NO_EXECUTE)
    }

    fn user_rw() -> PageFlags {
        PageFlags::PRESENT
            .union(PageFlags::WRITABLE)
            .union(PageFlags::USER)
            .union(PageFlags::NO_EXECUTE)
    }

    fn user_rx() -> PageFlags {
        PageFlags::PRESENT
            .union(PageFlags::USER)
            .union(PageFlags::NO_EXECUTE)
    }

    #[test]
    fn indexes_extract_known_addresses() {
        // Highest canonical lower-half page: all four indices are 511 except
        // PML4? The address 0x0000_7fff_ffff_f000 spans indices 255/511/511/511.
        let low_max = VirtAddr::new(0x0000_7fff_ffff_f000);
        assert_eq!(pml4_index(low_max), 255);
        assert_eq!(pdpt_index(low_max), 511);
        assert_eq!(pd_index(low_max), 511);
        assert_eq!(pt_index(low_max), 511);

        let four_mib = VirtAddr::new(0x0000_0000_0040_0000);
        assert_eq!(pml4_index(four_mib), 0);
        assert_eq!(pdpt_index(four_mib), 0);
        assert_eq!(pd_index(four_mib), 2);
        assert_eq!(pt_index(four_mib), 0);

        let high_base = VirtAddr::new(0xffff_8000_0000_0000);
        assert_eq!(pml4_index(high_base), 256);
        assert_eq!(pdpt_index(high_base), 0);
        assert_eq!(pd_index(high_base), 0);
        assert_eq!(pt_index(high_base), 0);

        let mixed = VirtAddr::new(0x0000_1234_5678_9000);
        assert_eq!(pml4_index(mixed), 36);
        assert_eq!(pdpt_index(mixed), 209);
        assert_eq!(pd_index(mixed), 179);
        assert_eq!(pt_index(mixed), 393);

        let high_max = VirtAddr::new(0xffff_ffff_ffff_f000);
        assert_eq!(pml4_index(high_max), 511);
        assert_eq!(pdpt_index(high_max), 511);
        assert_eq!(pd_index(high_max), 511);
        assert_eq!(pt_index(high_max), 511);
    }

    #[test]
    fn canonical_check_rejects_noncanonical_addresses() {
        assert!(is_canonical(VirtAddr::new(0)));
        assert!(is_canonical(VirtAddr::new(0x0000_7fff_ffff_f000)));
        assert!(is_canonical(VirtAddr::new(0xffff_8000_0000_0000)));
        assert!(is_canonical(VirtAddr::new(0xffff_ffff_ffff_f000)));

        assert!(!is_canonical(VirtAddr::new(0x0000_8000_0000_0000)));
        assert!(!is_canonical(VirtAddr::new(0xffff_7fff_ffff_f000)));
        assert!(!is_canonical(VirtAddr::new(0x0001_0000_0000_0000)));
        assert!(!is_canonical(VirtAddr::new(0xdead_beef_0000_0000)));
        assert_eq!(
            canonicalize(VirtAddr::new(0x0000_8000_0000_0000)),
            Err(KernelError::NonCanonical)
        );
        assert_eq!(
            canonicalize(VirtAddr::new(0xffff_8000_0000_0000)),
            Ok(VirtAddr::new(0xffff_8000_0000_0000))
        );
    }

    #[test]
    fn empty_model_reports_no_mappings() {
        let mut model = PageTableModel::new();
        assert!(model.is_empty());
        assert_eq!(model.len(), 0);
        assert_eq!(model.capacity(), MAX_MAPPINGS);
        assert_eq!(model.iter().count(), 0);
        assert!(model.lookup(VirtAddr::new(0x1000)).is_none());
        assert!(model.translate(VirtAddr::new(0x1000)).is_none());
        assert_eq!(
            model.unmap(VirtAddr::new(0x1000)),
            Err(KernelError::NotAllocated)
        );
        assert_eq!(
            model.protect(VirtAddr::new(0x1000), present()),
            Err(KernelError::NotAllocated)
        );
        assert!(PageTableModel::default().is_empty());
    }

    #[test]
    fn map_and_translate_preserve_page_offset() {
        let mut model = PageTableModel::new();
        model
            .map(VirtAddr::new(0x10_0000), PhysAddr::new(0x20_0000), user_rw())
            .unwrap();
        assert_eq!(model.len(), 1);
        assert!(!model.is_empty());
        assert_eq!(
            model.translate(VirtAddr::new(0x10_0000)),
            Some(PhysAddr::new(0x20_0000))
        );
        assert_eq!(
            model.translate(VirtAddr::new(0x10_0123)),
            Some(PhysAddr::new(0x20_0123))
        );
        assert_eq!(
            model.translate(VirtAddr::new(0x10_0fff)),
            Some(PhysAddr::new(0x20_0fff))
        );
        assert!(model.translate(VirtAddr::new(0x11_0000)).is_none());
        assert!(model.translate(VirtAddr::new(0x0000_8000_0000_1000)).is_none());
    }

    #[test]
    fn lookup_rounds_address_down_to_page() {
        let mut model = PageTableModel::new();
        model
            .map(VirtAddr::new(0x40_0000), PhysAddr::new(0x80_0000), user_rx())
            .unwrap();
        assert_eq!(
            model.lookup(VirtAddr::new(0x40_0abc)),
            Some(PageMapping {
                virt: VirtAddr::new(0x40_0000),
                phys: PhysAddr::new(0x80_0000),
                flags: user_rx(),
            })
        );
        assert!(model.lookup(VirtAddr::new(0x0000_8000_0000_0000)).is_none());
    }

    #[test]
    fn map_rejects_misalignment() {
        let mut model = PageTableModel::new();
        assert_eq!(
            model.map(VirtAddr::new(0x1001), PhysAddr::new(0x2000), present()),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(0x2001), present()),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(PAGE), present()),
            Ok(())
        );
    }

    #[test]
    fn map_rejects_noncanonical_virtual_address() {
        let mut model = PageTableModel::new();
        assert_eq!(
            model.map(
                VirtAddr::new(0x0000_8000_0000_0000),
                PhysAddr::new(0x1000),
                present()
            ),
            Err(KernelError::NonCanonical)
        );
        assert_eq!(
            model.map(
                VirtAddr::new(0xffff_7fff_ffff_f000),
                PhysAddr::new(0x1000),
                present()
            ),
            Err(KernelError::NonCanonical)
        );
        assert!(model.is_empty());
    }

    #[test]
    fn map_rejects_missing_present_and_user_wx_violations() {
        let mut model = PageTableModel::new();
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(0x2000), PageFlags::NONE),
            Err(KernelError::InvalidRights)
        );
        let user_wx = PageFlags::PRESENT
            .union(PageFlags::USER)
            .union(PageFlags::WRITABLE);
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(0x2000), user_wx),
            Err(KernelError::InvalidRights)
        );

        // Kernel mappings are not subject to the user W^X rule in this model.
        let kernel_w = PageFlags::PRESENT.union(PageFlags::WRITABLE);
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(0x2000), kernel_w),
            Ok(())
        );

        // User modes that satisfy W^X are accepted.
        assert_eq!(
            model.map(VirtAddr::new(0x2000), PhysAddr::new(0x3000), user_rw()),
            Ok(())
        );
        assert_eq!(
            model.map(VirtAddr::new(0x3000), PhysAddr::new(0x4000), user_rx()),
            Ok(())
        );
    }

    #[test]
    fn map_rejects_duplicate_virtual_page() {
        let mut model = PageTableModel::new();
        model
            .map(VirtAddr::new(0x1000), PhysAddr::new(0x2000), present())
            .unwrap();
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(0x3000), present()),
            Err(KernelError::AlreadyManaged)
        );
        assert_eq!(model.len(), 1);
        // Repeating the identical mapping is still rejected.
        assert_eq!(
            model.map(VirtAddr::new(0x1000), PhysAddr::new(0x2000), present()),
            Err(KernelError::AlreadyManaged)
        );
    }

    #[test]
    fn map_rejects_duplicate_physical_page() {
        let mut model = PageTableModel::new();
        model
            .map(VirtAddr::new(0x1000), PhysAddr::new(0x5000), present())
            .unwrap();
        assert_eq!(
            model.map(VirtAddr::new(0x2000), PhysAddr::new(0x5000), present()),
            Err(KernelError::AlreadyManaged)
        );
        assert_eq!(model.len(), 1);
    }

    #[test]
    fn unmap_removes_mapping_and_frees_both_pages() {
        let mut model = PageTableModel::new();
        let virt_a = VirtAddr::new(0x10_0000);
        let virt_b = VirtAddr::new(0x20_0000);
        let virt_c = VirtAddr::new(0x30_0000);
        model.map(virt_a, PhysAddr::new(0x40_0000), present()).unwrap();
        model.map(virt_b, PhysAddr::new(0x50_0000), present()).unwrap();
        model.map(virt_c, PhysAddr::new(0x60_0000), present()).unwrap();

        // Unmap by an address carrying a nonzero page offset.
        assert_eq!(
            model.unmap(VirtAddr::new(0x20_0abc)),
            Ok(PageMapping {
                virt: virt_b,
                phys: PhysAddr::new(0x50_0000),
                flags: present(),
            })
        );
        assert_eq!(model.len(), 2);
        assert!(model.lookup(virt_b).is_none());
        assert!(model.translate(virt_b).is_none());
        assert!(model.lookup(virt_a).is_some());
        assert!(model.lookup(virt_c).is_some());
        assert_eq!(
            model.iter().map(|mapping| mapping.virt_page).collect::<Vec<_>>(),
            vec![virt_a, virt_c]
        );

        // Freed virtual and physical pages can be mapped again.
        assert_eq!(
            model.map(virt_b, PhysAddr::new(0x50_0000), present()),
            Ok(())
        );
        // Unmapping an absent page returns NotAllocated.
        assert_eq!(model.unmap(virt_b), Ok(PageMapping {
            virt: virt_b,
            phys: PhysAddr::new(0x50_0000),
            flags: present(),
        }));
        assert_eq!(model.unmap(virt_b), Err(KernelError::NotAllocated));
    }

    #[test]
    fn unmap_and_protect_reject_noncanonical_addresses() {
        let mut model = PageTableModel::new();
        let bad = VirtAddr::new(0x0000_8000_0000_0000);
        assert_eq!(model.unmap(bad), Err(KernelError::NonCanonical));
        assert_eq!(model.protect(bad, present()), Err(KernelError::NonCanonical));
    }

    #[test]
    fn protect_updates_flags_and_enforces_policy() {
        let mut model = PageTableModel::new();
        let virt = VirtAddr::new(0x10_0000);
        model.map(virt, PhysAddr::new(0x20_0000), user_rw()).unwrap();

        model.protect(virt, user_rx()).unwrap();
        assert_eq!(model.lookup(virt).unwrap().flags, user_rx());
        assert_eq!(
            model.translate(VirtAddr::new(0x10_0123)),
            Some(PhysAddr::new(0x20_0123))
        );

        // Missing PRESENT and user W+X must be rejected without mutating flags.
        assert_eq!(
            model.protect(virt, PageFlags::USER),
            Err(KernelError::InvalidRights)
        );
        let user_wx = PageFlags::PRESENT
            .union(PageFlags::USER)
            .union(PageFlags::WRITABLE);
        assert_eq!(model.protect(virt, user_wx), Err(KernelError::InvalidRights));
        assert_eq!(model.lookup(virt).unwrap().flags, user_rx());

        // A valid kernel mapping update succeeds.
        model.protect(virt, kernel_rw()).unwrap();
        assert_eq!(model.lookup(virt).unwrap().flags, kernel_rw());

        assert_eq!(
            model.protect(VirtAddr::new(0x99_0000), present()),
            Err(KernelError::NotAllocated)
        );
    }

    #[test]
    fn capacity_exhaustion_rejects_extra_mapping() {
        let mut model = PageTableModel::new();
        for index in 0..MAX_MAPPINGS as u64 {
            let virt = VirtAddr::new((index + 1) * PAGE);
            let phys = PhysAddr::new((index + 1) * PAGE);
            model.map(virt, phys, present()).unwrap();
        }
        assert_eq!(model.len(), MAX_MAPPINGS);
        assert_eq!(model.iter().count(), MAX_MAPPINGS);
        assert_eq!(
            model.map(
                VirtAddr::new((MAX_MAPPINGS as u64 + 1) * PAGE),
                PhysAddr::new((MAX_MAPPINGS as u64 + 1) * PAGE),
                present()
            ),
            Err(KernelError::CapacityExceeded)
        );
        assert_eq!(model.len(), MAX_MAPPINGS);

        // Freeing one slot allows one more mapping.
        model
            .unmap(VirtAddr::new(PAGE))
            .expect("first mapping should exist");
        assert_eq!(
            model.map(
                VirtAddr::new((MAX_MAPPINGS as u64 + 1) * PAGE),
                PhysAddr::new((MAX_MAPPINGS as u64 + 1) * PAGE),
                present()
            ),
            Ok(())
        );
        assert_eq!(model.len(), MAX_MAPPINGS);
    }

    #[test]
    fn stored_indices_match_index_helpers() {
        let mut model = PageTableModel::new();
        let virt = VirtAddr::new(0x0000_7fff_ffff_f000);
        let phys = PhysAddr::new(0x0000_0000_1234_5000);
        model.map(virt, phys, kernel_rw()).unwrap();
        let mapping = *model.iter().next().unwrap();
        assert_eq!(mapping.virt_page, virt);
        assert_eq!(mapping.phys_page, phys);
        assert_eq!(mapping.flags, kernel_rw());
        assert_eq!(mapping.pml4, 255);
        assert_eq!(mapping.pdpt, 511);
        assert_eq!(mapping.pd, 511);
        assert_eq!(mapping.pt, 511);
        assert_eq!(mapping.pml4 as usize, pml4_index(virt));
        assert_eq!(mapping.pdpt as usize, pdpt_index(virt));
        assert_eq!(mapping.pd as usize, pd_index(virt));
        assert_eq!(mapping.pt as usize, pt_index(virt));
    }

    #[test]
    fn translate_is_overflow_safe_at_physical_address_limit() {
        let mut model = PageTableModel::new();
        let max_page = 0xffff_ffff_ffff_f000_u64;
        model
            .map(
                VirtAddr::new(0x1000),
                PhysAddr::new(max_page),
                kernel_rw(),
            )
            .unwrap();
        // An aligned page plus any page offset fits in u64.
        assert_eq!(
            model.translate(VirtAddr::new(0x1000)),
            Some(PhysAddr::new(max_page))
        );
        assert_eq!(
            model.translate(VirtAddr::new(0x1fff)),
            Some(PhysAddr::new(u64::MAX))
        );

        // Defensive check: translate must not wrap even if an internal entry
        // somehow held a non-page-aligned physical address.
        let virt = VirtAddr::new(0x2000);
        model.entries[model.len] = Some(Mapping {
            virt_page: virt,
            phys_page: PhysAddr::new(u64::MAX),
            flags: kernel_rw(),
            pml4: pml4_index(virt) as u16,
            pdpt: pdpt_index(virt) as u16,
            pd: pd_index(virt) as u16,
            pt: pt_index(virt) as u16,
        });
        model.len += 1;
        assert_eq!(model.translate(virt), Some(PhysAddr::new(u64::MAX)));
        assert_eq!(model.translate(VirtAddr::new(0x2001)), None);
    }
}
