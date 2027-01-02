//! Deterministic host-testable preemptive time-slice scheduler model (M10a).
//!
//! This module is a pure model used to validate general preemption policy
//! before wiring it into the boot kernel. It uses fixed-size state, no heap
//! allocation and no `unsafe`.

use crate::KernelError;
use crate::scheduler::{MAX_PRIORITY, MAX_TASKS, TaskClass};

/// Default time slice for a spawned task, in milliseconds/ticks.
pub const DEFAULT_SLICE_MS: u32 = 4;
/// Wait time that earns one priority-aging step.
pub const AGING_QUANTUM_MS: u32 = 10;

/// Run state of a task in the preemptive model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunState {
    Ready,
    Running,
    Blocked,
}

/// One task tracked by the preemptive scheduler model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreemptiveTask {
    pub id: u32,
    pub class: TaskClass,
    /// Base priority in `0..=MAX_PRIORITY`; aging is applied on top without
    /// mutating this value.
    pub priority: u8,
    pub slice_ms: u32,
    pub remaining_ms: u32,
    pub state: RunState,
    waited_ms: u64,
}

impl PreemptiveTask {
    fn effective_priority(&self) -> u8 {
        let steps = (self.waited_ms / u64::from(AGING_QUANTUM_MS)).min(u64::from(MAX_PRIORITY));
        let bonus = steps as u8;
        self.priority.saturating_add(bonus).min(MAX_PRIORITY)
    }
}

/// Bounded preemptive scheduler model with round-robin selection, priority
/// classes and wait-time priority aging.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreemptiveScheduler {
    tasks: [Option<PreemptiveTask>; MAX_TASKS],
    current: Option<u32>,
    /// Next slot index to start a round-robin tie-break scan from.
    cursor: usize,
}

impl PreemptiveScheduler {
    pub const fn new() -> Self {
        Self {
            tasks: [None; MAX_TASKS],
            current: None,
            cursor: 0,
        }
    }

    /// Add a ready task with a fresh time slice.
    pub fn spawn(
        &mut self,
        id: u32,
        class: TaskClass,
        priority: u8,
        slice_ms: u32,
    ) -> Result<(), KernelError> {
        if priority > MAX_PRIORITY || slice_ms == 0 {
            return Err(KernelError::OutOfBounds);
        }
        if self.find(id).is_some() {
            return Err(KernelError::AlreadyManaged);
        }
        for slot in &mut self.tasks {
            if slot.is_none() {
                *slot = Some(PreemptiveTask {
                    id,
                    class,
                    priority,
                    slice_ms,
                    remaining_ms: slice_ms,
                    state: RunState::Ready,
                    waited_ms: 0,
                });
                return Ok(());
            }
        }
        Err(KernelError::CapacityExceeded)
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.tasks
            .iter()
            .position(|slot| slot.is_some_and(|task| task.id == id))
    }

    pub fn task(&self, id: u32) -> Option<PreemptiveTask> {
        self.find(id).and_then(|index| self.tasks[index])
    }

    pub fn current(&self) -> Option<u32> {
        self.current
    }

    /// Base priority plus wait-time aging, clamped to `MAX_PRIORITY`.
    pub fn effective_priority(&self, id: u32) -> Option<u8> {
        self.task(id).map(|task| task.effective_priority())
    }

    fn age_ready(&mut self, elapsed_ms: u32, exclude: Option<u32>) {
        if elapsed_ms == 0 {
            return;
        }
        for slot in &mut self.tasks {
            if let Some(task) = slot {
                if task.state == RunState::Ready && Some(task.id) != exclude {
                    task.waited_ms = task.waited_ms.saturating_add(u64::from(elapsed_ms));
                }
            }
        }
    }

    /// Pick the highest `(class, effective priority)` ready task, breaking
    /// ties in round-robin order starting at `self.cursor`.
    fn pick_next(&self) -> Option<usize> {
        let mut best: Option<(usize, (TaskClass, u8))> = None;
        let mut offset = 0usize;
        while offset < MAX_TASKS {
            let index = (self.cursor + offset) % MAX_TASKS;
            if let Some(task) = self.tasks[index] {
                if task.state == RunState::Ready {
                    let score = (task.class, task.effective_priority());
                    if best.is_none_or(|(_, best_score)| score > best_score) {
                        best = Some((index, score));
                    }
                }
            }
            offset += 1;
        }
        best.map(|(index, _)| index)
    }

    fn install_current(&mut self, index: usize) -> Option<u32> {
        let task = self.tasks[index].as_mut()?;
        task.state = RunState::Running;
        task.remaining_ms = task.slice_ms;
        task.waited_ms = 0;
        let id = task.id;
        self.current = Some(id);
        self.cursor = (index + 1) % MAX_TASKS;
        Some(id)
    }

    /// Ensure a task is running and return it, scheduling the first ready task
    /// if the scheduler was idle.
    pub fn start(&mut self) -> Option<u32> {
        if let Some(current) = self.current {
            return Some(current);
        }
        let index = self.pick_next()?;
        self.install_current(index)
    }

