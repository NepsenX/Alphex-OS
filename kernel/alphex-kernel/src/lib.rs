#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Architecture-independent Alphex kernel core primitives.
//!
//! This crate is the first host-testable foundation of the Alphex-owned kernel.
//! It is not yet a bootable kernel image: boot assembly, architecture entry,
//! paging, interrupts, scheduling and syscalls are later milestones.

pub mod capability;
pub mod dispatcher;
pub mod elf;
pub mod heap;
pub mod ipc;
pub mod lifecycle;
pub mod memory_map;
pub mod paging;
pub mod preemptive;
pub mod scheduler;
pub mod syscall;
pub mod user_mm;
pub mod uservm;
pub mod vm;

/// Native page size used by the initial x86_64 target.
pub const PAGE_SIZE: usize = 4096;

/// A physical memory address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct PhysAddr(u64);

impl PhysAddr {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn is_page_aligned(self) -> bool {
        self.0 % PAGE_SIZE as u64 == 0
    }

    pub const fn checked_add(self, bytes: u64) -> Option<Self> {
        match self.0.checked_add(bytes) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

/// A virtual memory address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct VirtAddr(u64);

impl VirtAddr {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn is_page_aligned(self) -> bool {
        self.0 % PAGE_SIZE as u64 == 0
    }
}

/// Kernel primitive errors. No panic is used for recoverable input failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KernelError {
    OutOfBounds,
    AlreadyManaged,
    NotAllocated,
    CapacityExceeded,
    InvalidRights,
    NonCanonical,
}

/// Fixed-size physical frame bitmap allocator for early boot and host tests.
///
/// The allocator owns no memory itself; architecture code converts a returned
/// frame index into a physical address and programs the page tables.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameAllocator {
    /// Bit 1 means allocated/unavailable; bit 0 means free.
    bitmap: [u64; Self::WORDS],
    /// Bit 1 means the frame was added as a managed region.
    managed: [u64; Self::WORDS],
    managed_frames: usize,
    free_frames: usize,
}

impl FrameAllocator {
    pub const MAX_FRAMES: usize = 4096;
    const WORDS: usize = Self::MAX_FRAMES / 64;

    pub const fn new() -> Self {
        Self {
            bitmap: [u64::MAX; Self::WORDS],
            managed: [0; Self::WORDS],
            managed_frames: 0,
            free_frames: 0,
        }
    }

    pub const fn managed_frames(&self) -> usize {
        self.managed_frames
    }

    pub const fn free_frames(&self) -> usize {
        self.free_frames
    }

    fn bit_is_set(bits: &[u64; Self::WORDS], frame: usize) -> bool {
        (bits[frame / 64] & (1_u64 << (frame % 64))) != 0
    }

    fn set_bit(bits: &mut [u64; Self::WORDS], frame: usize) {
        bits[frame / 64] |= 1_u64 << (frame % 64);
    }

    fn clear_bit(bits: &mut [u64; Self::WORDS], frame: usize) {
        bits[frame / 64] &= !(1_u64 << (frame % 64));
    }

    fn is_allocated(&self, frame: usize) -> bool {
        Self::bit_is_set(&self.bitmap, frame)
    }

    fn is_managed(&self, frame: usize) -> bool {
        Self::bit_is_set(&self.managed, frame)
    }

    /// Add a contiguous free frame region to the allocator.
    pub fn add_region(&mut self, start_frame: usize, frame_count: usize) -> Result<(), KernelError> {
        let end = start_frame
            .checked_add(frame_count)
            .ok_or(KernelError::OutOfBounds)?;
        if end > Self::MAX_FRAMES {
            return Err(KernelError::OutOfBounds);
        }
        for frame in start_frame..end {
            if self.is_managed(frame) {
                return Err(KernelError::AlreadyManaged);
            }
        }
        for frame in start_frame..end {
            Self::set_bit(&mut self.managed, frame);
            Self::clear_bit(&mut self.bitmap, frame);
        }
        self.managed_frames = self.managed_frames.saturating_add(frame_count);
        self.free_frames = self.free_frames.saturating_add(frame_count);
        Ok(())
    }

    /// Allocate one frame and return its frame index.
    pub fn allocate(&mut self) -> Option<usize> {
        if self.free_frames == 0 {
            return None;
        }
        for word_index in 0..Self::WORDS {
            let word = self.bitmap[word_index];
            if word != u64::MAX {
                let bit = (!word).trailing_zeros() as usize;
                let frame = word_index * 64 + bit;
                Self::set_bit(&mut self.bitmap, frame);
                self.free_frames -= 1;
                return Some(frame);
            }
        }
        None
    }

