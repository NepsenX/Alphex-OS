//! Allocation-free x86_64 user page-table entry helpers.
//!
//! These helpers construct and validate 64-bit x86_64 paging entries for the
//! user virtual-address window `[USER_WINDOW_START, USER_WINDOW_END)`. They do
//! not touch hardware page tables; architecture code uses them when building
//! real tables for user address spaces.
//!
//! Policy summary:
//! - Virtual and physical addresses must be 4 KiB aligned.
//! - Physical address `0` is never valid for a mapping or table pointer.
//! - Physical addresses must fit the 52-bit PTE address field.
//! - User mappings must satisfy W^X (`writable` and `executable` are exclusive).

/// Native page size in bytes.
pub const PAGE_SIZE: u64 = 4096;

/// First byte of the user virtual-address window (inclusive).
pub const USER_WINDOW_START: u64 = 0x20_0000;

/// First byte past the user virtual-address window (exclusive).
pub const USER_WINDOW_END: u64 = 0x40_0000;

/// Present bit.
pub const PTE_PRESENT: u64 = 1;
/// Writable bit.
pub const PTE_WRITABLE: u64 = 1 << 1;
/// User-accessible bit.
pub const PTE_USER: u64 = 1 << 2;
/// Page-size bit (large page when set in an intermediate entry).
pub const PTE_PS: u64 = 1 << 7;
/// No-execute bit.
pub const PTE_NX: u64 = 1 << 63;
/// Physical address field of a 4 KiB page-table entry (bits 51..12).
pub const PTE_ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;

/// Errors returned by user virtual-memory validation helpers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserVmError {
    /// A virtual or physical address is not 4 KiB aligned.
    Unaligned,
    /// A virtual address is outside the user window, or a physical address is zero.
    OutOfWindow,
    /// A physical address does not fit the PTE address field.
    Overflow,
    /// A mapping requested both writable and executable permissions.
    WxViolation,
}

const PAGE_MASK: u64 = PAGE_SIZE - 1;

/// Check that `phys` is a usable 4 KiB physical page base for a PTE.
fn check_phys(phys: u64) -> Result<u64, UserVmError> {
    if phys & PAGE_MASK != 0 {
        return Err(UserVmError::Unaligned);
    }
    if phys == 0 {
        return Err(UserVmError::OutOfWindow);
    }
    if phys & !PTE_ADDR_MASK != 0 {
        return Err(UserVmError::Overflow);
    }
    Ok(phys & PTE_ADDR_MASK)
}

/// Intermediate page-table entry pointing at the next table (PML4E/PDPTE/PDE).
///
/// Rejects unaligned, zero, or out-of-range physical addresses; returns
/// `next_table_phys | PRESENT | WRITABLE | (USER if user)`.
pub fn table_entry(next_table_phys: u64, user: bool) -> Result<u64, UserVmError> {
    let addr = check_phys(next_table_phys)?;
    let mut entry = addr | PTE_PRESENT | PTE_WRITABLE;
    if user {
        entry |= PTE_USER;
    }
    Ok(entry)
}

/// 4 KiB user leaf PTE mapping `phys`.
///
/// Rejects unaligned, zero, or out-of-range physical addresses and rejects
/// `writable && executable` with [`UserVmError::WxViolation`]. Sets
/// `PRESENT | USER`, `WRITABLE` if `writable`, and `NX` when not executable.
pub fn user_leaf_pte(phys: u64, writable: bool, executable: bool) -> Result<u64, UserVmError> {
    let addr = check_phys(phys)?;
    if writable && executable {
        return Err(UserVmError::WxViolation);
    }
    let mut entry = addr | PTE_PRESENT | PTE_USER;
    if writable {
        entry |= PTE_WRITABLE;
    }
    if !executable {
        entry |= PTE_NX;
    }
    Ok(entry)
}

/// True iff `va` is page-aligned and inside `[USER_WINDOW_START, USER_WINDOW_END)`.
pub const fn is_user_page(va: u64) -> bool {
    (va & PAGE_MASK) == 0 && va >= USER_WINDOW_START && va < USER_WINDOW_END
}

/// Decomposes a leaf PTE into `(present, writable, user, executable)`,
/// where `executable` is true iff the NX bit is clear.
pub const fn leaf_permissions(pte: u64) -> (bool, bool, bool, bool) {
    (
        (pte & PTE_PRESENT) != 0,
        (pte & PTE_WRITABLE) != 0,
        (pte & PTE_USER) != 0,
        (pte & PTE_NX) == 0,
    )
}

