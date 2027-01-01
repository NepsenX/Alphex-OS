//! Sliding-window anti-replay tracking over 64-bit sequence numbers.

use crate::P2pError;

/// Sliding-window anti-replay filter over `u64` sequence numbers.
///
/// Bit `n` of the internal `u128` bitmap records whether `highest_seen - n`
/// has been accepted. The window size is bounded to `1..=128`, so every
/// shift is strictly smaller than the 128-bit width and can never panic.
#[derive(Clone, Debug)]
pub struct ReplayWindow {
    window_size: u8,
    highest: Option<u64>,
    seen: u128,
}

impl ReplayWindow {
    pub const MAX_WINDOW_SIZE: u8 = 128;

    pub fn new(window_size: u8) -> Result<Self, P2pError> {
        if !(1..=Self::MAX_WINDOW_SIZE).contains(&window_size) {
            return Err(P2pError::InvalidWindowSize);
        }
        Ok(Self {
            window_size,
            highest: None,
            seen: 0,
        })
    }

    pub fn window_size(&self) -> u8 {
        self.window_size
    }

    pub fn highest_seen(&self) -> Option<u64> {
        self.highest
    }

    /// Accept and record `seq`, rejecting duplicates and stale sequence
    /// numbers outside the configured window.
    pub fn check_and_record(&mut self, seq: u64) -> Result<(), P2pError> {
        let Some(highest) = self.highest else {
            self.highest = Some(seq);
            self.seen = 1;
            return Ok(());
        };

        if seq > highest {
            let diff = seq - highest;
            if diff >= self.window_size as u64 {
                self.seen = 1;
            } else {
                // `diff < window_size <= 128`, so `diff` fits in 0..=127.
                self.seen = (self.seen << (diff as u32)) | 1;
                if self.window_size < 128 {
                    self.seen &= (1_u128 << self.window_size) - 1;
                }
            }
            self.highest = Some(seq);
            return Ok(());
        }

        let offset = highest - seq;
        if offset >= self.window_size as u64 {
            return Err(P2pError::SequenceTooOld);
        }
        // `offset < window_size <= 128`, so `offset` fits in 0..=127.
        let mask = 1_u128 << (offset as u32);
        if self.seen & mask != 0 {
            return Err(P2pError::ReplayDetected);
        }
        self.seen |= mask;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_accepts_in_order_sequences() {
        let mut window = ReplayWindow::new(64).unwrap();
        assert_eq!(window.highest_seen(), None);
        for seq in 0..10 {
            assert_eq!(window.check_and_record(seq), Ok(()));
            assert_eq!(window.highest_seen(), Some(seq));
        }
        assert_eq!(window.check_and_record(10), Ok(()));
        assert_eq!(window.highest_seen(), Some(10));
    }

    #[test]
    fn replay_rejects_duplicates() {
        let mut window = ReplayWindow::new(64).unwrap();
        assert_eq!(window.check_and_record(42), Ok(()));
        assert_eq!(window.check_and_record(42), Err(P2pError::ReplayDetected));
        assert_eq!(window.check_and_record(41), Ok(()));
        assert_eq!(window.check_and_record(41), Err(P2pError::ReplayDetected));
        assert_eq!(window.highest_seen(), Some(42));
    }

    #[test]
    fn replay_accepts_out_of_order_within_window() {
        let mut window = ReplayWindow::new(8).unwrap();
        assert_eq!(window.check_and_record(100), Ok(()));
        assert_eq!(window.check_and_record(95), Ok(()));
        assert_eq!(window.check_and_record(99), Ok(()));
        assert_eq!(window.check_and_record(93), Ok(()));
        assert_eq!(window.check_and_record(92), Err(P2pError::SequenceTooOld));
        assert_eq!(window.check_and_record(95), Err(P2pError::ReplayDetected));
        assert_eq!(window.highest_seen(), Some(100));
    }

    #[test]
    fn replay_rejects_too_old_sequences() {
        let mut window = ReplayWindow::new(4).unwrap();
        assert_eq!(window.check_and_record(10), Ok(()));
        assert_eq!(window.check_and_record(6), Err(P2pError::SequenceTooOld));
        assert_eq!(window.check_and_record(5), Err(P2pError::SequenceTooOld));
        assert_eq!(window.check_and_record(7), Ok(()));
        assert_eq!(window.check_and_record(7), Err(P2pError::ReplayDetected));
    }

    #[test]
    fn replay_huge_jump_clears_window_without_panic() {
        let mut window = ReplayWindow::new(128).unwrap();
        assert_eq!(window.check_and_record(5), Ok(()));
        assert_eq!(window.check_and_record(u64::MAX), Ok(()));
        assert_eq!(window.highest_seen(), Some(u64::MAX));
        assert_eq!(
            window.check_and_record(u64::MAX - 127),
            Ok(())
        );
        assert_eq!(
            window.check_and_record(u64::MAX - 128),
            Err(P2pError::SequenceTooOld)
        );
        assert_eq!(
            window.check_and_record(u64::MAX - 127),
            Err(P2pError::ReplayDetected)
        );
        assert_eq!(window.check_and_record(5), Err(P2pError::SequenceTooOld));
    }

    #[test]
    fn replay_window_size_bounds_are_validated() {
        assert_eq!(ReplayWindow::new(0).unwrap_err(), P2pError::InvalidWindowSize);
        assert_eq!(ReplayWindow::new(129).unwrap_err(), P2pError::InvalidWindowSize);
        assert_eq!(ReplayWindow::new(255).unwrap_err(), P2pError::InvalidWindowSize);
        assert!(ReplayWindow::new(1).is_ok());
        assert!(ReplayWindow::new(64).is_ok());
        assert!(ReplayWindow::new(128).is_ok());
    }

    #[test]
    fn replay_window_of_one_only_accepts_strictly_increasing() {
        let mut window = ReplayWindow::new(1).unwrap();
        assert_eq!(window.check_and_record(0), Ok(()));
        assert_eq!(window.check_and_record(0), Err(P2pError::ReplayDetected));
        assert_eq!(window.check_and_record(1), Ok(()));
        assert_eq!(window.check_and_record(0), Err(P2pError::SequenceTooOld));
        assert_eq!(window.check_and_record(u64::MAX), Ok(()));
        assert_eq!(window.check_and_record(u64::MAX), Err(P2pError::ReplayDetected));
    }

    #[test]
    fn replay_handles_zero_and_large_gaps() {
        let mut window = ReplayWindow::new(64).unwrap();
        assert_eq!(window.check_and_record(0), Ok(()));
        assert_eq!(window.highest_seen(), Some(0));
        assert_eq!(window.check_and_record(1 << 40), Ok(()));
        assert_eq!(window.check_and_record(0), Err(P2pError::SequenceTooOld));
        assert_eq!(window.check_and_record(1 << 40), Err(P2pError::ReplayDetected));
    }
}
