//! Bounded physical memory map and loader for the early frame allocator.
//!
//! The map is allocation-free and stores at most [`MAX_REGIONS`] regions.
//! Regions are page-aligned, non-empty and non-overlapping. Usable regions can
//! be added to a [`FrameAllocator`] while silently clipping anything outside
//! the allocator's physical frame range.

use crate::{FrameAllocator, KernelError, PhysAddr, PAGE_SIZE};

/// Maximum number of regions a [`MemoryMap`] can hold.
pub const MAX_REGIONS: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionKind {
    Usable,
    Reserved,
    Kernel,
    Bootloader,
    Mmio,
    Bad,
}

/// A contiguous physical memory region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryRegion {
    pub base: PhysAddr,
    pub len: u64,
    pub kind: RegionKind,
}

impl MemoryRegion {
    /// Construct and validate a region.
    ///
    /// A valid region is non-empty, has a page-aligned base and length, and
    /// does not overflow the physical address space.
    pub fn new(base: PhysAddr, len: u64, kind: RegionKind) -> Result<Self, KernelError> {
        let region = Self { base, len, kind };
        region.validate()?;
        Ok(region)
    }

    /// Exclusive end address, or `None` on arithmetic overflow.
    pub const fn end(&self) -> Option<u64> {
        self.base.raw().checked_add(self.len)
    }

    /// Validate page alignment, non-empty length and end overflow.
    pub fn validate(&self) -> Result<(), KernelError> {
        if self.len == 0 {
            return Err(KernelError::OutOfBounds);
        }
        if !self.base.is_page_aligned() || self.len % PAGE_SIZE as u64 != 0 {
            return Err(KernelError::OutOfBounds);
        }
        if self.end().is_none() {
            return Err(KernelError::OutOfBounds);
        }
        Ok(())
    }

    fn overlaps(&self, other: &Self) -> bool {
        let (Some(self_end), Some(other_end)) = (self.end(), other.end()) else {
            return true;
        };
        self.base.raw() < other_end && other.base.raw() < self_end
    }
}

/// Fixed-capacity, ordered-by-insertion physical memory map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryMap {
    regions: [Option<MemoryRegion>; MAX_REGIONS],
    len: usize,
}

impl MemoryMap {
    pub const fn new() -> Self {
        Self {
            regions: [None; MAX_REGIONS],
            len: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Add a validated region, rejecting overlaps and capacity exhaustion.
    pub fn add(&mut self, region: MemoryRegion) -> Result<(), KernelError> {
        region.validate()?;
        if self.len == MAX_REGIONS {
            return Err(KernelError::CapacityExceeded);
        }
        for existing in self.iter() {
            if existing.overlaps(&region) {
                return Err(KernelError::AlreadyManaged);
            }
        }
        self.regions[self.len] = Some(region);
        self.len += 1;
        Ok(())
    }

    /// Iterate over all regions in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &MemoryRegion> {
        self.regions[..self.len]
            .iter()
            .filter_map(|region| region.as_ref())
    }

    /// Iterate over usable regions in insertion order.
    pub fn usable_regions(&self) -> impl Iterator<Item = &MemoryRegion> {
        self.iter().filter(|region| region.kind == RegionKind::Usable)
    }

    /// Total byte length of all usable regions (saturating on overflow).
    pub fn usable_bytes(&self) -> u64 {
        self.usable_regions()
            .fold(0_u64, |total, region| total.saturating_add(region.len))
    }

    /// Add usable frames to `allocator` and return the number of frames added.
    ///
    /// Regions are rounded inward to page boundaries. Frames outside
    /// `0..FrameAllocator::MAX_FRAMES` are skipped rather than treated as an
    /// error. If the allocator already manages any frame in the chosen range,
    /// the underlying `AlreadyManaged` error is propagated.
    pub fn populate_frame_allocator(
        &self,
        allocator: &mut FrameAllocator,
    ) -> Result<usize, KernelError> {
        const PAGE: u128 = PAGE_SIZE as u128;
        const MAX_FRAMES: u128 = FrameAllocator::MAX_FRAMES as u128;
        let mut frames_added = 0_usize;

        for region in self.usable_regions() {
            let base = region.base.raw() as u128;
            let len = region.len as u128;
            let end = base.checked_add(len).unwrap_or(u128::MAX);

            // Round inward: first page boundary at or after base, last page
            // boundary at or before end.
            let first_page = (base + PAGE - 1) / PAGE;
            let end_page = end / PAGE;
            if end_page <= first_page {
                continue;
            }
            if first_page >= MAX_FRAMES {
                continue;
            }
            let first = first_page as usize;
            let last_exclusive = if end_page > MAX_FRAMES {
                FrameAllocator::MAX_FRAMES
            } else {
                end_page as usize
            };
            let count = last_exclusive.saturating_sub(first);
            if count == 0 {
                continue;
            }
            allocator.add_region(first, count)?;
            frames_added += count;
        }

        Ok(frames_added)
    }
}

impl Default for MemoryMap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(base: u64, pages: u64, kind: RegionKind) -> MemoryRegion {
        MemoryRegion::new(
            PhysAddr::new(base),
            pages * PAGE_SIZE as u64,
            kind,
        )
        .unwrap()
    }