    /// Return a previously allocated frame index to the allocator.
    pub fn free(&mut self, frame: usize) -> Result<(), KernelError> {
        if frame >= Self::MAX_FRAMES {
            return Err(KernelError::OutOfBounds);
        }
        if !self.is_managed(frame) || !self.is_allocated(frame) {
            return Err(KernelError::NotAllocated);
        }
        Self::clear_bit(&mut self.bitmap, frame);
        self.free_frames += 1;
        Ok(())
    }

    /// Convert a frame index into a page-aligned physical address.
    pub fn frame_address(frame: usize) -> Result<PhysAddr, KernelError> {
        if frame >= Self::MAX_FRAMES {
            return Err(KernelError::OutOfBounds);
        }
        let bytes = (frame as u64)
            .checked_mul(PAGE_SIZE as u64)
            .ok_or(KernelError::OutOfBounds)?;
        Ok(PhysAddr::new(bytes))
    }
}

impl Default for FrameAllocator {
    fn default() -> Self {
        Self::new()
    }
}

/// Capability rights bitset. Rights are explicit; absence means denied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rights(u64);

impl Rights {
    pub const NONE: Self = Self(0);
    pub const READ: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const EXECUTE: Self = Self(1 << 2);
    pub const GRANT: Self = Self(1 << 3);
    pub const REVOKE: Self = Self(1 << 4);
    pub const MAP: Self = Self(1 << 5);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    pub const fn bits(self) -> u64 {
        self.0
    }
}

/// A capability entry refers to one kernel object with explicit rights.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capability {
    pub object: u64,
    pub rights: Rights,
}

impl Capability {
    pub const fn new(object: u64, rights: Rights) -> Self {
        Self { object, rights }
    }

    pub const fn allows(self, required: Rights) -> bool {
        self.rights.contains(required)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_page_checked() {
        assert!(PhysAddr::new(0).is_page_aligned());
        assert!(PhysAddr::new(PAGE_SIZE as u64).is_page_aligned());
        assert!(!PhysAddr::new(1).is_page_aligned());
        assert_eq!(VirtAddr::new(4096).raw(), 4096);
        assert_eq!(PhysAddr::new(u64::MAX).checked_add(1), None);
    }

    #[test]
    fn frame_allocator_tracks_free_frames() {
        let mut allocator = FrameAllocator::new();
        assert_eq!(allocator.free_frames(), 0);
        assert_eq!(allocator.allocate(), None);

        allocator.add_region(10, 3).unwrap();
        assert_eq!(allocator.managed_frames(), 3);
        assert_eq!(allocator.free_frames(), 3);

        let a = allocator.allocate().unwrap();
        let b = allocator.allocate().unwrap();
        assert_eq!((a, b), (10, 11));
        assert_eq!(allocator.free_frames(), 1);

        allocator.free(a).unwrap();
        assert_eq!(allocator.free_frames(), 2);
        assert_eq!(allocator.allocate(), Some(10));
        assert_eq!(allocator.free(10), Ok(()));
        assert_eq!(allocator.free(10), Err(KernelError::NotAllocated));
        assert_eq!(allocator.free(500), Err(KernelError::NotAllocated));
    }

    #[test]
    fn frame_allocator_rejects_out_of_range_regions() {
        let mut allocator = FrameAllocator::new();
        assert_eq!(
            allocator.add_region(FrameAllocator::MAX_FRAMES - 1, 2),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(allocator.free(FrameAllocator::MAX_FRAMES), Err(KernelError::OutOfBounds));
        assert_eq!(allocator.add_region(0, 0), Ok(()));
        assert_eq!(allocator.add_region(0, 1), Ok(()));
        assert_eq!(allocator.add_region(0, 1), Err(KernelError::AlreadyManaged));
    }

    #[test]
    fn capabilities_require_explicit_rights() {
        let cap = Capability::new(7, Rights::READ.union(Rights::MAP));
        assert!(cap.allows(Rights::READ));
        assert!(cap.allows(Rights::READ.union(Rights::MAP)));
        assert!(!cap.allows(Rights::WRITE));
        assert!(!Rights::NONE.contains(Rights::READ));
    }
}
