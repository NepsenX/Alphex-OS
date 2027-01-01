//! Minimal bounded scheduler model for M1 host tests.

use crate::KernelError;

pub const MAX_TASKS: usize = 32;
pub const MAX_PRIORITY: u8 = 99;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum TaskClass {
    Idle,
    Normal,
    Realtime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Task {
    pub id: u32,
    pub class: TaskClass,
    pub priority: u8,
    pub budget_ms: u32,
    pub remaining_ms: u32,
    pub ready: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scheduler {
    tasks: [Option<Task>; MAX_TASKS],
}

impl Scheduler {
    pub const fn new() -> Self {
        Self {
            tasks: [None; MAX_TASKS],
        }
    }

    pub fn spawn(
        &mut self,
        id: u32,
        class: TaskClass,
        priority: u8,
        budget_ms: u32,
    ) -> Result<(), KernelError> {
        if priority > MAX_PRIORITY || budget_ms == 0 {
            return Err(KernelError::OutOfBounds);
        }
        if self.find(id).is_some() {
            return Err(KernelError::AlreadyManaged);
        }
        for slot in &mut self.tasks {
            if slot.is_none() {
                *slot = Some(Task {
                    id,
                    class,
                    priority,
                    budget_ms,
                    remaining_ms: budget_ms,
                    ready: true,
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

    pub fn task(&self, id: u32) -> Option<Task> {
        self.find(id).and_then(|index| self.tasks[index])
    }

    /// Pick the highest-class, highest-priority ready task.
    pub fn next_ready(&self) -> Option<u32> {
        self.tasks
            .iter()
            .flatten()
            .filter(|task| task.ready && task.remaining_ms > 0)
            .max_by_key(|task| (task.class, task.priority))
            .map(|task| task.id)
    }

    /// Charge CPU time against a task budget; exhausted tasks leave the ready set.
    pub fn charge(&mut self, id: u32, elapsed_ms: u32) -> Result<(), KernelError> {
        let index = self.find(id).ok_or(KernelError::NotAllocated)?;
        let task = self.tasks[index].as_mut().ok_or(KernelError::NotAllocated)?;
        if elapsed_ms >= task.remaining_ms {
            task.remaining_ms = 0;
            task.ready = false;
        } else {
            task.remaining_ms -= elapsed_ms;
        }
        Ok(())
    }

    /// Reset a task budget for the next scheduling period.
    pub fn refill(&mut self, id: u32) -> Result<(), KernelError> {
        let index = self.find(id).ok_or(KernelError::NotAllocated)?;
        let task = self.tasks[index].as_mut().ok_or(KernelError::NotAllocated)?;
        task.remaining_ms = task.budget_ms;
        task.ready = true;
        Ok(())
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_realtime_before_normal_and_higher_priority() {
        let mut scheduler = Scheduler::new();
        scheduler.spawn(1, TaskClass::Normal, 10, 10).unwrap();
        scheduler.spawn(2, TaskClass::Realtime, 1, 10).unwrap();
        scheduler.spawn(3, TaskClass::Normal, 50, 10).unwrap();
        assert_eq!(scheduler.next_ready(), Some(2));

        scheduler.charge(2, 10).unwrap();
        assert_eq!(scheduler.next_ready(), Some(3));
        scheduler.charge(3, 5).unwrap();
        assert_eq!(scheduler.next_ready(), Some(3));
    }

    #[test]
    fn budget_exhaustion_and_refill() {
        let mut scheduler = Scheduler::new();
        scheduler.spawn(7, TaskClass::Normal, 5, 4).unwrap();
        scheduler.charge(7, 4).unwrap();
        assert_eq!(scheduler.task(7).unwrap().ready, false);
        assert_eq!(scheduler.next_ready(), None);
        scheduler.refill(7).unwrap();
        assert_eq!(scheduler.task(7).unwrap().remaining_ms, 4);
        assert_eq!(scheduler.next_ready(), Some(7));
    }

    #[test]
    fn rejects_invalid_or_duplicate_tasks() {
        let mut scheduler = Scheduler::new();
        assert_eq!(scheduler.spawn(1, TaskClass::Normal, 100, 5), Err(KernelError::OutOfBounds));
        assert_eq!(scheduler.spawn(1, TaskClass::Normal, 1, 0), Err(KernelError::OutOfBounds));
        scheduler.spawn(1, TaskClass::Normal, 1, 5).unwrap();
        assert_eq!(scheduler.spawn(1, TaskClass::Normal, 1, 5), Err(KernelError::AlreadyManaged));
        assert_eq!(scheduler.charge(99, 1), Err(KernelError::NotAllocated));
    }
}