    #[test]
    fn region_validates_alignment_length_and_overflow() {
        assert!(MemoryRegion::new(PhysAddr::new(0), PAGE_SIZE as u64, RegionKind::Usable).is_ok());
        assert_eq!(
            MemoryRegion::new(PhysAddr::new(0), 0, RegionKind::Usable),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(
            MemoryRegion::new(PhysAddr::new(1), PAGE_SIZE as u64, RegionKind::Usable),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(
            MemoryRegion::new(PhysAddr::new(0), PAGE_SIZE as u64 + 1, RegionKind::Usable),
            Err(KernelError::OutOfBounds)
        );
        let overflowing = MemoryRegion {
            base: PhysAddr::new(u64::MAX - PAGE_SIZE as u64 + 1),
            len: PAGE_SIZE as u64,
            kind: RegionKind::Usable,
        };
        assert_eq!(overflowing.end(), None);
        assert_eq!(overflowing.validate(), Err(KernelError::OutOfBounds));
    }

    #[test]
    fn memory_map_rejects_overlaps_and_tracks_usable_bytes() {
        let mut map = MemoryMap::new();
        assert!(map.is_empty());
        map.add(region(0, 4, RegionKind::Usable)).unwrap();
        map.add(region(4 * PAGE_SIZE as u64, 2, RegionKind::Kernel))
            .unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map.usable_bytes(), 4 * PAGE_SIZE as u64);
        assert_eq!(map.usable_regions().count(), 1);

        let overlap = region(PAGE_SIZE as u64, 1, RegionKind::Reserved);
        assert_eq!(map.add(overlap), Err(KernelError::AlreadyManaged));
        let adjacent = region(6 * PAGE_SIZE as u64, 3, RegionKind::Usable);
        map.add(adjacent).unwrap();
        assert_eq!(map.usable_bytes(), 7 * PAGE_SIZE as u64);
        assert_eq!(map.iter().count(), 3);
    }

    #[test]
    fn memory_map_enforces_capacity() {
        let mut map = MemoryMap::new();
        for index in 0..MAX_REGIONS as u64 {
            map.add(region(index * PAGE_SIZE as u64, 1, RegionKind::Reserved))
                .unwrap();
        }
        assert_eq!(
            map.add(region(MAX_REGIONS as u64 * PAGE_SIZE as u64, 1, RegionKind::Usable)),
            Err(KernelError::CapacityExceeded)
        );
        assert_eq!(map.len(), MAX_REGIONS);
    }

    #[test]
    fn populate_adds_only_usable_frames() {
        let mut map = MemoryMap::new();
        map.add(region(0, 2, RegionKind::Kernel)).unwrap();
        map.add(region(2 * PAGE_SIZE as u64, 3, RegionKind::Usable))
            .unwrap();
        map.add(region(5 * PAGE_SIZE as u64, 1, RegionKind::Reserved))
            .unwrap();
        map.add(region(8 * PAGE_SIZE as u64, 2, RegionKind::Usable))
            .unwrap();

        let mut allocator = FrameAllocator::new();
        let added = map.populate_frame_allocator(&mut allocator).unwrap();
        assert_eq!(added, 5);
        assert_eq!(allocator.managed_frames(), 5);
        assert_eq!(allocator.free_frames(), 5);
        assert_eq!(allocator.allocate(), Some(2));
        assert_eq!(allocator.allocate(), Some(3));
        assert_eq!(allocator.allocate(), Some(4));
        assert_eq!(allocator.allocate(), Some(8));
        assert_eq!(allocator.allocate(), Some(9));
        assert_eq!(allocator.allocate(), None);
    }

    #[test]
    fn populate_skips_frames_outside_allocator_range() {
        let mut map = MemoryMap::new();
        map.add(region(0, 2, RegionKind::Usable)).unwrap();
        let beyond = FrameAllocator::MAX_FRAMES as u64 * PAGE_SIZE as u64;
        map.add(region(beyond, 4, RegionKind::Usable)).unwrap();
        map.add(region(beyond * 4, 4, RegionKind::Usable)).unwrap();

        let mut allocator = FrameAllocator::new();
        let added = map.populate_frame_allocator(&mut allocator).unwrap();
        assert_eq!(added, 2);
        assert_eq!(allocator.managed_frames(), 2);
        assert_eq!(map.usable_bytes(), 10 * PAGE_SIZE as u64);
    }

    #[test]
    fn populate_rounds_unaligned_regions_inward() {
        // Bypass validation with public fields to verify defensive rounding.
        let mut map = MemoryMap::new();
        map.regions[0] = Some(MemoryRegion {
            base: PhysAddr::new(PAGE_SIZE as u64 - 100),
            len: PAGE_SIZE as u64 + 200,
            kind: RegionKind::Usable,
        });
        map.len = 1;

        let mut allocator = FrameAllocator::new();
        let added = map.populate_frame_allocator(&mut allocator).unwrap();
        assert_eq!(added, 1);
        assert_eq!(allocator.allocate(), Some(1));
        assert_eq!(allocator.allocate(), None);

        // A region that contains no complete page adds nothing.
        let mut tiny = MemoryMap::new();
        tiny.regions[0] = Some(MemoryRegion {
            base: PhysAddr::new(100),
            len: 200,
            kind: RegionKind::Usable,
        });
        tiny.len = 1;
        let mut allocator = FrameAllocator::new();
        assert_eq!(tiny.populate_frame_allocator(&mut allocator), Ok(0));
    }

    #[test]
    fn populate_propagates_allocator_overlap() {
        let mut map = MemoryMap::new();
        map.add(region(PAGE_SIZE as u64, 2, RegionKind::Usable))
            .unwrap();
        let mut allocator = FrameAllocator::new();
        allocator.add_region(1, 1).unwrap();
        assert_eq!(
            map.populate_frame_allocator(&mut allocator),
            Err(KernelError::AlreadyManaged)
        );
    }
}