/// Physical-address bits above the 52-bit PTE address field (bits 52..62).
/// Bit 63 is [`PTE_NX`] and is not part of the address field.
const PTE_ADDR_OVERFLOW_MASK: u64 = 0x7ff0_0000_0000_0000;

/// Physical frame base of a present, user-accessible 4 KiB leaf PTE.
///
/// Returns `Some(phys)` only when:
/// - `PTE_PRESENT` and `PTE_USER` are set,
/// - `PTE_PS` is clear (a huge-page entry is not a 4 KiB leaf),
/// - no address bits above [`PTE_ADDR_MASK`] are set,
/// - the extracted physical address is 4 KiB aligned and non-zero.
///
/// The returned address is the page-aligned physical frame base with all
/// permission and status bits cleared. Malformed or non-leaf entries return
/// `None` so callers never hand an invalid address to the frame allocator.
pub const fn leaf_frame(pte: u64) -> Option<u64> {
    if (pte & (PTE_PRESENT | PTE_USER)) != (PTE_PRESENT | PTE_USER) {
        return None;
    }
    if (pte & PTE_PS) != 0 || (pte & PTE_ADDR_OVERFLOW_MASK) != 0 {
        return None;
    }
    let phys = pte & PTE_ADDR_MASK;
    if phys == 0 || (phys & PAGE_MASK) != 0 {
        return None;
    }
    Some(phys)
}

/// True iff `pte` describes a present writable, executable (NX clear) page:
/// `PRESENT | WRITABLE` with `NX` clear. Used to audit W^X violations.
pub const fn is_writable_executable(pte: u64) -> bool {
    (pte & PTE_PRESENT) != 0 && (pte & PTE_WRITABLE) != 0 && (pte & PTE_NX) == 0
}

/// True iff `pte` is a present, user-accessible, executable-only leaf:
/// `PRESENT | USER`, `WRITABLE` clear, `NX` clear.
///
/// Matches the encoding produced by [`user_leaf_pte`] with
/// `writable = false, executable = true`.
pub const fn is_executable_only(pte: u64) -> bool {
    (pte & (PTE_PRESENT | PTE_USER)) == (PTE_PRESENT | PTE_USER)
        && (pte & PTE_WRITABLE) == 0
        && (pte & PTE_NX) == 0
}

/// True iff `pte` is a present, user-accessible, writable non-executable leaf:
/// `PRESENT | USER | WRITABLE | NX`.
///
/// Matches the encoding produced by [`user_leaf_pte`] with
/// `writable = true, executable = false`.
pub const fn is_writable_nonexec(pte: u64) -> bool {
    (pte & (PTE_PRESENT | PTE_USER | PTE_WRITABLE | PTE_NX))
        == (PTE_PRESENT | PTE_USER | PTE_WRITABLE | PTE_NX)
}

/// Page-table (level 1) index for a page-aligned virtual address in the user window.
///
/// Returns `Some(index)` with `index` in `0..512` when [`is_user_page`] holds;
/// otherwise returns `None`. User-window addresses are canonical low-half
/// x86_64 addresses, so no separate canonicality check is required.
pub const fn pte_index(va: u64) -> Option<usize> {
    if !is_user_page(va) {
        return None;
    }
    Some(((va >> 12) & 0x1ff) as usize)
}

