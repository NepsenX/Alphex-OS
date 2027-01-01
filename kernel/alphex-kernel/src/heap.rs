//! Safe, allocation-free bump allocator over a caller-provided byte slice.
//!
//! Alignment is tracked relative to the start of the backing buffer. This is
//! intended as an early-boot heap prototype; typed allocations are left to
//! callers because `&mut [u8]` alone cannot guarantee pointer provenance or
//! alignment for arbitrary `T` in safe Rust.

/// Counters describing a [`BumpAllocator`]'s lifetime since construction or the
/// last [`BumpAllocator::reset`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BumpStats {
    pub capacity: usize,
    pub used: usize,
    pub allocations: usize,
    pub failures: usize,
}

/// Bump allocator over a borrowed mutable byte buffer.
#[derive(Debug)]
pub struct BumpAllocator<'a> {
    buffer: &'a mut [u8],
    offset: usize,
    stats: BumpStats,
}

impl<'a> BumpAllocator<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        let capacity = buffer.len();
        Self {
            buffer,
            offset: 0,
            stats: BumpStats {
                capacity,
                used: 0,
                allocations: 0,
                failures: 0,
            },
        }
    }

    /// Allocate `size` bytes aligned to `align` bytes.
    ///
    /// `align` must be a non-zero power of two. Zero-sized requests are
    /// rejected and count as failures. If `zeroed` is true the returned bytes
    /// are cleared. Returns `None` (and increments `failures`) on invalid
    /// arguments, arithmetic overflow, or insufficient remaining space.
    pub fn alloc_bytes(
        &mut self,
        size: usize,
        align: usize,
        zeroed: bool,
    ) -> Option<&mut [u8]> {
        if size == 0 || align == 0 || !align.is_power_of_two() {
            self.stats.failures = self.stats.failures.saturating_add(1);
            return None;
        }
        let Some(aligned) = self.offset.checked_add(align - 1).map(|v| v & !(align - 1)) else {
            self.stats.failures = self.stats.failures.saturating_add(1);
            return None;
        };
        let Some(end) = aligned.checked_add(size) else {
            self.stats.failures = self.stats.failures.saturating_add(1);
            return None;
        };
        if aligned > self.buffer.len() || end > self.buffer.len() {
            self.stats.failures = self.stats.failures.saturating_add(1);
            return None;
        }
        if zeroed {
            self.buffer[aligned..end].fill(0);
        }
        self.offset = end;
        self.stats.used = end;
        self.stats.allocations = self.stats.allocations.saturating_add(1);
        Some(&mut self.buffer[aligned..end])
    }

    /// Reset the bump cursor and counters. The backing buffer and its contents
    /// are untouched; `capacity` is preserved.
    pub fn reset(&mut self) {
        self.offset = 0;
        self.stats.used = 0;
        self.stats.allocations = 0;
        self.stats.failures = 0;
    }

    pub const fn stats(&self) -> BumpStats {
        self.stats
    }

    pub const fn capacity(&self) -> usize {
        self.buffer.len()
    }

    pub const fn used(&self) -> usize {
        self.offset
    }

    pub const fn remaining(&self) -> usize {
        self.buffer.len() - self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_allocates_with_alignment() {
        let mut storage = [0_u8; 64];
        let mut heap = BumpAllocator::new(&mut storage);
        let first = heap.alloc_bytes(1, 1, false).unwrap();
        first[0] = 0xaa;
        // Cursor is at 1, so an 8-byte aligned block starts at offset 8.
        let second = heap.alloc_bytes(4, 8, false).unwrap();
        assert_eq!(second.len(), 4);
        let second_ptr = second.as_ptr() as usize;
        let base_ptr = heap.buffer.as_ptr() as usize;
        assert_eq!((second_ptr - base_ptr) % 8, 0);
        assert_eq!(heap.used(), 12);
        let stats = heap.stats();
        assert_eq!(stats.capacity, 64);
        assert_eq!(stats.used, 12);
        assert_eq!(stats.allocations, 2);
        assert_eq!(stats.failures, 0);
    }

    #[test]
    fn heap_zeroes_only_when_requested() {
        let mut storage = [0x55_u8; 32];
        let mut heap = BumpAllocator::new(&mut storage);
        let dirty = heap.alloc_bytes(4, 1, false).unwrap();
        assert_eq!(dirty, &[0x55, 0x55, 0x55, 0x55]);
        let clean = heap.alloc_bytes(4, 1, true).unwrap();
        assert_eq!(clean, &[0, 0, 0, 0]);
    }

    #[test]
    fn heap_rejects_invalid_alignment_and_zero_size() {
        let mut storage = [0_u8; 16];
        let mut heap = BumpAllocator::new(&mut storage);
        assert!(heap.alloc_bytes(4, 0, false).is_none());
        assert!(heap.alloc_bytes(4, 3, false).is_none());
        assert!(heap.alloc_bytes(0, 4, false).is_none());
        assert_eq!(heap.used(), 0);
        let stats = heap.stats();
        assert_eq!(stats.allocations, 0);
        assert_eq!(stats.failures, 3);
    }

    #[test]
    fn heap_reports_exhaustion_without_partial_allocation() {
        let mut storage = [0_u8; 16];
        let mut heap = BumpAllocator::new(&mut storage);
        assert!(heap.alloc_bytes(12, 1, false).is_some());
        assert!(heap.alloc_bytes(8, 1, false).is_none());
        assert_eq!(heap.used(), 12);
        // Padding that would not fit is also rejected.
        assert!(heap.alloc_bytes(1, 8, false).is_none());
        let stats = heap.stats();
        assert_eq!(stats.used, 12);
        assert_eq!(stats.allocations, 1);
        assert_eq!(stats.failures, 2);
        assert_eq!(heap.remaining(), 4);
    }

    #[test]
    fn heap_reset_restores_capacity_and_counters() {
        let mut storage = [0_u8; 24];
        let mut heap = BumpAllocator::new(&mut storage);
        heap.alloc_bytes(16, 1, true).unwrap();
        heap.alloc_bytes(64, 1, false);
        assert_eq!(heap.used(), 16);
        heap.reset();
        assert_eq!(heap.used(), 0);
        assert_eq!(heap.remaining(), 24);
        let stats = heap.stats();
        assert_eq!(
            stats,
            BumpStats {
                capacity: 24,
                used: 0,
                allocations: 0,
                failures: 0,
            }
        );
        let again = heap.alloc_bytes(8, 2, false).unwrap();
        assert_eq!(again.len(), 8);
        assert_eq!(heap.stats().allocations, 1);
    }
}
