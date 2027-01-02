//! Allocation-free model of per-process user virtual memory management.
//!
//! This module is a host-tested software model for future demand paging,
//! copy-on-write (COW), `brk` and anonymous `mmap` support. It never touches
//! hardware page tables and is not yet wired into `kernel/alphex-boot`.
//!
//! The model works over a bounded user virtual-address window that matches the
//! window defined by [`crate::uservm`] (`[USER_WINDOW_START, USER_WINDOW_END)`).
//! Every virtual page in that window has a fixed-size state entry, and physical
//! pages come from a fixed-capacity [`FramePool`] with reference counts.
//!
//! Scope and honest limitations:
//! - Page contents are not stored. Frames only track reference counts and
//!   whether they are still zero-filled; COW copies model ownership and
//!   protection updates, not byte copying.
//! - Reserve/unmap/brk/mmap operate on whole page-aligned ranges inside the
//!   bounded user window.
//! - Partial `munmap` is supported naturally because state is tracked per page.
//! - `fork` shares present frames and downgrades writable mappings to
//!   read-only COW mappings for both parent and child.
//! - The heap is a bounded `brk` range whose pages are reserved lazily and
//!   demand-zero faulted; growing after a shrink always yields fresh zeroed
//!   frames.
//! - All structures have fixed capacity; there is no heap allocation and no
//!   `unsafe` code.

use crate::paging::PageFlags;
use crate::{PhysAddr, PAGE_SIZE as KERNEL_PAGE_SIZE};

/// Native page size used by this model (matches the kernel page size).
pub const USER_PAGE_SIZE: u64 = KERNEL_PAGE_SIZE as u64;

/// First byte of the user virtual-address window (inclusive).
///
/// Matches [`crate::uservm::USER_WINDOW_START`].
pub const USER_WINDOW_START: u64 = crate::uservm::USER_WINDOW_START;

/// First byte past the user virtual-address window (exclusive).
///
/// Matches [`crate::uservm::USER_WINDOW_END`].
pub const USER_WINDOW_END: u64 = crate::uservm::USER_WINDOW_END;

/// Size of the user virtual-address window in bytes.
pub const USER_WINDOW_SIZE: u64 = USER_WINDOW_END - USER_WINDOW_START;

/// Number of 4 KiB virtual pages in the user window.
pub const USER_PAGE_COUNT: usize = (USER_WINDOW_SIZE / USER_PAGE_SIZE) as usize;

/// Maximum number of physical frames tracked by [`FramePool`].
pub const MAX_FRAMES: usize = 1024;

/// Errors returned by user virtual-memory operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserMmError {
    /// A virtual address or length is not page-aligned where required.
    Unaligned,
    /// A range or address lies outside the bounded user window.
    OutOfWindow,
    /// Address arithmetic (`addr + len`) overflowed.
    Overflow,
    /// A range operation was given a zero length.
    EmptyRange,
    /// A range is larger than the whole user window.
    TooLarge,
    /// A mapping range overlaps an existing mapping or reserved region.
    Overlap,
    /// No mapping exists for the requested page or range.
    NotMapped,
    /// The access violates the page permissions (including W^X faults).
    ProtectionFault,
    /// A permission request is invalid (for example writable and executable).
    WxViolation,
    /// No physical frame is available in the [`FramePool`].
    OutOfMemory,
    /// `brk` was asked to shrink below the heap start.
    BelowHeapStart,
    /// `brk` was asked to grow beyond the heap maximum.
    AboveHeapMax,
    /// The configured heap bounds are invalid.
    InvalidHeapBounds,
    /// The operation attempted to unmap or overwrite a heap page.
    HeapPage,
    /// A [`FrameId`] is out of range for the frame pool.
    InvalidFrame,
    /// A frame reference count was decremented or retained while free.
    RefcountUnderflow,
    /// Retaining a frame would overflow its reference count.
    RefcountOverflow,
    /// A direct single-owner free was attempted on an already free frame.
    DoubleFree,
    /// A direct single-owner free was attempted on a shared frame.
    FrameStillReferenced,
}

/// Page permission bits (R/W/X; NX is the absence of [`Perms::EXEC`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Perms(u8);

impl Perms {
    /// No access permitted (PROT_NONE analogue).
    pub const NONE: Self = Self(0);
    /// Readable.
    pub const READ: Self = Self(1 << 0);
    /// Writable.
    pub const WRITE: Self = Self(1 << 1);
    /// Executable (NX clear).
    pub const EXEC: Self = Self(1 << 2);
    /// Read-only, non-executable.
    pub const RO: Self = Self(1);
    /// Read + write, non-executable.
    pub const RW: Self = Self(1 | 2);
    /// Read + execute, non-writable.
    pub const RX: Self = Self(1 | 4);

    /// Combine permission bits.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Remove permission bits.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// True when all bits in `required` are present.
    pub const fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    /// Raw permission bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// True when the permissions satisfy W^X (never writable and executable).
    pub const fn is_valid_wx(self) -> bool {
        !(self.contains(Self::WRITE) && self.contains(Self::EXEC))
    }

    /// Validation hook for page permissions: rejects W^X violations.
    pub fn validate(self) -> Result<Self, UserMmError> {
        if self.is_valid_wx() {
            Ok(self)
        } else {
            Err(UserMmError::WxViolation)
        }
    }

    /// Convert validated page permissions into [`PageFlags`].
    pub fn to_page_flags(self) -> Result<PageFlags, UserMmError> {
        self.validate()?;
        let mut flags = PageFlags::PRESENT.union(PageFlags::USER);
        if self.contains(Self::WRITE) {
            flags = flags.union(PageFlags::WRITABLE);
        }
        if !self.contains(Self::EXEC) {
            flags = flags.union(PageFlags::NO_EXECUTE);
        }
        Ok(flags)
    }
}

/// Memory access kind used for page-fault and buffer validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
    Execute,
}

impl Access {
    /// Permission bit required for this access.
    pub const fn required_perm(self) -> Perms {
        match self {
            Self::Read => Perms::READ,
            Self::Write => Perms::WRITE,
            Self::Execute => Perms::EXEC,
        }
    }
}

/// Kind of anonymous virtual region backing a page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionKind {
    /// Program heap managed by `brk`.
    Heap,
    /// Anonymous `mmap` reservation.
    Mmap,
}

/// Physical frame identifier inside a [`FramePool`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct FrameId(usize);

impl FrameId {
    /// Construct a frame id from a raw frame index.
    pub const fn from_raw(raw: usize) -> Self {
        Self(raw)
    }

    /// Raw frame index.
    pub const fn raw(self) -> usize {
        self.0
    }

    /// Page-aligned physical address represented by this frame id.
    pub fn phys_addr(self) -> Option<PhysAddr> {
        let bytes = (self.0 as u64).checked_mul(USER_PAGE_SIZE)?;
        Some(PhysAddr::new(bytes))
    }
}

/// Fixed-capacity physical frame pool with reference counts.
///
/// Reference count `0` means the frame is free. `allocate` initializes a frame
/// with reference count `1` and marks it zero-filled. `retain` shares a frame
/// and `release` drops one reference. A direct single-owner `free` is provided
/// as a stricter check and refuses shared or already-free frames.
#[derive(Debug, Eq, PartialEq)]
pub struct FramePool {
    refcounts: [u16; MAX_FRAMES],
    zeroed: [bool; MAX_FRAMES],
    next_hint: usize,
    allocated: usize,
}

impl FramePool {
    /// Create an empty frame pool.
    pub const fn new() -> Self {
        Self {
            refcounts: [0; MAX_FRAMES],
            zeroed: [false; MAX_FRAMES],
            next_hint: 0,
            allocated: 0,
        }
    }

    /// Maximum number of frames the pool can track.
    pub const fn capacity(&self) -> usize {
        MAX_FRAMES
    }

    /// Number of frames currently allocated (free frames excluded).
    pub const fn allocated_frames(&self) -> usize {
        self.allocated
    }

    fn index(&self, frame: FrameId) -> Result<usize, UserMmError> {
        if frame.0 >= MAX_FRAMES {
            Err(UserMmError::InvalidFrame)
        } else {
            Ok(frame.0)
        }
    }