/// Checks whether a proposed x86_64 user page mapping of `phys` at `va` is valid:
/// page-aligned both, `va` in the user window, `phys` aligned, non-zero and
/// within the PTE address field, and W^X satisfied.
pub fn validate_user_mapping(
    va: u64,
    phys: u64,
    writable: bool,
    executable: bool,
) -> Result<(), UserVmError> {
    if va & PAGE_MASK != 0 || phys & PAGE_MASK != 0 {
        return Err(UserVmError::Unaligned);
    }
    if !is_user_page(va) {
        return Err(UserVmError::OutOfWindow);
    }
    check_phys(phys)?;
    if writable && executable {
        return Err(UserVmError::WxViolation);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_entry_kernel_sets_present_and_writable_only() {
        let entry = table_entry(0x10_0000, false).unwrap();
        assert_eq!(entry, 0x10_0000 | PTE_PRESENT | PTE_WRITABLE);
        assert_eq!(entry & PTE_USER, 0);
        assert_eq!(entry & PTE_NX, 0);
        assert_eq!(entry & PTE_PS, 0);
        assert_eq!(entry & PTE_ADDR_MASK, 0x10_0000);
    }

    #[test]
    fn table_entry_user_sets_user_bit() {
        let entry = table_entry(0x20_0000, true).unwrap();
        assert_eq!(entry, 0x20_0000 | PTE_PRESENT | PTE_WRITABLE | PTE_USER);
        assert_eq!(entry & PTE_NX, 0);
        assert_eq!(entry & PTE_PS, 0);
    }

    #[test]
    fn table_entry_rejects_zero_unaligned_and_overflow() {
        assert_eq!(table_entry(0, true), Err(UserVmError::OutOfWindow));
        assert_eq!(table_entry(0x1001, true), Err(UserVmError::Unaligned));
        assert_eq!(table_entry(0xfff, false), Err(UserVmError::Unaligned));
        assert_eq!(
            table_entry(0x0010_0000_0000_0000, true),
            Err(UserVmError::Overflow)
        );
        assert_eq!(
            table_entry(0x8000_0000_0000_0000, false),
            Err(UserVmError::Overflow)
        );
        // Last representable physical page is accepted and preserved.
        let top = table_entry(PTE_ADDR_MASK, true).unwrap();
        assert_eq!(top & PTE_ADDR_MASK, PTE_ADDR_MASK);
    }

    #[test]
    fn leaf_pte_rx_sets_present_user_only() {
        let pte = user_leaf_pte(0x30_0000, false, true).unwrap();
        assert_eq!(pte, 0x30_0000 | PTE_PRESENT | PTE_USER);
        assert_eq!(pte & PTE_WRITABLE, 0);
        assert_eq!(pte & PTE_NX, 0);
        assert_eq!(leaf_permissions(pte), (true, false, true, true));
    }

    #[test]
    fn leaf_pte_read_only_sets_nx() {
        let pte = user_leaf_pte(0x30_0000, false, false).unwrap();
        assert_eq!(pte, 0x30_0000 | PTE_PRESENT | PTE_USER | PTE_NX);
        assert_eq!(pte & PTE_WRITABLE, 0);
        assert_ne!(pte & PTE_NX, 0);
        assert_eq!(leaf_permissions(pte), (true, false, true, false));
    }

    #[test]
    fn leaf_pte_rw_sets_writable_and_nx() {
        let pte = user_leaf_pte(0x30_0000, true, false).unwrap();
        assert_eq!(
            pte,
            0x30_0000 | PTE_PRESENT | PTE_USER | PTE_WRITABLE | PTE_NX
        );
        assert_ne!(pte & PTE_WRITABLE, 0);
        assert_ne!(pte & PTE_NX, 0);
        assert_eq!(leaf_permissions(pte), (true, true, true, false));
    }

    #[test]
    fn leaf_pte_rejects_wx_violation() {
        assert_eq!(
            user_leaf_pte(0x30_0000, true, true),
            Err(UserVmError::WxViolation)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, 0x1000, true, true),
            Err(UserVmError::WxViolation)
        );
    }

    #[test]
    fn leaf_pte_rejects_invalid_phys() {
        assert_eq!(user_leaf_pte(0, false, true), Err(UserVmError::OutOfWindow));
        assert_eq!(
            user_leaf_pte(0x1001, false, true),
            Err(UserVmError::Unaligned)
        );
        assert_eq!(
            user_leaf_pte(0x0010_0000_0000_0000, true, false),
            Err(UserVmError::Overflow)
        );
        // Highest encodable page is accepted.
        let pte = user_leaf_pte(PTE_ADDR_MASK, true, false).unwrap();
        assert_eq!(pte & PTE_ADDR_MASK, PTE_ADDR_MASK);
    }

    #[test]
    fn leaf_permissions_roundtrips_all_permission_combinations() {
        for writable in [false, true] {
            for executable in [false, true] {
                if writable && executable {
                    continue;
                }
                let pte = user_leaf_pte(0x20_0000, writable, executable).unwrap();
                assert_eq!(
                    leaf_permissions(pte),
                    (true, writable, true, executable),
                    "writable={writable} executable={executable}"
                );
            }
        }
    }

    #[test]
    fn leaf_permissions_decodes_foreign_pte_bits() {
        assert_eq!(leaf_permissions(0), (false, false, false, true));
        assert_eq!(leaf_permissions(PTE_PRESENT), (true, false, false, true));
        assert_eq!(
            leaf_permissions(PTE_PRESENT | PTE_WRITABLE | PTE_USER | PTE_NX),
            (true, true, true, false)
        );
        assert_eq!(
            leaf_permissions(PTE_PRESENT | PTE_USER | PTE_PS),
            (true, false, true, true)
        );
    }

    #[test]
    fn is_user_page_checks_alignment_and_window_bounds() {
        assert!(is_user_page(USER_WINDOW_START));
        assert!(is_user_page(USER_WINDOW_START + PAGE_SIZE));
        assert!(is_user_page(USER_WINDOW_END - PAGE_SIZE));
        assert!(!is_user_page(USER_WINDOW_START - PAGE_SIZE));
        assert!(!is_user_page(USER_WINDOW_END));
        assert!(!is_user_page(USER_WINDOW_END + PAGE_SIZE));
        assert!(!is_user_page(0));
        assert!(!is_user_page(USER_WINDOW_START + 1));
        assert!(!is_user_page(USER_WINDOW_END - 1));
        assert!(!is_user_page(u64::MAX));
    }

    #[test]
    fn validate_user_mapping_accepts_valid_pages() {
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, 0x1000, false, true),
            Ok(())
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, 0x1000, false, false),
            Ok(())
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_END - PAGE_SIZE, 0x40_0000, true, false),
            Ok(())
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_END - PAGE_SIZE, PTE_ADDR_MASK, false, true),
            Ok(())
        );
    }

    #[test]
    fn validate_user_mapping_rejects_alignment_and_zero_phys() {
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START + 1, 0x1000, false, true),
            Err(UserVmError::Unaligned)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, 0x1001, false, true),
            Err(UserVmError::Unaligned)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, 0, false, true),
            Err(UserVmError::OutOfWindow)
        );
    }

    #[test]
    fn validate_user_mapping_rejects_out_of_window() {
        assert_eq!(
            validate_user_mapping(0, 0x1000, false, true),
            Err(UserVmError::OutOfWindow)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START - PAGE_SIZE, 0x1000, false, true),
            Err(UserVmError::OutOfWindow)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_END, 0x1000, false, true),
            Err(UserVmError::OutOfWindow)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_END + PAGE_SIZE, 0x1000, false, true),
            Err(UserVmError::OutOfWindow)
        );
        assert_eq!(
            validate_user_mapping(u64::MAX & !PAGE_MASK, 0x1000, false, true),
            Err(UserVmError::OutOfWindow)
        );
    }

    #[test]
    fn validate_user_mapping_rejects_phys_overflow() {
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, 0x0010_0000_0000_0000, false, true),
            Err(UserVmError::Overflow)
        );
        assert_eq!(
            validate_user_mapping(USER_WINDOW_START, u64::MAX & !PAGE_MASK, true, false),
            Err(UserVmError::Overflow)
        );
    }

    #[test]
    fn leaf_frame_returns_phys_for_present_user_leaf() {
        let pte = user_leaf_pte(0x1234_5000, false, true).unwrap();
        assert_eq!(leaf_frame(pte), Some(0x1234_5000));
        let pte = user_leaf_pte(0x2345_6000, true, false).unwrap();
        assert_eq!(leaf_frame(pte), Some(0x2345_6000));
        // Status bits such as accessed/dirty/global are ignored.
        let pte = user_leaf_pte(0x3000_0000, false, false).unwrap()
            | (1 << 5)
            | (1 << 6)
            | (1 << 8);
        assert_eq!(leaf_frame(pte), Some(0x3000_0000));
        // Highest encodable physical page is preserved.
        assert_eq!(
            leaf_frame(PTE_ADDR_MASK | PTE_PRESENT | PTE_USER),
            Some(PTE_ADDR_MASK)
        );
    }

    #[test]
    fn leaf_frame_rejects_absent_kernel_only_and_zero_address_entries() {
        assert_eq!(leaf_frame(0), None);
        // Present but not user.
        assert_eq!(leaf_frame(0x1000 | PTE_PRESENT), None);
        assert_eq!(leaf_frame(0x1000 | PTE_PRESENT | PTE_WRITABLE), None);
        // User but not present.
        assert_eq!(leaf_frame(0x1000 | PTE_USER), None);
        assert_eq!(leaf_frame(0x1000 | PTE_USER | PTE_WRITABLE), None);
        // Present and user but physical address field is zero.
        assert_eq!(leaf_frame(PTE_PRESENT | PTE_USER), None);
        assert_eq!(leaf_frame(PTE_PRESENT | PTE_USER | PTE_WRITABLE | PTE_NX), None);
        // Kernel intermediate-table style entry (no USER) is not a leaf frame.
        assert_eq!(leaf_frame(table_entry(0x10_0000, false).unwrap()), None);
    }

    #[test]
    fn leaf_frame_rejects_huge_ps_and_out_of_range_address_bits() {
        let base = 0x2000_0000 | PTE_PRESENT | PTE_USER | PTE_WRITABLE | PTE_NX;
        assert_eq!(leaf_frame(base), Some(0x2000_0000));
        // PS marks a huge page, not a 4 KiB leaf.
        assert_eq!(leaf_frame(base | PTE_PS), None);
        // Address bits above the 52-bit PTE address field are invalid.
        assert_eq!(leaf_frame(base | (1 << 52)), None);
        assert_eq!(leaf_frame(base | (1 << 62)), None);
        // NX is valid and is not treated as an overflow address bit.
        assert_eq!(leaf_frame(base | PTE_NX), Some(0x2000_0000));
        // Low status/flag bits (PWT, PCD, A, D) do not perturb the frame base.
        assert_eq!(
            leaf_frame(0x2000_0000 | PTE_PRESENT | PTE_USER | 0x06e),
            Some(0x2000_0000)
        );
    }

    #[test]
    fn wx_audit_predicates_cover_rx_r_rw_nx_wx_absent_and_kernel() {
        let rx = user_leaf_pte(0x3000_0000, false, true).unwrap();
        let ro = user_leaf_pte(0x3000_0000, false, false).unwrap();
        let rw = user_leaf_pte(0x3000_0000, true, false).unwrap();
        let wx_user = 0x3000_0000 | PTE_PRESENT | PTE_USER | PTE_WRITABLE;
        let wx_kernel = 0x3000_0000 | PTE_PRESENT | PTE_WRITABLE;

        assert!(!is_writable_executable(rx));
        assert!(!is_writable_executable(ro));
        assert!(!is_writable_executable(rw));
        assert!(is_writable_executable(wx_user));
        assert!(is_writable_executable(wx_kernel));
        assert!(!is_writable_executable(0));
        assert!(!is_writable_executable(PTE_PRESENT));
        assert!(!is_writable_executable(PTE_WRITABLE));

        assert!(is_executable_only(rx));
        assert!(!is_executable_only(ro));
        assert!(!is_executable_only(rw));
        assert!(!is_executable_only(wx_user));
        assert!(!is_executable_only(wx_kernel));
        assert!(!is_executable_only(0));
        assert!(!is_executable_only(0x3000_0000 | PTE_PRESENT));
        assert!(!is_executable_only(0x3000_0000 | PTE_PRESENT | PTE_USER | PTE_WRITABLE));

        assert!(is_writable_nonexec(rw));
        assert!(!is_writable_nonexec(rx));
        assert!(!is_writable_nonexec(ro));
        assert!(!is_writable_nonexec(wx_user));
        assert!(!is_writable_nonexec(wx_kernel));
        assert!(!is_writable_nonexec(0));
        assert!(!is_writable_nonexec(0x3000_0000 | PTE_PRESENT | PTE_WRITABLE | PTE_NX));
        assert!(!is_writable_nonexec(0x3000_0000 | PTE_USER | PTE_WRITABLE | PTE_NX));

        // Kernel-only executable entries are not user executable-only.
        let kernel_rx = 0x3000_0000 | PTE_PRESENT;
        assert!(!is_executable_only(kernel_rx));
    }

    #[test]
    fn wx_predicates_match_user_leaf_pte_outputs() {
        for (writable, executable) in [(false, true), (false, false), (true, false)] {
            let pte = user_leaf_pte(USER_WINDOW_START, writable, executable).unwrap();
            assert_eq!(leaf_frame(pte), Some(USER_WINDOW_START));
            assert!(!is_writable_executable(pte));
            assert_eq!(is_executable_only(pte), !writable && executable);
            assert_eq!(is_writable_nonexec(pte), writable && !executable);
        }
    }

    #[test]
    fn pte_index_maps_user_window_pages_into_0_512() {
        assert_eq!(pte_index(USER_WINDOW_START), Some(0));
        assert_eq!(pte_index(USER_WINDOW_START + PAGE_SIZE), Some(1));
        assert_eq!(pte_index(USER_WINDOW_START + 511 * PAGE_SIZE), Some(511));
        assert_eq!(pte_index(USER_WINDOW_END - PAGE_SIZE), Some(511));
        assert_eq!(pte_index(0), None);
        assert_eq!(pte_index(USER_WINDOW_START + 1), None);
        assert_eq!(pte_index(USER_WINDOW_END), None);
        assert_eq!(pte_index(u64::MAX), None);
        for va in (USER_WINDOW_START..USER_WINDOW_END).step_by(PAGE_SIZE as usize) {
            let index = pte_index(va).unwrap();
            assert!(index < 512, "va={va:#x} index={index}");
        }
    }
}