    /// Advance time by `elapsed_ms`.
    ///
    /// Returns `Ok(Some(id))` when the running task changed to `id`, or
    /// `Ok(None)` when the current task kept running (or none is ready).
    /// When the running task's slice expires, it returns to `Ready` and the
    /// next ready task is selected; a lone runnable task simply gets a fresh
    /// slice.
    pub fn tick(&mut self, elapsed_ms: u32) -> Result<Option<u32>, KernelError> {
        if elapsed_ms == 0 {
            return Ok(None);
        }
        let Some(current_id) = self.current else {
            let Some(index) = self.pick_next() else {
                return Ok(None);
            };
            return Ok(self.install_current(index));
        };
        let current_index = self.find(current_id).ok_or(KernelError::NotAllocated)?;
        let expired = {
            let task = self.tasks[current_index]
                .as_mut()
                .ok_or(KernelError::NotAllocated)?;
            if task.state != RunState::Running {
                return Err(KernelError::NotAllocated);
            }
            if elapsed_ms >= task.remaining_ms {
                task.remaining_ms = 0;
                true
            } else {
                task.remaining_ms -= elapsed_ms;
                false
            }
        };
        if !expired {
            self.age_ready(elapsed_ms, Some(current_id));
            return Ok(None);
        }
        if let Some(task) = self.tasks[current_index].as_mut() {
            task.state = RunState::Ready;
        }
        self.age_ready(elapsed_ms, Some(current_id));
        let Some(next_index) = self.pick_next() else {
            // Defensive fallback: the expired task was the only runnable one.
            let task = self.tasks[current_index]
                .as_mut()
                .ok_or(KernelError::NotAllocated)?;
            task.state = RunState::Running;
            task.remaining_ms = task.slice_ms;
            return Ok(None);
        };
        let next_id = self
            .tasks[next_index]
            .ok_or(KernelError::NotAllocated)?
            .id;
        if next_index == current_index {
            self.install_current(next_index);
            return Ok(None);
        }
        let Some(installed) = self.install_current(next_index) else {
            return Err(KernelError::NotAllocated);
        };
        debug_assert_eq!(installed, next_id);
        Ok(Some(next_id))
    }

    /// Block a task. If it is the running task, schedule the next ready task
    /// and return `Ok(Some(next_id))`; otherwise return `Ok(None)`. Blocking
    /// an already blocked task is a no-op.
    pub fn block(&mut self, id: u32) -> Result<Option<u32>, KernelError> {
        let index = self.find(id).ok_or(KernelError::NotAllocated)?;
        let was_current = self.current == Some(id);
        if let Some(task) = self.tasks[index].as_mut() {
            if task.state == RunState::Blocked {
                return Ok(None);
            }
            task.state = RunState::Blocked;
            task.remaining_ms = 0;
            task.waited_ms = 0;
        }
        if !was_current {
            return Ok(None);
        }
        self.current = None;
        let Some(next_index) = self.pick_next() else {
            return Ok(None);
        };
        Ok(self.install_current(next_index))
    }

    /// Wake a blocked task. The task becomes ready and gets a fresh slice;
    /// the caller may call `tick` to schedule it if no task is running.
    pub fn unblock(&mut self, id: u32) -> Result<(), KernelError> {
        let index = self.find(id).ok_or(KernelError::NotAllocated)?;
        let task = self.tasks[index]
            .as_mut()
            .ok_or(KernelError::NotAllocated)?;
        if task.state == RunState::Blocked {
            task.state = RunState::Ready;
            task.remaining_ms = task.slice_ms;
            task.waited_ms = 0;
        }
        Ok(())
    }

    /// Cooperative yield from the running task. Returns `Ok(Some(next_id))`
    /// if the running task changed, otherwise `Ok(None)`.
    pub fn yield_now(&mut self) -> Result<Option<u32>, KernelError> {
        let Some(current_id) = self.current else {
            let Some(index) = self.pick_next() else {
                return Ok(None);
            };
            return Ok(self.install_current(index));
        };
        let current_index = self.find(current_id).ok_or(KernelError::NotAllocated)?;
        if let Some(task) = self.tasks[current_index].as_mut() {
            if task.state != RunState::Running {
                return Err(KernelError::NotAllocated);
            }
            task.state = RunState::Ready;
            task.remaining_ms = task.slice_ms;
            task.waited_ms = 0;
        }
        let Some(next_index) = self.pick_next() else {
            self.install_current(current_index);
            return Ok(None);
        };
        if next_index == current_index {
            self.install_current(current_index);
            return Ok(None);
        }
        Ok(self.install_current(next_index))
    }
}

impl Default for PreemptiveScheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_expiry_round_robins_and_refills() {
        let mut scheduler = PreemptiveScheduler::new();
        scheduler.spawn(1, TaskClass::Normal, 10, 4).unwrap();
        scheduler.spawn(2, TaskClass::Normal, 10, 4).unwrap();
        assert_eq!(scheduler.start(), Some(1));