    /// Allocate a zero-filled frame with reference count `1`.
    pub fn allocate(&mut self) -> Result<FrameId, UserMmError> {
        for offset in 0..MAX_FRAMES {
            let index = (self.next_hint + offset) % MAX_FRAMES;
            if self.refcounts[index] == 0 {
                self.refcounts[index] = 1;
                self.zeroed[index] = true;
                self.allocated += 1;
                self.next_hint = (index + 1) % MAX_FRAMES;
                return Ok(FrameId(index));
            }
        }
        Err(UserMmError::OutOfMemory)
    }

    /// Reference count of `frame` (`0` means free).
    pub fn refcount(&self, frame: FrameId) -> Result<u16, UserMmError> {
        Ok(self.refcounts[self.index(frame)?])
    }

    /// True when `frame` is allocated and still zero-filled.
    pub fn is_zeroed(&self, frame: FrameId) -> Result<bool, UserMmError> {
        let index = self.index(frame)?;
        if self.refcounts[index] == 0 {
            return Err(UserMmError::RefcountUnderflow);
        }
        Ok(self.zeroed[index])
    }

    /// Add one reference to an allocated frame (COW/fork sharing).
    pub fn retain(&mut self, frame: FrameId) -> Result<(), UserMmError> {
        let index = self.index(frame)?;
        let count = self.refcounts[index];
        if count == 0 {
            return Err(UserMmError::RefcountUnderflow);
        }
        if count == u16::MAX {
            return Err(UserMmError::RefcountOverflow);
        }
        self.refcounts[index] = count + 1;
        Ok(())
    }

    /// Drop one reference from `frame`.
    ///
    /// Returns `Ok(true)` when the reference count reached zero and the frame
    /// was freed, or `Ok(false)` when references remain.
    pub fn release(&mut self, frame: FrameId) -> Result<bool, UserMmError> {
        let index = self.index(frame)?;
        let count = self.refcounts[index];
        if count == 0 {
            return Err(UserMmError::RefcountUnderflow);
        }
        let next = count - 1;
        self.refcounts[index] = next;
        if next == 0 {
            self.zeroed[index] = false;
            self.allocated -= 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Free a frame that must be owned by exactly one reference.
    ///
    /// Rejects already-free frames with [`UserMmError::DoubleFree`] and shared
    /// frames with [`UserMmError::FrameStillReferenced`].
    pub fn free(&mut self, frame: FrameId) -> Result<(), UserMmError> {
        let index = self.index(frame)?;
        match self.refcounts[index] {
            0 => Err(UserMmError::DoubleFree),
            1 => {
                self.refcounts[index] = 0;
                self.zeroed[index] = false;
                self.allocated -= 1;
                Ok(())
            }
            _ => Err(UserMmError::FrameStillReferenced),
        }
    }

    fn clear_zeroed(&mut self, frame: FrameId) -> Result<(), UserMmError> {
        let index = self.index(frame)?;
        if self.refcounts[index] == 0 {
            return Err(UserMmError::RefcountUnderflow);
        }
        self.zeroed[index] = false;
        Ok(())
    }

    fn copy_zeroed_state(&mut self, from: FrameId, to: FrameId) -> Result<(), UserMmError> {
        let from_index = self.index(from)?;
        let to_index = self.index(to)?;
        if self.refcounts[from_index] == 0 || self.refcounts[to_index] == 0 {
            return Err(UserMmError::RefcountUnderflow);
        }
        self.zeroed[to_index] = self.zeroed[from_index];
        Ok(())
    }
}

impl Default for FramePool {
    fn default() -> Self {
        Self::new()
    }
}

/// Snapshot of one virtual page's state for inspection and tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageStatus {
    Unmapped,
    Reserved {
        perms: Perms,
        kind: RegionKind,
    },
    Present {
        frame: FrameId,
        perms: Perms,
        cow: bool,
        kind: RegionKind,
    },
}

impl PageStatus {
    /// True when the page is currently mapped (reserved or present).
    pub const fn is_mapped(self) -> bool {
        !matches!(self, Self::Unmapped)
    }

    /// True when the page is present in a physical frame.
    pub const fn is_present(self) -> bool {
        matches!(self, Self::Present { .. })
    }