        assert_eq!(scheduler.tick(3).unwrap(), None);
        assert_eq!(scheduler.task(1).unwrap().remaining_ms, 1);
        assert_eq!(scheduler.tick(1).unwrap(), Some(2));
        assert_eq!(scheduler.task(1).unwrap().state, RunState::Ready);
        assert_eq!(scheduler.task(2).unwrap().remaining_ms, 4);

        assert_eq!(scheduler.tick(4).unwrap(), Some(1));
        assert_eq!(scheduler.current(), Some(1));
    }

    #[test]
    fn blocked_tasks_are_excluded_and_wake_up() {
        let mut scheduler = PreemptiveScheduler::new();
        scheduler.spawn(1, TaskClass::Normal, 10, 4).unwrap();
        scheduler.spawn(2, TaskClass::Normal, 10, 4).unwrap();
        scheduler.spawn(3, TaskClass::Normal, 10, 4).unwrap();
        assert_eq!(scheduler.start(), Some(1));

        assert_eq!(scheduler.block(2).unwrap(), None);
        assert_eq!(scheduler.task(2).unwrap().state, RunState::Blocked);
        assert_eq!(scheduler.tick(4).unwrap(), Some(3));

        // Blocking the running task switches to the next ready peer.
        assert_eq!(scheduler.block(3).unwrap(), Some(1));
        assert_eq!(scheduler.unblock(2).unwrap(), ());
        assert_eq!(scheduler.tick(4).unwrap(), Some(2));

        assert_eq!(scheduler.block(2).unwrap(), Some(1));
        assert_eq!(scheduler.current(), Some(1));
        assert_eq!(scheduler.block(1).unwrap(), None);
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.tick(4).unwrap(), None);
        scheduler.unblock(2).unwrap();
        assert_eq!(scheduler.tick(4).unwrap(), Some(2));
        assert_eq!(scheduler.current(), Some(2));
    }

    #[test]
    fn priority_aging_prevents_normal_class_starvation() {
        let mut scheduler = PreemptiveScheduler::new();
        // Low-priority task is spawned first; high-priority task wins first.
        scheduler.spawn(1, TaskClass::Normal, 1, 4).unwrap();
        scheduler.spawn(2, TaskClass::Normal, 20, 4).unwrap();
        assert_eq!(scheduler.start(), Some(2));

        let mut low_ran_at = None;
        for step in 1..=60u32 {
            if scheduler.tick(4).unwrap() == Some(1) {
                low_ran_at = Some(step);
                break;
            }
        }
        assert_eq!(low_ran_at, Some(48));
        // Scheduling resets the wait-time aging bonus to the base priority.
        assert_eq!(scheduler.effective_priority(1), Some(1));
        assert_eq!(scheduler.current(), Some(1));

        // After the low task's slice expires, the high-priority task runs again.
        assert_eq!(scheduler.tick(4).unwrap(), Some(2));
    }

    #[test]
    fn realtime_class_is_not_overtaken_by_normal_aging() {
        let mut scheduler = PreemptiveScheduler::new();
        scheduler.spawn(1, TaskClass::Normal, 99, 4).unwrap();
        scheduler.spawn(2, TaskClass::Realtime, 0, 4).unwrap();
        assert_eq!(scheduler.start(), Some(2));
        for _ in 0..64 {
            assert_eq!(scheduler.tick(4).unwrap(), None);
        }
        assert_eq!(scheduler.current(), Some(2));
        // Aging is still recorded for the normal task.
        assert_eq!(scheduler.effective_priority(1), Some(99));
    }

    #[test]
    fn idle_when_all_blocked_and_rejects_bad_input() {
        let mut scheduler = PreemptiveScheduler::new();
        assert_eq!(
            scheduler.spawn(1, TaskClass::Normal, 100, 4),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(
            scheduler.spawn(1, TaskClass::Normal, 1, 0),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(scheduler.block(99), Err(KernelError::NotAllocated));
        assert_eq!(scheduler.tick(0).unwrap(), None);

        scheduler.spawn(1, TaskClass::Normal, 1, 4).unwrap();
        scheduler.spawn(2, TaskClass::Normal, 1, 4).unwrap();
        assert_eq!(
            scheduler.spawn(1, TaskClass::Normal, 1, 4),
            Err(KernelError::AlreadyManaged)
        );
        assert_eq!(scheduler.start(), Some(1));
        assert_eq!(scheduler.block(1).unwrap(), Some(2));
        assert_eq!(scheduler.block(2).unwrap(), None);
        assert_eq!(scheduler.tick(4).unwrap(), None);
        scheduler.unblock(2).unwrap();
        assert_eq!(scheduler.tick(4).unwrap(), Some(2));
        assert_eq!(scheduler.current(), Some(2));
    }
}