    /// Logical access check; a read-only COW page logically allows writes and
    /// will copy on the next write fault.
    pub const fn allows_access(self, access: Access) -> bool {
        let required = access.required_perm();
        match self {
            Self::Unmapped => false,
            Self::Reserved { perms, .. } => perms.contains(required),
            Self::Present { perms, cow, .. } => {
                perms.contains(required)
                    || (matches!(access, Access::Write) && cow && perms.contains(Perms::READ))
            }
        }
    }
}

/// Result of modelling a CPU access/page fault.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FaultOutcome {
    /// Page was already present and the access was permitted.
    AlreadyPresent { frame: FrameId },
    /// A reserved anonymous page was backed by a fresh zero-filled frame.
    DemandZero { frame: FrameId },
    /// A COW write fault produced a private frame and restored write access.
    CowCopied {
        old_frame: FrameId,
        new_frame: FrameId,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PageEntry {
    Unmapped,
    Reserved {
        perms: Perms,
        kind: RegionKind,
    },
    Present {
        frame: FrameId,
        perms: Perms,
        cow: bool,
        kind: RegionKind,
    },
}

impl PageEntry {
    const UNMAPPED: Self = Self::Unmapped;

    fn status(self) -> PageStatus {
        match self {
            Self::Unmapped => PageStatus::Unmapped,
            Self::Reserved { perms, kind } => PageStatus::Reserved { perms, kind },
            Self::Present {
                frame,
                perms,
                cow,
                kind,
            } => PageStatus::Present {
                frame,
                perms,
                cow,
                kind,
            },
        }
    }
}

/// Per-process user virtual-memory model.
///
/// Tracks the fixed user page window, anonymous mmap reservations, a bounded
/// `brk` heap and COW sharing metadata. A process owns its virtual mappings;
/// physical frame ownership lives in a shared [`FramePool`].
pub struct UserMm {
    entries: [PageEntry; USER_PAGE_COUNT],
    heap_start: u64,
    heap_break: u64,
    heap_max: u64,
}

impl UserMm {
    /// Create an empty address space with a bounded heap range.
    ///
    /// `heap_start` and `heap_max` must be page-aligned, inside the user
    /// window, and satisfy `heap_start <= heap_max`. The initial heap break is
    /// `heap_start` (empty heap).
    pub fn new(heap_start: u64, heap_max: u64) -> Result<Self, UserMmError> {
        if heap_start % USER_PAGE_SIZE != 0 || heap_max % USER_PAGE_SIZE != 0 {
            return Err(UserMmError::Unaligned);
        }
        if heap_start < USER_WINDOW_START
            || heap_max > USER_WINDOW_END
            || heap_start > heap_max
        {
            return Err(UserMmError::InvalidHeapBounds);
        }
        Ok(Self {
            entries: [PageEntry::UNMAPPED; USER_PAGE_COUNT],
            heap_start,
            heap_break: heap_start,
            heap_max,
        })
    }

    /// Heap start configured for this address space.
    pub const fn heap_start(&self) -> u64 {
        self.heap_start
    }

    /// Current program break.
    pub const fn heap_break(&self) -> u64 {
        self.heap_break
    }

    /// Maximum program break.
    pub const fn heap_max(&self) -> u64 {
        self.heap_max
    }

    /// Number of pages currently mapped (reserved or present).
    pub fn mapped_pages(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !matches!(entry, PageEntry::Unmapped))
            .count()
    }

    /// Number of pages currently present in physical frames.
    pub fn present_pages(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry, PageEntry::Present { .. }))
            .count()
    }

    /// Number of reserved but not yet present pages.
    pub fn reserved_pages(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry, PageEntry::Reserved { .. }))
            .count()
    }

    fn page_index(addr: u64) -> Result<usize, UserMmError> {
        if addr < USER_WINDOW_START || addr >= USER_WINDOW_END {
            return Err(UserMmError::OutOfWindow);
        }
        Ok(((addr - USER_WINDOW_START) / USER_PAGE_SIZE) as usize)
    }

    /// Inspect the page containing `addr`.
    pub fn query(&self, addr: u64) -> Result<PageStatus, UserMmError> {
        let index = Self::page_index(addr)?;
        Ok(self.entries[index].status())
    }

    /// Validate a page-aligned range and return `[first, end)` page indices.
    fn validate_aligned_range(start: u64, len: u64) -> Result<(usize, usize), UserMmError> {
        if len == 0 {
            return Err(UserMmError::EmptyRange);
        }
        if start % USER_PAGE_SIZE != 0 || len % USER_PAGE_SIZE != 0 {
            return Err(UserMmError::Unaligned);
        }
        if start < USER_WINDOW_START || start >= USER_WINDOW_END {
            return Err(UserMmError::OutOfWindow);
        }
        let end = start.checked_add(len).ok_or(UserMmError::Overflow)?;
        if len > USER_WINDOW_SIZE {
            return Err(UserMmError::TooLarge);
        }
        if end > USER_WINDOW_END {
            return Err(UserMmError::OutOfWindow);
        }
        let first = ((start - USER_WINDOW_START) / USER_PAGE_SIZE) as usize;
        let count = (len / USER_PAGE_SIZE) as usize;
        Ok((first, first + count))
    }

    /// Check that an arbitrary byte buffer range lies inside the user window.
    pub fn validate_user_range(addr: u64, len: u64) -> Result<(), UserMmError> {
        if len == 0 {
            return Err(UserMmError::EmptyRange);
        }
        if addr < USER_WINDOW_START || addr >= USER_WINDOW_END {
            return Err(UserMmError::OutOfWindow);
        }
        let end = addr.checked_add(len).ok_or(UserMmError::Overflow)?;
        if len > USER_WINDOW_SIZE {
            return Err(UserMmError::TooLarge);
        }
        if end > USER_WINDOW_END {
            return Err(UserMmError::OutOfWindow);
        }
        Ok(())
    }

    /// True when `addr` lies inside the user window.
    pub const fn is_user_address(addr: u64) -> bool {
        addr >= USER_WINDOW_START && addr < USER_WINDOW_END
    }

    /// Validate that every page touched by `[addr, addr + len)` is mapped and
    /// logically permits `access`.
    ///
    /// Reserved pages pass because the modelled access would demand-zero fault
    /// them; read-only COW pages logically permit writes.
    pub fn validate_user_buffer(
        &self,
        addr: u64,
        len: u64,
        access: Access,
    ) -> Result<(), UserMmError> {
        Self::validate_user_range(addr, len)?;
        let end = addr.checked_add(len).ok_or(UserMmError::Overflow)?;
        let first = ((addr - USER_WINDOW_START) / USER_PAGE_SIZE) as usize;
        let last = (((end - 1) - USER_WINDOW_START) / USER_PAGE_SIZE) as usize;
        for index in first..=last {
            let status = self.entries[index].status();
            if !status.is_mapped() {
                return Err(UserMmError::NotMapped);
            }
            if !status.allows_access(access) {
                return Err(UserMmError::ProtectionFault);
            }
        }
        Ok(())
    }

    /// Reserve an anonymous demand-zero `mmap` range.
    ///
    /// The range is marked reserved/not-present with `perms`; the first
    /// permitted access allocates a zero-filled frame. Rejects zero-length,
    /// unaligned, out-of-window, overflowing, too-large or overlapping ranges
    /// and invalid (W+X) permissions.
    pub fn mmap_anon(
        &mut self,
        start: u64,
        len: u64,
        perms: Perms,
    ) -> Result<(), UserMmError> {
        perms.validate()?;
        let (first, end) = Self::validate_aligned_range(start, len)?;
        for entry in &self.entries[first..end] {
            if !matches!(entry, PageEntry::Unmapped) {
                return Err(UserMmError::Overlap);
            }
        }
        for entry in &mut self.entries[first..end] {
            *entry = PageEntry::Reserved {
                perms,
                kind: RegionKind::Mmap,
            };
        }
        Ok(())
    }

    /// Unmap a previously mapped anonymous range.
    ///
    /// The range must be fully mapped and must not cover heap pages. Partial
    /// unmapping is supported because state is tracked per page. On any error
    /// the address space and frame pool are left unchanged.
    pub fn munmap(
        &mut self,
        start: u64,
        len: u64,
        pool: &mut FramePool,
    ) -> Result<(), UserMmError> {
        let (first, end) = Self::validate_aligned_range(start, len)?;
        for entry in &self.entries[first..end] {
            match *entry {
                PageEntry::Unmapped => return Err(UserMmError::NotMapped),
                PageEntry::Reserved {
                    kind: RegionKind::Heap,
                    ..
                }
                | PageEntry::Present {
                    kind: RegionKind::Heap,
                    ..
                } => return Err(UserMmError::HeapPage),
                PageEntry::Present { frame, .. } => {
                    if pool.refcount(frame)? == 0 {
                        return Err(UserMmError::RefcountUnderflow);
                    }
                }
                PageEntry::Reserved { .. } => {}
            }
        }
        for entry in &mut self.entries[first..end] {
            if let PageEntry::Present { frame, .. } = *entry {
                let _ = pool.release(frame)?;
            }
            *entry = PageEntry::Unmapped;
        }
        Ok(())
    }

    /// Change the program break (`brk` syscall model).
    ///
    /// Growing reserves fresh demand-zero heap pages and rejects any overlap
    /// with existing mmap pages. Shrinking releases frames and unmaps pages;
    /// growing again later yields fresh zero-filled frames.
    pub fn brk(&mut self, new_break: u64, pool: &mut FramePool) -> Result<(), UserMmError> {
        if new_break % USER_PAGE_SIZE != 0 {
            return Err(UserMmError::Unaligned);
        }
        if new_break < self.heap_start {
            return Err(UserMmError::BelowHeapStart);
        }
        if new_break > self.heap_max {
            return Err(UserMmError::AboveHeapMax);
        }
        let old_break = self.heap_break;
        if new_break == old_break {
            return Ok(());
        }
        if new_break > old_break {
            let (first, end) = Self::validate_aligned_range(
                old_break,
                new_break - old_break,
            )?;
            for entry in &self.entries[first..end] {
                if !matches!(entry, PageEntry::Unmapped) {
                    return Err(UserMmError::Overlap);
                }
            }
            for entry in &mut self.entries[first..end] {
                *entry = PageEntry::Reserved {
                    perms: Perms::RW,
                    kind: RegionKind::Heap,
                };
            }
        } else {
            let (first, end) =
                Self::validate_aligned_range(new_break, old_break - new_break)?;
            for entry in &self.entries[first..end] {
                match *entry {
                    PageEntry::Reserved {
                        kind: RegionKind::Heap,
                        ..
                    } => {}
                    PageEntry::Present {
                        frame,
                        kind: RegionKind::Heap,
                        ..
                    } => {
                        if pool.refcount(frame)? == 0 {
                            return Err(UserMmError::RefcountUnderflow);
                        }
                    }
                    PageEntry::Unmapped => return Err(UserMmError::NotMapped),
                    _ => return Err(UserMmError::HeapPage),
                }
            }
            for entry in &mut self.entries[first..end] {
                if let PageEntry::Present { frame, .. } = *entry {
                    let _ = pool.release(frame)?;
                }
                *entry = PageEntry::Unmapped;
            }
        }
        self.heap_break = new_break;
        Ok(())
    }

    /// Clone this address space for a forked child, sharing present frames.
    ///
    /// Every present frame gets one extra reference. Pages that were writable
    /// become read-only COW pages in both parent and child. Reserved pages are
    /// copied as reservations so each process faults in its own zero frame.
    /// On failure (such as reference-count overflow) the parent is unchanged.
    pub fn fork(&mut self, pool: &mut FramePool) -> Result<Self, UserMmError> {
        let snapshot = self.entries;
        let mut child_entries = [PageEntry::UNMAPPED; USER_PAGE_COUNT];
        for index in 0..USER_PAGE_COUNT {
            match snapshot[index] {
                PageEntry::Present {
                    frame,
                    perms,
                    cow,
                    kind,
                } => {
                    let mut new_perms = perms;
                    let mut new_cow = cow;
                    if perms.contains(Perms::WRITE) {
                        new_perms = perms.without(Perms::WRITE);
                        new_cow = true;
                    }
                    if let Err(error) = pool.retain(frame) {
                        for prior in 0..index {
                            if let PageEntry::Present {
                                frame: prior_frame,
                                ..
                            } = snapshot[prior]
                            {
                                let _ = pool.release(prior_frame);
                            }
                        }
                        self.entries = snapshot;
                        return Err(error);
                    }
                    let entry = PageEntry::Present {
                        frame,
                        perms: new_perms,
                        cow: new_cow,
                        kind,
                    };
                    self.entries[index] = entry;
                    child_entries[index] = entry;
                }
                other => {
                    child_entries[index] = other;
                }
            }
        }
        Ok(Self {
            entries: child_entries,
            heap_start: self.heap_start,
            heap_break: self.heap_break,
            heap_max: self.heap_max,
        })
    }

    /// Model a CPU access/page fault at byte address `addr`.
    ///
    /// - Reserved pages are demand-zero faulted by allocating a zeroed frame.
    /// - Writable present pages clear the frame's zero-filled marker.
    /// - Writes to read-only COW pages allocate a private copy, restore write
    ///   permission and drop the old frame reference.
    /// - Other permission violations return [`UserMmError::ProtectionFault`].
    /// - On OOM the mapping (reserved or COW) is left intact.
    pub fn fault(
        &mut self,
        addr: u64,
        access: Access,
        pool: &mut FramePool,
    ) -> Result<FaultOutcome, UserMmError> {
        let index = Self::page_index(addr)?;
        match self.entries[index] {
            PageEntry::Unmapped => Err(UserMmError::NotMapped),
            PageEntry::Reserved { perms, kind } => {
                if !perms.contains(access.required_perm()) {
                    return Err(UserMmError::ProtectionFault);
                }
                let frame = pool.allocate()?;
                if matches!(access, Access::Write) {
                    pool.clear_zeroed(frame)?;
                }
                self.entries[index] = PageEntry::Present {
                    frame,
                    perms,
                    cow: false,
                    kind,
                };
                Ok(FaultOutcome::DemandZero { frame })
            }
            PageEntry::Present {
                frame,
                perms,
                cow,
                kind,
            } => match access {
                Access::Read => {
                    if !perms.contains(Perms::READ) {
                        return Err(UserMmError::ProtectionFault);
                    }
                    Ok(FaultOutcome::AlreadyPresent { frame })
                }
                Access::Execute => {
                    if !perms.contains(Perms::EXEC) {
                        return Err(UserMmError::ProtectionFault);
                    }
                    Ok(FaultOutcome::AlreadyPresent { frame })
                }
                Access::Write => {
                    if perms.contains(Perms::WRITE) {
                        pool.clear_zeroed(frame)?;
                        return Ok(FaultOutcome::AlreadyPresent { frame });
                    }
                    if !cow {
                        return Err(UserMmError::ProtectionFault);
                    }
                    let private_perms = perms.union(Perms::WRITE);
                    private_perms.validate()?;
                    if pool.refcount(frame)? == 0 {
                        return Err(UserMmError::RefcountUnderflow);
                    }
                    let new_frame = pool.allocate()?;
                    pool.copy_zeroed_state(frame, new_frame)?;
                    pool.clear_zeroed(new_frame)?;
                    let _ = pool.release(frame)?;
                    self.entries[index] = PageEntry::Present {
                        frame: new_frame,
                        perms: private_perms,
                        cow: false,
                        kind,
                    };
                    Ok(FaultOutcome::CowCopied {
                        old_frame: frame,
                        new_frame,
                    })
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: u64 = USER_PAGE_SIZE;
    const HSTART: u64 = USER_WINDOW_START + 16 * P;
    const HMAX: u64 = USER_WINDOW_START + 64 * P;

    fn new_mm() -> UserMm {
        UserMm::new(HSTART, HMAX).unwrap()
    }

    fn err<T>(result: Result<T, UserMmError>) -> UserMmError {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(error) => error,
        }
    }

    fn present_frame(mm: &UserMm, addr: u64) -> FrameId {
        match mm.query(addr).unwrap() {
            PageStatus::Present { frame, .. } => frame,
            other => panic!("expected present page, got {other:?}"),
        }
    }

    /// Exhaust the frame pool and return one of the newly allocated frames so a
    /// test can free it later to prove recovery after OOM.
    fn fill_pool(pool: &mut FramePool) -> FrameId {
        let mut spare = None;
        loop {
            match pool.allocate() {
                Ok(frame) => {
                    if spare.is_none() {
                        spare = Some(frame);
                    }
                }
                Err(UserMmError::OutOfMemory) => {
                    return spare.expect("pool had at least one free frame");
                }
                Err(other) => panic!("unexpected frame allocation error: {other:?}"),
            }
        }
    }

    #[test]
    fn window_constants_match_kernel_and_uservm() {
        assert_eq!(USER_PAGE_SIZE, 4096);
        assert_eq!(USER_WINDOW_START, crate::uservm::USER_WINDOW_START);
        assert_eq!(USER_WINDOW_END, crate::uservm::USER_WINDOW_END);
        assert_eq!(USER_WINDOW_SIZE, 2 * 1024 * 1024);
        assert_eq!(USER_PAGE_COUNT, 512);
        assert_eq!((USER_PAGE_COUNT as u64) * USER_PAGE_SIZE, USER_WINDOW_SIZE);
        assert!(USER_WINDOW_START < USER_WINDOW_END);
        assert_eq!(USER_WINDOW_START % P, 0);
        assert_eq!(USER_WINDOW_END % P, 0);
        assert_eq!(MAX_FRAMES, 1024);
    }

    #[test]
    fn permissions_validate_wx_and_convert_to_page_flags() {
        assert!(Perms::NONE.validate().is_ok());
        assert!(Perms::RO.validate().is_ok());
        assert!(Perms::RW.validate().is_ok());
        assert!(Perms::RX.validate().is_ok());
        assert_eq!(
            Perms::RW.union(Perms::EXEC).validate(),
            Err(UserMmError::WxViolation)
        );
        assert_eq!(
            Perms::RW.union(Perms::EXEC).to_page_flags(),
            Err(UserMmError::WxViolation)
        );
        assert!(!Perms::RW.union(Perms::EXEC).is_valid_wx());
        assert!(Perms::RX.contains(Perms::EXEC));
        assert!(!Perms::RX.contains(Perms::WRITE));
        assert_eq!(Perms::RW.without(Perms::WRITE), Perms::RO);
        assert_eq!(Perms::RW.union(Perms::EXEC).bits(), 7);
        assert_eq!(Access::Read.required_perm(), Perms::READ);
        assert_eq!(Access::Write.required_perm(), Perms::WRITE);
        assert_eq!(Access::Execute.required_perm(), Perms::EXEC);

        let rw_flags = Perms::RW.to_page_flags().unwrap();
        assert!(rw_flags.contains(crate::paging::PageFlags::PRESENT));
        assert!(rw_flags.contains(crate::paging::PageFlags::USER));
        assert!(rw_flags.contains(crate::paging::PageFlags::WRITABLE));
        assert!(rw_flags.contains(crate::paging::PageFlags::NO_EXECUTE));

        let rx_flags = Perms::RX.to_page_flags().unwrap();
        assert!(rx_flags.contains(crate::paging::PageFlags::PRESENT));
        assert!(!rx_flags.contains(crate::paging::PageFlags::WRITABLE));
        assert!(!rx_flags.contains(crate::paging::PageFlags::NO_EXECUTE));
    }

    #[test]
    fn frame_pool_tracks_refcounts_and_zero_state() {
        let mut pool = FramePool::new();
        assert_eq!(pool.capacity(), MAX_FRAMES);
        assert_eq!(pool.allocated_frames(), 0);

        let frame = pool.allocate().unwrap();
        assert_eq!(frame.raw(), 0);
        assert_eq!(frame.phys_addr(), Some(crate::PhysAddr::new(0)));
        assert_eq!(pool.refcount(frame), Ok(1));
        assert_eq!(pool.is_zeroed(frame), Ok(true));
        assert_eq!(pool.allocated_frames(), 1);

        pool.retain(frame).unwrap();
        assert_eq!(pool.refcount(frame), Ok(2));
        assert_eq!(pool.release(frame), Ok(false));
        assert_eq!(pool.refcount(frame), Ok(1));
        assert_eq!(pool.release(frame), Ok(true));
        assert_eq!(pool.refcount(frame), Ok(0));
        assert_eq!(pool.allocated_frames(), 0);
        assert_eq!(pool.is_zeroed(frame), Err(UserMmError::RefcountUnderflow));

        let frame_one = pool.allocate().unwrap();
        assert_eq!(frame_one.raw(), 1);
        assert_eq!(frame_one.phys_addr(), Some(crate::PhysAddr::new(P)));
        let next = pool.allocate().unwrap();
        assert_eq!(next.raw(), 2);
        assert_eq!(next.phys_addr(), Some(crate::PhysAddr::new(2 * P)));
    }

    #[test]
    fn frame_pool_rejects_double_free_and_refcount_underflow() {
        let mut pool = FramePool::new();
        let frame = pool.allocate().unwrap();
        assert_eq!(pool.free(frame), Ok(()));
        assert_eq!(pool.free(frame), Err(UserMmError::DoubleFree));
        assert_eq!(pool.release(frame), Err(UserMmError::RefcountUnderflow));
        assert_eq!(pool.retain(frame), Err(UserMmError::RefcountUnderflow));
        assert_eq!(pool.is_zeroed(frame), Err(UserMmError::RefcountUnderflow));

        let shared = pool.allocate().unwrap();
        pool.retain(shared).unwrap();
        assert_eq!(pool.free(shared), Err(UserMmError::FrameStillReferenced));
        assert_eq!(pool.refcount(shared), Ok(2));
        assert_eq!(pool.release(shared), Ok(false));
        assert_eq!(pool.release(shared), Ok(true));
        assert_eq!(pool.release(shared), Err(UserMmError::RefcountUnderflow));
    }

    #[test]
    fn frame_pool_rejects_invalid_frames() {
        let mut pool = FramePool::new();
        let invalid = FrameId::from_raw(MAX_FRAMES);
        assert_eq!(pool.refcount(invalid), Err(UserMmError::InvalidFrame));
        assert_eq!(pool.is_zeroed(invalid), Err(UserMmError::InvalidFrame));
        assert_eq!(pool.retain(invalid), Err(UserMmError::InvalidFrame));
        assert_eq!(pool.release(invalid), Err(UserMmError::InvalidFrame));
        assert_eq!(pool.free(invalid), Err(UserMmError::InvalidFrame));
    }

    #[test]
    fn frame_pool_capacity_is_bounded_and_reuses_freed_frames() {
        let mut pool = FramePool::new();
        for expected in 0..MAX_FRAMES {
            let frame = pool.allocate().unwrap();
            assert_eq!(frame.raw(), expected);
        }
        assert_eq!(pool.allocated_frames(), MAX_FRAMES);
        assert_eq!(pool.allocate(), Err(UserMmError::OutOfMemory));

        let last = FrameId::from_raw(MAX_FRAMES - 1);
        pool.free(last).unwrap();
        assert_eq!(pool.allocated_frames(), MAX_FRAMES - 1);
        assert_eq!(pool.allocate().unwrap(), last);
        assert_eq!(pool.allocate(), Err(UserMmError::OutOfMemory));
    }

    #[test]
    fn frame_pool_refcount_overflow_is_rejected() {
        let mut pool = FramePool::new();
        let frame = pool.allocate().unwrap();
        for _ in 1..u16::MAX {
            pool.retain(frame).unwrap();
        }
        assert_eq!(pool.refcount(frame), Ok(u16::MAX));
        assert_eq!(pool.retain(frame), Err(UserMmError::RefcountOverflow));
        assert_eq!(pool.refcount(frame), Ok(u16::MAX));
    }

    #[test]
    fn new_rejects_invalid_heap_bounds() {
        assert_eq!(
            err(UserMm::new(HSTART + 1, HMAX)),
            UserMmError::Unaligned
        );
        assert_eq!(
            err(UserMm::new(HSTART, HMAX + 1)),
            UserMmError::Unaligned
        );
        assert_eq!(
            err(UserMm::new(USER_WINDOW_START - P, HMAX)),
            UserMmError::InvalidHeapBounds
        );
        assert_eq!(
            err(UserMm::new(HSTART, USER_WINDOW_END + P)),
            UserMmError::InvalidHeapBounds
        );
        assert_eq!(
            err(UserMm::new(HMAX, HSTART)),
            UserMmError::InvalidHeapBounds
        );

        let mm = new_mm();
        assert_eq!(mm.heap_start(), HSTART);
        assert_eq!(mm.heap_break(), HSTART);
        assert_eq!(mm.heap_max(), HMAX);
        assert_eq!(mm.mapped_pages(), 0);
        assert_eq!(mm.reserved_pages(), 0);
        assert_eq!(mm.present_pages(), 0);

        let empty = UserMm::new(HSTART, HSTART).unwrap();
        assert_eq!(empty.heap_break(), HSTART);
    }

    #[test]
    fn mmap_rejects_invalid_ranges_and_permissions() {
        let mut mm = new_mm();
        let base = USER_WINDOW_START;
        assert_eq!(
            err(mm.mmap_anon(base, 0, Perms::RW)),
            UserMmError::EmptyRange
        );
        assert_eq!(
            err(mm.mmap_anon(base + 1, P, Perms::RW)),
            UserMmError::Unaligned
        );
        assert_eq!(
            err(mm.mmap_anon(base, P + 1, Perms::RW)),
            UserMmError::Unaligned
        );
        assert_eq!(
            err(mm.mmap_anon(base - P, P, Perms::RW)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(mm.mmap_anon(USER_WINDOW_END, P, Perms::RW)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(mm.mmap_anon(USER_WINDOW_END - P, 2 * P, Perms::RW)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(mm.mmap_anon(base, u64::MAX & !(P - 1), Perms::RW)),
            UserMmError::Overflow
        );
        assert_eq!(
            err(mm.mmap_anon(base, USER_WINDOW_SIZE + P, Perms::RW)),
            UserMmError::TooLarge
        );
        assert_eq!(
            err(mm.mmap_anon(
                base,
                P,
                Perms::NONE.union(Perms::WRITE).union(Perms::EXEC)
            )),
            UserMmError::WxViolation
        );
        assert_eq!(mm.mapped_pages(), 0);

        mm.mmap_anon(USER_WINDOW_END - P, P, Perms::RO).unwrap();
        assert_eq!(mm.mapped_pages(), 1);
        assert_eq!(mm.reserved_pages(), 1);
    }

    #[test]
    fn mmap_reserves_not_present_and_faults_demand_zero() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();
        assert_eq!(mm.mapped_pages(), 2);
        assert_eq!(mm.reserved_pages(), 2);
        assert_eq!(mm.present_pages(), 0);
        assert_eq!(
            mm.query(base + 123).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Mmap,
            }
        );

        let first = mm.fault(base, Access::Read, &mut pool).unwrap();
        let first_frame = match first {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(pool.is_zeroed(first_frame), Ok(true));
        assert_eq!(mm.present_pages(), 1);
        assert_eq!(mm.reserved_pages(), 1);
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Present {
                frame: first_frame,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(
            mm.fault(base + P - 1, Access::Read, &mut pool).unwrap(),
            FaultOutcome::AlreadyPresent { frame: first_frame }
        );

        let second = mm.fault(base + P, Access::Write, &mut pool).unwrap();
        let second_frame = match second {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_ne!(first_frame, second_frame);
        assert_eq!(pool.is_zeroed(second_frame), Ok(false));
        assert_eq!(pool.allocated_frames(), 2);
        assert_eq!(mm.present_pages(), 2);
        assert_eq!(mm.reserved_pages(), 0);
    }

    #[test]
    fn mmap_rejects_overlap_and_preserves_existing_mapping() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();
        assert_eq!(
            err(mm.mmap_anon(base, P, Perms::RO)),
            UserMmError::Overlap
        );
        assert_eq!(
            err(mm.mmap_anon(base + P, P, Perms::RO)),
            UserMmError::Overlap
        );
        assert_eq!(
            err(mm.mmap_anon(base, 3 * P, Perms::RO)),
            UserMmError::Overlap
        );
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(mm.mapped_pages(), 2);

        mm.brk(HSTART + P, &mut pool).unwrap();
        assert_eq!(
            err(mm.mmap_anon(HSTART, P, Perms::RO)),
            UserMmError::Overlap
        );
        assert_eq!(mm.mapped_pages(), 3);

        mm.mmap_anon(base + 2 * P, 2 * P, Perms::RO).unwrap();
        assert_eq!(mm.mapped_pages(), 5);
    }

    #[test]
    fn mmap_adjacent_ranges_and_partial_munmap_split() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 3 * P, Perms::RW).unwrap();
        for page in 0..3 {
            mm.fault(base + page * P, Access::Write, &mut pool)
                .unwrap();
        }
        let f0 = present_frame(&mm, base);
        let f1 = present_frame(&mm, base + P);
        let f2 = present_frame(&mm, base + 2 * P);
        assert_eq!(pool.allocated_frames(), 3);

        mm.munmap(base + P, P, &mut pool).unwrap();
        assert_eq!(mm.query(base + P).unwrap(), PageStatus::Unmapped);
        assert_eq!(present_frame(&mm, base), f0);
        assert_eq!(present_frame(&mm, base + 2 * P), f2);
        assert_eq!(pool.refcount(f1), Ok(0));
        assert_eq!(pool.allocated_frames(), 2);
        assert_eq!(mm.mapped_pages(), 2);
        assert_eq!(mm.present_pages(), 2);

        mm.munmap(base, P, &mut pool).unwrap();
        mm.munmap(base + 2 * P, P, &mut pool).unwrap();
        assert_eq!(mm.query(base).unwrap(), PageStatus::Unmapped);
        assert_eq!(mm.query(base + 2 * P).unwrap(), PageStatus::Unmapped);
        assert_eq!(mm.mapped_pages(), 0);
        assert_eq!(pool.allocated_frames(), 0);
        assert_eq!(pool.refcount(f0), Ok(0));
        assert_eq!(pool.refcount(f2), Ok(0));
    }

    #[test]
    fn munmap_rejects_invalid_ranges_atomically() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();
        mm.fault(base, Access::Write, &mut pool).unwrap();
        let frame = present_frame(&mm, base);

        assert_eq!(
            err(mm.munmap(base + 2 * P, P, &mut pool)),
            UserMmError::NotMapped
        );
        assert_eq!(
            err(mm.munmap(base, 3 * P, &mut pool)),
            UserMmError::NotMapped
        );
        assert_eq!(pool.refcount(frame), Ok(1));
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Present {
                frame,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(
            mm.query(base + P).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Mmap,
            }
        );

        assert_eq!(
            err(mm.munmap(base, 0, &mut pool)),
            UserMmError::EmptyRange
        );
        assert_eq!(
            err(mm.munmap(base + 1, P, &mut pool)),
            UserMmError::Unaligned
        );
        assert_eq!(
            err(mm.munmap(base - P, P, &mut pool)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(mm.munmap(USER_WINDOW_END - P, 2 * P, &mut pool)),
            UserMmError::OutOfWindow
        );
        assert_eq!(mm.mapped_pages(), 2);
    }

    #[test]
    fn munmap_rejects_heap_pages() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();

        mm.brk(HSTART + 2 * P, &mut pool).unwrap();
        mm.fault(HSTART, Access::Write, &mut pool).unwrap();
        let frame = present_frame(&mm, HSTART);

        assert_eq!(
            err(mm.munmap(HSTART, P, &mut pool)),
            UserMmError::HeapPage
        );
        assert_eq!(
            err(mm.munmap(HSTART + P, P, &mut pool)),
            UserMmError::HeapPage
        );
        assert_eq!(pool.refcount(frame), Ok(1));
        assert!(mm.query(HSTART).unwrap().is_present());
        assert!(mm.query(HSTART + P).unwrap().is_mapped());
    }

    #[test]
    fn munmap_shared_cow_frame_decrements_refcount() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, P, Perms::RW).unwrap();
        mm.fault(base, Access::Read, &mut pool).unwrap();
        let shared = present_frame(&mm, base);
        let mut child = mm.fork(&mut pool).unwrap();
        assert_eq!(pool.refcount(shared), Ok(2));

        mm.munmap(base, P, &mut pool).unwrap();
        assert_eq!(pool.refcount(shared), Ok(1));
        assert_eq!(pool.allocated_frames(), 1);
        assert_eq!(mm.query(base).unwrap(), PageStatus::Unmapped);
        assert_eq!(present_frame(&child, base), shared);

        let copied = match child.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied {
                old_frame,
                new_frame,
            } => {
                assert_eq!(old_frame, shared);
                assert_ne!(new_frame, shared);
                new_frame
            }
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(0));
        assert_eq!(pool.refcount(copied), Ok(1));
        assert_eq!(pool.allocated_frames(), 1);

        child.munmap(base, P, &mut pool).unwrap();
        assert_eq!(pool.allocated_frames(), 0);
    }

    #[test]
    fn brk_grows_lazily_and_faults_demand_zero() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();

        assert_eq!(mm.heap_break(), HSTART);
        mm.brk(HSTART + 2 * P, &mut pool).unwrap();
        assert_eq!(mm.heap_break(), HSTART + 2 * P);
        assert_eq!(mm.mapped_pages(), 2);
        assert_eq!(mm.reserved_pages(), 2);
        assert_eq!(mm.present_pages(), 0);
        assert_eq!(
            mm.query(HSTART).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Heap,
            }
        );

        let first = match mm.fault(HSTART, Access::Read, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(pool.is_zeroed(first), Ok(true));
        let second = match mm.fault(HSTART + P, Access::Write, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_ne!(first, second);
        assert_eq!(pool.is_zeroed(second), Ok(false));
        assert_eq!(mm.present_pages(), 2);
        assert_eq!(mm.reserved_pages(), 0);
    }

    #[test]
    fn brk_shrinks_releases_frames_and_regrow_zeroes() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();

        mm.brk(HSTART + 2 * P, &mut pool).unwrap();
        mm.fault(HSTART, Access::Write, &mut pool).unwrap();
        mm.fault(HSTART + P, Access::Write, &mut pool).unwrap();
        let f0 = present_frame(&mm, HSTART);
        let f1 = present_frame(&mm, HSTART + P);
        assert_eq!(pool.allocated_frames(), 2);

        mm.brk(HSTART + P, &mut pool).unwrap();
        assert_eq!(mm.heap_break(), HSTART + P);
        assert_eq!(mm.query(HSTART + P).unwrap(), PageStatus::Unmapped);
        assert_eq!(pool.refcount(f1), Ok(0));
        assert_eq!(pool.refcount(f0), Ok(1));
        assert_eq!(mm.present_pages(), 1);

        mm.brk(HSTART, &mut pool).unwrap();
        assert_eq!(mm.query(HSTART).unwrap(), PageStatus::Unmapped);
        assert_eq!(pool.allocated_frames(), 0);

        mm.brk(HSTART + 2 * P, &mut pool).unwrap();
        assert_eq!(mm.present_pages(), 0);
        assert_eq!(mm.reserved_pages(), 2);
        let regrown = match mm.fault(HSTART + P, Access::Read, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(pool.is_zeroed(regrown), Ok(true));
    }

    #[test]
    fn brk_rejects_out_of_bounds_and_unaligned() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();

        assert_eq!(
            err(mm.brk(HSTART - P, &mut pool)),
            UserMmError::BelowHeapStart
        );
        assert_eq!(
            err(mm.brk(HMAX + P, &mut pool)),
            UserMmError::AboveHeapMax
        );
        assert_eq!(
            err(mm.brk(HSTART + 1, &mut pool)),
            UserMmError::Unaligned
        );
        assert_eq!(mm.heap_break(), HSTART);
        assert_eq!(mm.mapped_pages(), 0);

        mm.brk(HMAX, &mut pool).unwrap();
        assert_eq!(mm.heap_break(), HMAX);
        assert_eq!(err(mm.brk(HMAX + P, &mut pool)), UserMmError::AboveHeapMax);
        mm.brk(HSTART, &mut pool).unwrap();
        assert_eq!(mm.heap_break(), HSTART);
        assert_eq!(mm.mapped_pages(), 0);
    }

    #[test]
    fn brk_and_mmap_do_not_overlap() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();

        mm.mmap_anon(HSTART + 2 * P, P, Perms::RO).unwrap();
        assert_eq!(
            err(mm.brk(HSTART + 3 * P, &mut pool)),
            UserMmError::Overlap
        );
        assert_eq!(mm.heap_break(), HSTART);
        assert_eq!(mm.mapped_pages(), 1);

        mm.brk(HSTART + 2 * P, &mut pool).unwrap();
        assert_eq!(mm.heap_break(), HSTART + 2 * P);
        assert_eq!(
            mm.query(HSTART + 2 * P).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RO,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(
            err(mm.munmap(HSTART, P, &mut pool)),
            UserMmError::HeapPage
        );

        mm.brk(HSTART, &mut pool).unwrap();
        assert_eq!(mm.query(HSTART).unwrap(), PageStatus::Unmapped);
        assert_eq!(mm.query(HSTART + P).unwrap(), PageStatus::Unmapped);
        assert!(mm.query(HSTART + 2 * P).unwrap().is_mapped());

        mm.brk(HSTART + P, &mut pool).unwrap();
        assert_eq!(
            err(mm.brk(HSTART + 3 * P, &mut pool)),
            UserMmError::Overlap
        );
        assert_eq!(mm.heap_break(), HSTART + P);
        assert_eq!(mm.query(HSTART + P).unwrap(), PageStatus::Unmapped);

        mm.munmap(HSTART + 2 * P, P, &mut pool).unwrap();
        mm.brk(HSTART + 3 * P, &mut pool).unwrap();
        assert_eq!(mm.heap_break(), HSTART + 3 * P);
        assert_eq!(mm.mapped_pages(), 3);
        assert_eq!(mm.reserved_pages(), 3);
    }

    #[test]
    fn fork_shares_frames_and_marks_writable_pages_cow() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();
        mm.mmap_anon(base + 2 * P, P, Perms::RX).unwrap();
        mm.fault(base, Access::Write, &mut pool).unwrap();
        mm.fault(base + P, Access::Read, &mut pool).unwrap();
        mm.fault(base + 2 * P, Access::Read, &mut pool).unwrap();
        let f0 = present_frame(&mm, base);
        let f1 = present_frame(&mm, base + P);
        let fx = present_frame(&mm, base + 2 * P);

        let child = mm.fork(&mut pool).unwrap();
        assert_eq!(child.heap_start(), mm.heap_start());
        assert_eq!(child.heap_break(), mm.heap_break());
        assert_eq!(child.heap_max(), mm.heap_max());
        assert_eq!(pool.refcount(f0), Ok(2));
        assert_eq!(pool.refcount(f1), Ok(2));
        assert_eq!(pool.refcount(fx), Ok(2));

        for (addr, frame) in [(base, f0), (base + P, f1)] {
            for process in [&mm, &child] {
                assert_eq!(
                    process.query(addr).unwrap(),
                    PageStatus::Present {
                        frame,
                        perms: Perms::RO,
                        cow: true,
                        kind: RegionKind::Mmap,
                    }
                );
                let status = process.query(addr).unwrap();
                assert!(status.allows_access(Access::Read));
                assert!(status.allows_access(Access::Write));
                assert!(!status.allows_access(Access::Execute));
                assert!(
                    process
                        .validate_user_buffer(addr, P, Access::Write)
                        .is_ok()
                );
            }
        }

        for process in [&mm, &child] {
            assert_eq!(
                process.query(base + 2 * P).unwrap(),
                PageStatus::Present {
                    frame: fx,
                    perms: Perms::RX,
                    cow: false,
                    kind: RegionKind::Mmap,
                }
            );
        }
    }

    #[test]
    fn fork_copies_reserved_pages_as_independent_reservations() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();
        mm.fault(base, Access::Write, &mut pool).unwrap();
        let shared = present_frame(&mm, base);
        let mut child = mm.fork(&mut pool).unwrap();
        assert_eq!(pool.refcount(shared), Ok(2));
        assert_eq!(
            child.query(base + P).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Mmap,
            }
        );

        let child_frame = match child.fault(base + P, Access::Read, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(
            mm.query(base + P).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Mmap,
            }
        );
        let parent_frame = match mm.fault(base + P, Access::Read, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_ne!(child_frame, parent_frame);
        assert_ne!(child_frame, shared);
        assert_ne!(parent_frame, shared);
        assert_eq!(pool.allocated_frames(), 3);
        assert_eq!(pool.refcount(shared), Ok(2));
        assert_eq!(pool.refcount(child_frame), Ok(1));
        assert_eq!(pool.refcount(parent_frame), Ok(1));
    }

    #[test]
    fn cow_write_fault_allocates_private_copy_and_restores_write() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, P, Perms::RW).unwrap();
        mm.fault(base, Access::Write, &mut pool).unwrap();
        let shared = present_frame(&mm, base);
        let mut child = mm.fork(&mut pool).unwrap();
        assert_eq!(pool.refcount(shared), Ok(2));
        assert_eq!(
            child.fault(base, Access::Execute, &mut pool),
            Err(UserMmError::ProtectionFault)
        );
        assert_eq!(
            child.fault(base, Access::Read, &mut pool).unwrap(),
            FaultOutcome::AlreadyPresent { frame: shared }
        );

        let private = match child.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied {
                old_frame,
                new_frame,
            } => {
                assert_eq!(old_frame, shared);
                assert_ne!(new_frame, shared);
                new_frame
            }
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(1));
        assert_eq!(pool.refcount(private), Ok(1));
        assert_eq!(pool.allocated_frames(), 2);
        assert_eq!(
            child.query(base).unwrap(),
            PageStatus::Present {
                frame: private,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Present {
                frame: shared,
                perms: Perms::RO,
                cow: true,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(
            child.fault(base, Access::Write, &mut pool).unwrap(),
            FaultOutcome::AlreadyPresent { frame: private }
        );

        let parent_new = match mm.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied {
                old_frame,
                new_frame,
            } => {
                assert_eq!(old_frame, shared);
                assert_ne!(new_frame, private);
                new_frame
            }
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(0));
        assert_eq!(pool.refcount(private), Ok(1));
        assert_eq!(pool.refcount(parent_new), Ok(1));
        assert_eq!(pool.allocated_frames(), 2);
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Present {
                frame: parent_new,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(present_frame(&child, base), private);
    }

    #[test]
    fn repeated_fork_shares_cow_frame_until_each_process_writes() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, P, Perms::RW).unwrap();
        mm.fault(base, Access::Read, &mut pool).unwrap();
        let shared = present_frame(&mm, base);
        let mut child1 = mm.fork(&mut pool).unwrap();
        let mut child2 = mm.fork(&mut pool).unwrap();
        assert_eq!(pool.refcount(shared), Ok(3));
        for process in [&mm, &child1, &child2] {
            assert_eq!(
                process.query(base).unwrap(),
                PageStatus::Present {
                    frame: shared,
                    perms: Perms::RO,
                    cow: true,
                    kind: RegionKind::Mmap,
                }
            );
        }

        let copy1 = match child1.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied { new_frame, .. } => new_frame,
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(2));
        let copy2 = match child2.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied { new_frame, .. } => new_frame,
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(1));
        let copy_parent = match mm.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied { new_frame, .. } => new_frame,
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(0));
        assert_ne!(copy1, copy2);
        assert_ne!(copy1, copy_parent);
        assert_ne!(copy2, copy_parent);
        assert_eq!(pool.allocated_frames(), 3);
        for (process, expected) in [
            (&mm, copy_parent),
            (&child1, copy1),
            (&child2, copy2),
        ] {
            assert_eq!(
                process.query(base).unwrap(),
                PageStatus::Present {
                    frame: expected,
                    perms: Perms::RW,
                    cow: false,
                    kind: RegionKind::Mmap,
                }
            );
        }
    }

    #[test]
    fn protection_faults_and_nx_are_enforced() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, P, Perms::NONE).unwrap();
        for access in [Access::Read, Access::Write, Access::Execute] {
            assert_eq!(
                mm.fault(base, access, &mut pool),
                Err(UserMmError::ProtectionFault)
            );
        }
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Reserved {
                perms: Perms::NONE,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(pool.allocated_frames(), 0);

        mm.mmap_anon(base + P, P, Perms::RO).unwrap();
        let ro_frame = match mm.fault(base + P, Access::Read, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(
            mm.fault(base + P, Access::Write, &mut pool),
            Err(UserMmError::ProtectionFault)
        );
        assert_eq!(
            mm.fault(base + P, Access::Execute, &mut pool),
            Err(UserMmError::ProtectionFault)
        );
        assert_eq!(
            mm.query(base + P).unwrap(),
            PageStatus::Present {
                frame: ro_frame,
                perms: Perms::RO,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );

        mm.mmap_anon(base + 2 * P, P, Perms::RX).unwrap();
        let rx_frame = match mm.fault(base + 2 * P, Access::Execute, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(pool.is_zeroed(rx_frame), Ok(true));
        assert_eq!(
            mm.fault(base + 2 * P, Access::Write, &mut pool),
            Err(UserMmError::ProtectionFault)
        );
        assert_eq!(
            mm.fault(base + 2 * P, Access::Read, &mut pool).unwrap(),
            FaultOutcome::AlreadyPresent { frame: rx_frame }
        );

        mm.mmap_anon(base + 3 * P, P, Perms::RW).unwrap();
        mm.fault(base + 3 * P, Access::Read, &mut pool).unwrap();
        assert_eq!(
            mm.fault(base + 3 * P, Access::Execute, &mut pool),
            Err(UserMmError::ProtectionFault)
        );
        assert_eq!(
            mm.fault(base + 4 * P, Access::Read, &mut pool),
            Err(UserMmError::NotMapped)
        );
        assert_eq!(
            mm.fault(USER_WINDOW_END, Access::Read, &mut pool),
            Err(UserMmError::OutOfWindow)
        );
    }

    #[test]
    fn cow_fault_oom_leaves_mapping_intact() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, P, Perms::RW).unwrap();
        mm.fault(base, Access::Write, &mut pool).unwrap();
        let shared = present_frame(&mm, base);
        let mut child = mm.fork(&mut pool).unwrap();

        let spare = fill_pool(&mut pool);
        assert_eq!(pool.allocated_frames(), pool.capacity());
        assert_eq!(
            child.fault(base, Access::Write, &mut pool),
            Err(UserMmError::OutOfMemory)
        );
        assert_eq!(
            child.query(base).unwrap(),
            PageStatus::Present {
                frame: shared,
                perms: Perms::RO,
                cow: true,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(pool.refcount(shared), Ok(2));
        assert_eq!(pool.allocated_frames(), pool.capacity());

        pool.free(spare).unwrap();
        let copied = match child.fault(base, Access::Write, &mut pool).unwrap() {
            FaultOutcome::CowCopied { new_frame, .. } => new_frame,
            other => panic!("expected COW copy, got {other:?}"),
        };
        assert_eq!(pool.refcount(shared), Ok(1));
        assert_eq!(pool.refcount(copied), Ok(1));
        assert_eq!(present_frame(&child, base), copied);
    }

    #[test]
    fn demand_zero_oom_leaves_reservation_intact() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, P, Perms::RW).unwrap();
        let spare = fill_pool(&mut pool);
        assert_eq!(
            mm.fault(base, Access::Read, &mut pool),
            Err(UserMmError::OutOfMemory)
        );
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Reserved {
                perms: Perms::RW,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(pool.allocated_frames(), pool.capacity());

        pool.free(spare).unwrap();
        let frame = match mm.fault(base, Access::Read, &mut pool).unwrap() {
            FaultOutcome::DemandZero { frame } => frame,
            other => panic!("expected demand-zero fault, got {other:?}"),
        };
        assert_eq!(pool.is_zeroed(frame), Ok(true));
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Present {
                frame,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
    }

    #[test]
    fn fork_failure_rolls_back_parent_and_releases_retained_frames() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();
        mm.fault(base, Access::Write, &mut pool).unwrap();
        mm.fault(base + P, Access::Write, &mut pool).unwrap();
        let f0 = present_frame(&mm, base);
        let f1 = present_frame(&mm, base + P);
        assert_ne!(f0, f1);
        for _ in 1..u16::MAX {
            pool.retain(f1).unwrap();
        }
        assert_eq!(pool.refcount(f1), Ok(u16::MAX));

        assert_eq!(err(mm.fork(&mut pool)), UserMmError::RefcountOverflow);
        assert_eq!(pool.refcount(f0), Ok(1));
        assert_eq!(pool.refcount(f1), Ok(u16::MAX));
        assert_eq!(
            mm.query(base).unwrap(),
            PageStatus::Present {
                frame: f0,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
        assert_eq!(
            mm.query(base + P).unwrap(),
            PageStatus::Present {
                frame: f1,
                perms: Perms::RW,
                cow: false,
                kind: RegionKind::Mmap,
            }
        );
    }

    #[test]
    fn user_range_and_buffer_validation() {
        assert!(UserMm::validate_user_range(USER_WINDOW_START, 1).is_ok());
        assert!(UserMm::validate_user_range(USER_WINDOW_START + 1, 17).is_ok());
        assert!(UserMm::validate_user_range(USER_WINDOW_END - 1, 1).is_ok());
        assert_eq!(
            err(UserMm::validate_user_range(USER_WINDOW_START, 0)),
            UserMmError::EmptyRange
        );
        assert_eq!(
            err(UserMm::validate_user_range(USER_WINDOW_START - P, 1)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(UserMm::validate_user_range(USER_WINDOW_END, 1)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(UserMm::validate_user_range(USER_WINDOW_END - 1, 2)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(UserMm::validate_user_range(
                USER_WINDOW_START,
                USER_WINDOW_SIZE + 1
            )),
            UserMmError::TooLarge
        );
        assert_eq!(
            err(UserMm::validate_user_range(USER_WINDOW_START, u64::MAX)),
            UserMmError::Overflow
        );
        assert!(UserMm::is_user_address(USER_WINDOW_START));
        assert!(UserMm::is_user_address(USER_WINDOW_END - 1));
        assert!(!UserMm::is_user_address(USER_WINDOW_START - 1));
        assert!(!UserMm::is_user_address(USER_WINDOW_END));

        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;
        mm.mmap_anon(base, 2 * P, Perms::RW).unwrap();

        assert!(mm.validate_user_buffer(base, P, Access::Read).is_ok());
        assert!(
            mm.validate_user_buffer(base + P - 8, 16, Access::Write)
                .is_ok()
        );
        assert!(mm.validate_user_buffer(base, 2 * P, Access::Read).is_ok());
        assert_eq!(
            err(mm.validate_user_buffer(base, 0, Access::Read)),
            UserMmError::EmptyRange
        );
        assert_eq!(
            err(mm.validate_user_buffer(USER_WINDOW_END, 1, Access::Read)),
            UserMmError::OutOfWindow
        );
        assert_eq!(
            err(mm.validate_user_buffer(base + 2 * P, 1, Access::Read)),
            UserMmError::NotMapped
        );
        assert_eq!(
            err(mm.validate_user_buffer(base + 2 * P - 4, 8, Access::Read)),
            UserMmError::NotMapped
        );

        mm.mmap_anon(base + 2 * P, P, Perms::RO).unwrap();
        assert!(
            mm.validate_user_buffer(base + 2 * P, P, Access::Read)
                .is_ok()
        );
        assert_eq!(
            err(mm.validate_user_buffer(base + 2 * P, P, Access::Write)),
            UserMmError::ProtectionFault
        );

        mm.mmap_anon(base + 3 * P, P, Perms::RW).unwrap();
        mm.fault(base + 3 * P, Access::Write, &mut pool).unwrap();
        let child = mm.fork(&mut pool).unwrap();
        assert!(
            child
                .validate_user_buffer(base + 3 * P, P, Access::Write)
                .is_ok()
        );
        assert!(
            mm.validate_user_buffer(base + 3 * P, P, Access::Write)
                .is_ok()
        );
        assert_eq!(
            err(mm.validate_user_buffer(base + 4 * P, 1, Access::Read)),
            UserMmError::NotMapped
        );
    }

    #[test]
    fn page_status_helpers_and_query() {
        let mut mm = new_mm();
        let mut pool = FramePool::new();
        let base = USER_WINDOW_START;

        assert_eq!(mm.query(base).unwrap(), PageStatus::Unmapped);
        assert_eq!(
            err(mm.query(USER_WINDOW_START - P)),
            UserMmError::OutOfWindow
        );
        assert_eq!(err(mm.query(USER_WINDOW_END)), UserMmError::OutOfWindow);
        let unmapped = mm.query(base).unwrap();
        assert!(!unmapped.is_mapped());
        assert!(!unmapped.is_present());
        for access in [Access::Read, Access::Write, Access::Execute] {
            assert!(!unmapped.allows_access(access));
        }

        mm.mmap_anon(base, P, Perms::RO).unwrap();
        let reserved = mm.query(base + 7).unwrap();
        assert_eq!(
            reserved,
            PageStatus::Reserved {
                perms: Perms::RO,
                kind: RegionKind::Mmap,
            }
        );
        assert!(reserved.is_mapped());
        assert!(!reserved.is_present());
        assert!(reserved.allows_access(Access::Read));
        assert!(!reserved.allows_access(Access::Write));
        assert!(!reserved.allows_access(Access::Execute));

        mm.fault(base, Access::Read, &mut pool).unwrap();
        let present = mm.query(base).unwrap();
        assert!(present.is_mapped());
        assert!(present.is_present());
        assert!(present.allows_access(Access::Read));
        assert!(!present.allows_access(Access::Write));
        assert!(!present.allows_access(Access::Execute));
    }
}
