//! Deterministic fixed-capacity process lifecycle model (M10b).
//!
//! This is a pure host-testable model for process identity, state transitions,
//! exit and reaping semantics. It uses fixed-size storage, no heap allocation
//! and no `unsafe`.
//!
//! # Lifecycle rules
//!
//! * `spawn` creates a `Ready` process and allocates a non-zero PID. PIDs are
//!   monotonic and wrap through `u32::MAX -> 1`, skipping PIDs that are still
//!   present in the table.
//! * A spawned child records its parent. The parent must exist and must not
//!   already be an exited zombie.
//! * `exit` moves a live process (`Ready`, `Running` or `Blocked`) to `Exited`
//!   and stores its exit code. The slot and PID remain reserved until the
//!   parent reaps the zombie, so a zombie cannot leak silently.
//! * `wait_child` and `wait_any` reap an exited child and return a
//!   [`WaitOutcome`] whose state is [`ProcessState::Reaped`]. Reaping frees the
//!   slot, allowing its capacity and PID to be reused. A reaped PID no longer
//!   exists in the table.
//! * When a process exits, its living children are reparented to `None`
//!   (kernel-owned), and any of its children that were already exited zombies
//!   are reaped immediately.
//! * A process without a parent is kernel-owned. It cannot be waited on by a
//!   user parent, so it is reaped immediately when it exits. Kernel-owned
//!   processes therefore never leave zombies.

/// Maximum number of process slots in the fixed-capacity process table.
pub const MAX_PROCESSES: usize = 64;

/// Process identifier. PID `0` is reserved and never allocated.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Pid(u32);

impl Pid {
    /// Construct a PID, rejecting the reserved value `0`.
    pub const fn new(raw: u32) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }

    /// Return the raw numeric PID.
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Lifecycle state of a process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessState {
    Ready,
    Running,
    Blocked,
    /// Terminated, awaiting reaping by its parent. Holds the exit code, the
    /// process slot and its PID.
    Exited,
    /// Terminal state reported by [`WaitOutcome`]; reaped processes have no
    /// remaining slot in the table.
    Reaped,
}

/// One process record stored in the table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Process {
    pub pid: Pid,
    /// `None` means kernel-owned (no user parent).
    pub parent: Option<Pid>,
    pub state: ProcessState,
    /// Present only while the process is in [`ProcessState::Exited`].
    pub exit_code: Option<i32>,
}

/// Result of successfully reaping a child.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaitOutcome {
    pub pid: Pid,
    pub state: ProcessState,
    pub exit_code: i32,
}

/// Errors returned by process lifecycle operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleError {
    /// All process slots are occupied.
    ProcessLimit,
    /// PID is not present in the table (unknown or already reaped).
    UnknownProcess,
    /// The supplied parent does not exist or is already an exited zombie.
    InvalidParent,
    /// A process attempted to wait on itself.
    SelfWait,
    /// The target process is not a direct child of the waiting parent.
    NotParent,
    /// `wait_any` was called on a process with no children.
    NoChildren,
    /// A child exists but has not exited yet.
    WouldBlock,
    /// The requested state transition is not valid from the current state.
    InvalidTransition,
}

/// Fixed-capacity process table with deterministic PID allocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessTable {
    slots: [Option<Process>; MAX_PROCESSES],
    next_pid: Pid,
    live: usize,
}

impl ProcessTable {
    /// Create an empty table whose first allocated PID is `1`.
    pub const fn new() -> Self {
        // `1` is always a valid non-zero PID.
        let next_pid = match Pid::new(1) {
            Some(pid) => pid,
            None => unreachable!(),
        };
        Self {
            slots: [None; MAX_PROCESSES],
            next_pid,
            live: 0,
        }
    }

    /// Number of process slots currently occupied (including exited zombies).
    pub const fn len(&self) -> usize {
        self.live
    }

    pub const fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub const fn capacity(&self) -> usize {
        MAX_PROCESSES
    }

    fn index_of(&self, pid: Pid) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.is_some_and(|process| process.pid == pid))
    }

    fn slot_mut(&mut self, pid: Pid) -> Result<&mut Process, LifecycleError> {
        let index = self.index_of(pid).ok_or(LifecycleError::UnknownProcess)?;
        self.slots[index]
            .as_mut()
            .ok_or(LifecycleError::UnknownProcess)
    }

    /// Look up a process by PID.
    pub fn process(&self, pid: Pid) -> Option<Process> {
        self.index_of(pid).and_then(|index| self.slots[index])
    }

    fn next_candidate(raw: u32) -> u32 {
        if raw == u32::MAX { 1 } else { raw + 1 }
    }

    fn allocate_pid(&mut self) -> Result<Pid, LifecycleError> {
        let mut candidate = self.next_pid.raw();
        // With at most MAX_PROCESSES - 1 other active PIDs, checking
        // MAX_PROCESSES + 1 consecutive non-zero candidates is sufficient.
        for _ in 0..=MAX_PROCESSES {
            if candidate == 0 {
                candidate = 1;
            }
            let pid = Pid(candidate);
            if self.index_of(pid).is_none() {
                self.next_pid = Pid(Self::next_candidate(candidate));
                return Ok(pid);
            }
            candidate = Self::next_candidate(candidate);
        }
        Err(LifecycleError::ProcessLimit)
    }

    /// Spawn a new `Ready` process, optionally as a child of `parent`.
    ///
    /// The PID is allocated automatically. A supplied parent must exist and
    /// must not be an exited zombie.
    pub fn spawn(&mut self, parent: Option<Pid>) -> Result<Pid, LifecycleError> {
        if self.live >= MAX_PROCESSES {
            return Err(LifecycleError::ProcessLimit);
        }
        if let Some(parent_pid) = parent {
            let parent_process = self
                .process(parent_pid)
                .ok_or(LifecycleError::UnknownProcess)?;
            if parent_process.state == ProcessState::Exited {
                return Err(LifecycleError::InvalidParent);
            }
        }
        let pid = self.allocate_pid()?;
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or(LifecycleError::ProcessLimit)?;
        *slot = Some(Process {
            pid,
            parent,
            state: ProcessState::Ready,
            exit_code: None,
        });
        self.live += 1;
        Ok(pid)
    }

    /// Move a `Ready` process to `Running`.
    pub fn run(&mut self, pid: Pid) -> Result<(), LifecycleError> {
        let process = self.slot_mut(pid)?;
        if process.state != ProcessState::Ready {
            return Err(LifecycleError::InvalidTransition);
        }
        process.state = ProcessState::Running;
        Ok(())
    }

    /// Return a `Running` process to `Ready` (preemption or yield).
    pub fn preempt(&mut self, pid: Pid) -> Result<(), LifecycleError> {
        let process = self.slot_mut(pid)?;
        if process.state != ProcessState::Running {
            return Err(LifecycleError::InvalidTransition);
        }
        process.state = ProcessState::Ready;
        Ok(())
    }

    /// Block a `Ready` or `Running` process.
    pub fn block(&mut self, pid: Pid) -> Result<(), LifecycleError> {
        let process = self.slot_mut(pid)?;
        match process.state {
            ProcessState::Ready | ProcessState::Running => {
                process.state = ProcessState::Blocked;
                Ok(())
            }
            _ => Err(LifecycleError::InvalidTransition),
        }
    }

    /// Make a `Blocked` process `Ready` again.
    pub fn unblock(&mut self, pid: Pid) -> Result<(), LifecycleError> {
        let process = self.slot_mut(pid)?;
        if process.state != ProcessState::Blocked {
            return Err(LifecycleError::InvalidTransition);
        }
        process.state = ProcessState::Ready;
        Ok(())
    }

    /// Terminate a live process with `code`.
    ///
    /// Living children are reparented to `None` (kernel-owned), and exited
    /// children already waiting as zombies are reaped immediately. If this
    /// process has no parent, it is reaped immediately; otherwise it remains
    /// as an `Exited` zombie until its parent waits on it.
    pub fn exit(&mut self, pid: Pid, code: i32) -> Result<(), LifecycleError> {
        let index = self.index_of(pid).ok_or(LifecycleError::UnknownProcess)?;
        let parent = {
            let process = self.slots[index]
                .as_ref()
                .ok_or(LifecycleError::UnknownProcess)?;
            match process.state {
                ProcessState::Ready | ProcessState::Running | ProcessState::Blocked => {}
                ProcessState::Exited | ProcessState::Reaped => {
                    return Err(LifecycleError::InvalidTransition);
                }
            }
            process.parent
        };

        for slot in &mut self.slots {
            let is_orphaned_child = slot
                .as_ref()
                .is_some_and(|child| child.parent == Some(pid));
            if !is_orphaned_child {
                continue;
            }
            let child_is_zombie = slot
                .as_ref()
                .is_some_and(|child| child.state == ProcessState::Exited);
            if child_is_zombie {
                *slot = None;
                self.live -= 1;
            } else if let Some(child) = slot.as_mut() {
                child.parent = None;
            }
        }

        if parent.is_none() {
            self.slots[index] = None;
            self.live -= 1;
        } else if let Some(process) = self.slots[index].as_mut() {
            process.state = ProcessState::Exited;
            process.exit_code = Some(code);
        }
        Ok(())
    }

    fn finish_wait(&mut self, index: usize) -> Result<WaitOutcome, LifecycleError> {
        let process = self.slots[index]
            .take()
            .ok_or(LifecycleError::UnknownProcess)?;
        self.live -= 1;
        Ok(WaitOutcome {
            pid: process.pid,
            state: ProcessState::Reaped,
            exit_code: process.exit_code.unwrap_or(0),
        })
    }

    /// Wait for and reap a specific child of `parent`.
    ///
    /// Returns `WouldBlock` if the child is still alive, `SelfWait` if the
    /// caller tries to wait on itself, and `NotParent` if `child` is not a
    /// direct child of `parent`.
    pub fn wait_child(&mut self, parent: Pid, child: Pid) -> Result<WaitOutcome, LifecycleError> {
        let parent_index = self
            .index_of(parent)
            .ok_or(LifecycleError::UnknownProcess)?;
        if parent == child {
            return Err(LifecycleError::SelfWait);
        }
        let parent_process = self.slots[parent_index]
            .as_ref()
            .ok_or(LifecycleError::UnknownProcess)?;
        if parent_process.state == ProcessState::Exited {
            return Err(LifecycleError::InvalidTransition);
        }
        let child_index = self.index_of(child).ok_or(LifecycleError::UnknownProcess)?;
        let child_process = self.slots[child_index]
            .as_ref()
            .ok_or(LifecycleError::UnknownProcess)?;
        if child_process.parent != Some(parent) {
            return Err(LifecycleError::NotParent);
        }
        if child_process.state != ProcessState::Exited {
            return Err(LifecycleError::WouldBlock);
        }
        self.finish_wait(child_index)
    }

    /// Wait for and reap any exited child of `parent`.
    ///
    /// If several children are zombies, the one with the lowest PID is chosen
    /// deterministically. Returns `WouldBlock` when children exist but none
    /// has exited, and `NoChildren` when the process has no children.
    pub fn wait_any(&mut self, parent: Pid) -> Result<WaitOutcome, LifecycleError> {
        let parent_index = self
            .index_of(parent)
            .ok_or(LifecycleError::UnknownProcess)?;
        let parent_process = self.slots[parent_index]
            .as_ref()
            .ok_or(LifecycleError::UnknownProcess)?;
        if parent_process.state == ProcessState::Exited {
            return Err(LifecycleError::InvalidTransition);
        }

        let mut has_child = false;
        let mut chosen: Option<(Pid, usize)> = None;
        for (index, slot) in self.slots.iter().enumerate() {
            if let Some(child) = slot {
                if child.parent == Some(parent) {
                    has_child = true;
                    if child.state == ProcessState::Exited
                        && chosen.is_none_or(|(best_pid, _)| child.pid < best_pid)
                    {
                        chosen = Some((child.pid, index));
                    }
                }
            }
        }

        match chosen {
            Some((_, index)) => self.finish_wait(index),
            None if has_child => Err(LifecycleError::WouldBlock),
            None => Err(LifecycleError::NoChildren),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pid(raw: u32) -> Pid {
        Pid::new(raw).unwrap()
    }

    #[test]
    fn pid_type_reserves_zero_and_allocates_monotonically_with_wrap() {
        assert_eq!(Pid::new(0), None);
        assert_eq!(pid(1).raw(), 1);

        let mut table = ProcessTable::new();
        assert!(table.is_empty());
        let parent = table.spawn(None).unwrap();
        assert_eq!(parent, pid(1));
        let child = table.spawn(Some(parent)).unwrap();
        assert_eq!(child, pid(2));
        assert_eq!(table.len(), 2);

        // Force the allocator to wrap with PID 1 still active: it must skip
        // the active PID and choose the next free one.
        table.next_pid = pid(u32::MAX);
        assert_eq!(table.spawn(None).unwrap(), pid(u32::MAX));
        assert_eq!(table.spawn(None).unwrap(), pid(3));

        // After the cursor wraps back to 1 (still active), it skips to 4.
        table.next_pid = pid(1);
        assert_eq!(table.spawn(None).unwrap(), pid(4));
        assert_eq!(table.len(), 5);
    }

    #[test]
    fn spawn_exit_wait_reports_states_and_reaps() {
        let mut table = ProcessTable::new();
        let parent = table.spawn(None).unwrap();
        let child = table.spawn(Some(parent)).unwrap();

        let ready = table.process(child).unwrap();
        assert_eq!(ready.state, ProcessState::Ready);
        assert_eq!(ready.exit_code, None);

        assert_eq!(table.run(child), Ok(()));
        assert_eq!(table.process(child).unwrap().state, ProcessState::Running);
        assert_eq!(table.block(child), Ok(()));
        assert_eq!(table.process(child).unwrap().state, ProcessState::Blocked);
        assert_eq!(table.wait_child(parent, child), Err(LifecycleError::WouldBlock));

        assert_eq!(table.exit(child, 42), Ok(()));
        let zombie = table.process(child).unwrap();
        assert_eq!(zombie.state, ProcessState::Exited);
        assert_eq!(zombie.exit_code, Some(42));
        // A zombie still occupies its slot and PID.
        assert_eq!(table.len(), 2);

        let outcome = table.wait_child(parent, child).unwrap();
        assert_eq!(
            outcome,
            WaitOutcome {
                pid: child,
                state: ProcessState::Reaped,
                exit_code: 42,
            }
        );
        assert_eq!(table.process(child), None);
        assert_eq!(table.len(), 1);
        assert_eq!(table.wait_child(parent, child), Err(LifecycleError::UnknownProcess));
        assert_eq!(table.exit(child, 1), Err(LifecycleError::UnknownProcess));
    }

    #[test]
    fn zombie_pid_is_not_reused_until_reaped_then_slot_is_reusable() {
        let mut table = ProcessTable::new();
        let parent = table.spawn(None).unwrap();
        let child = table.spawn(Some(parent)).unwrap();
        assert_eq!(child, pid(2));

        assert_eq!(table.exit(child, 9), Ok(()));
        // While the exited child is an unreaped zombie, rewinding the
        // allocator to its PID must skip it rather than duplicate it.
        table.next_pid = child;
        let sibling = table.spawn(Some(parent)).unwrap();
        assert_eq!(sibling, pid(3));

        // Reap the zombie; its PID becomes allocatable again and its slot free.
        assert_eq!(table.wait_child(parent, child).unwrap().pid, child);
        table.next_pid = child;
        let reused = table.spawn(Some(parent)).unwrap();
        assert_eq!(reused, child);
        assert_eq!(table.process(reused).unwrap().state, ProcessState::Ready);
        assert_eq!(table.len(), 3);
    }

    #[test]
    fn wait_any_reaps_multiple_children_deterministically() {
        let mut table = ProcessTable::new();
        let parent = table.spawn(None).unwrap();
        let first = table.spawn(Some(parent)).unwrap();
        let second = table.spawn(Some(parent)).unwrap();
        let third = table.spawn(Some(parent)).unwrap();

        assert_eq!(table.wait_any(parent), Err(LifecycleError::WouldBlock));

        // Both first and second are zombies; wait_any picks the lower PID.
        assert_eq!(table.exit(second, 20), Ok(()));
        assert_eq!(table.exit(first, 10), Ok(()));
        assert_eq!(table.exit(third, 30), Ok(()));

        let first_out = table.wait_any(parent).unwrap();
        assert_eq!(first_out.pid, first);
        assert_eq!(first_out.exit_code, 10);
        assert_eq!(first_out.state, ProcessState::Reaped);

        // Specific wait can target a later child out of order.
        let third_out = table.wait_child(parent, third).unwrap();
        assert_eq!(third_out.pid, third);
        assert_eq!(third_out.exit_code, 30);

        let second_out = table.wait_any(parent).unwrap();
        assert_eq!(second_out.pid, second);
        assert_eq!(second_out.exit_code, 20);

        assert_eq!(table.wait_any(parent), Err(LifecycleError::NoChildren));
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn rejects_unknown_self_and_non_child_waits() {
        let mut table = ProcessTable::new();
        let root = table.spawn(None).unwrap();
        let parent = table.spawn(Some(root)).unwrap();
        let child = table.spawn(Some(parent)).unwrap();
        let stranger = table.spawn(None).unwrap();

        assert_eq!(table.spawn(Some(pid(99))), Err(LifecycleError::UnknownProcess));
        assert_eq!(table.wait_any(pid(99)), Err(LifecycleError::UnknownProcess));
        assert_eq!(table.wait_child(pid(99), pid(1)), Err(LifecycleError::UnknownProcess));
        assert_eq!(table.wait_child(pid(1), pid(99)), Err(LifecycleError::UnknownProcess));

        assert_eq!(table.wait_child(parent, parent), Err(LifecycleError::SelfWait));
        assert_eq!(table.wait_child(child, parent), Err(LifecycleError::NotParent));
        assert_eq!(table.wait_child(stranger, child), Err(LifecycleError::NotParent));
        assert_eq!(table.wait_any(child), Err(LifecycleError::NoChildren));

        // `parent` has a parent of its own, so exiting it leaves a zombie
        // observable by the table.
        assert_eq!(table.exit(parent, 1), Ok(()));
        assert_eq!(table.process(parent).unwrap().state, ProcessState::Exited);
        assert_eq!(table.exit(parent, 2), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.exit(pid(99), 1), Err(LifecycleError::UnknownProcess));
        assert_eq!(table.spawn(Some(parent)), Err(LifecycleError::InvalidParent));
        assert_eq!(table.wait_child(parent, child), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.wait_any(parent), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.wait_child(root, parent).unwrap().exit_code, 1);
        assert_eq!(table.process(parent), None);
    }

    #[test]
    fn state_transitions_reject_invalid_moves() {
        let mut table = ProcessTable::new();
        let root = table.spawn(None).unwrap();
        let pid = table.spawn(Some(root)).unwrap();

        assert_eq!(table.preempt(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.unblock(pid), Err(LifecycleError::InvalidTransition));

        assert_eq!(table.run(pid), Ok(()));
        assert_eq!(table.run(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.preempt(pid), Ok(()));
        assert_eq!(table.process(pid).unwrap().state, ProcessState::Ready);
        assert_eq!(table.preempt(pid), Err(LifecycleError::InvalidTransition));

        assert_eq!(table.block(pid), Ok(()));
        assert_eq!(table.process(pid).unwrap().state, ProcessState::Blocked);
        assert_eq!(table.block(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.run(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.unblock(pid), Ok(()));

        assert_eq!(table.run(pid), Ok(()));
        assert_eq!(table.block(pid), Ok(()));
        // Exiting directly from Blocked is allowed.
        assert_eq!(table.exit(pid, -1), Ok(()));
        assert_eq!(table.block(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.unblock(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.run(pid), Err(LifecycleError::InvalidTransition));
        assert_eq!(table.preempt(pid), Err(LifecycleError::InvalidTransition));
    }

    #[test]
    fn capacity_is_bounded_and_freed_by_exit_or_reap() {
        let mut table = ProcessTable::new();
        let parent = table.spawn(None).unwrap();
        let mut children = [None; MAX_PROCESSES - 1];
        for slot in &mut children {
            *slot = Some(table.spawn(Some(parent)).unwrap());
        }
        assert_eq!(table.len(), MAX_PROCESSES);
        assert_eq!(table.spawn(Some(parent)), Err(LifecycleError::ProcessLimit));

        // An exited zombie still occupies its slot, so the table stays full.
        let first_child = children[0].unwrap();
        assert_eq!(table.exit(first_child, 5), Ok(()));
        assert_eq!(table.process(first_child).unwrap().state, ProcessState::Exited);
        assert_eq!(table.spawn(Some(parent)), Err(LifecycleError::ProcessLimit));

        // Reaping frees the slot for a new process.
        assert_eq!(table.wait_child(parent, first_child).unwrap().exit_code, 5);
        let replacement = table.spawn(Some(parent)).unwrap();
        assert_eq!(table.len(), MAX_PROCESSES);
        assert_eq!(table.process(replacement).unwrap().state, ProcessState::Ready);
        assert_eq!(table.spawn(Some(parent)), Err(LifecycleError::ProcessLimit));

        // Kernel-owned exit auto-reaps and also frees a slot.
        let mut kernel_table = ProcessTable::new();
        let mut last = None;
        for _ in 0..MAX_PROCESSES {
            last = Some(kernel_table.spawn(None).unwrap());
        }
        assert_eq!(kernel_table.len(), MAX_PROCESSES);
        assert_eq!(kernel_table.spawn(None), Err(LifecycleError::ProcessLimit));
        assert_eq!(kernel_table.exit(last.unwrap(), 0), Ok(()));
        assert_eq!(kernel_table.len(), MAX_PROCESSES - 1);
        assert!(kernel_table.spawn(None).is_ok());
    }

    #[test]
    fn exited_parent_reparents_living_children_and_auto_reaps_orphans() {
        let mut table = ProcessTable::new();
        let root = table.spawn(None).unwrap();
        let parent = table.spawn(Some(root)).unwrap();
        let living = table.spawn(Some(parent)).unwrap();
        let zombie = table.spawn(Some(parent)).unwrap();

        assert_eq!(table.exit(zombie, 7), Ok(()));
        assert_eq!(table.process(zombie).unwrap().state, ProcessState::Exited);

        // Exiting the middle process reparents the living child to the kernel
        // and immediately reaps its already-exited zombie child.
        assert_eq!(table.exit(parent, 11), Ok(()));
        assert_eq!(table.process(zombie), None);
        assert_eq!(table.process(parent).unwrap().state, ProcessState::Exited);
        let orphan = table.process(living).unwrap();
        assert_eq!(orphan.parent, None);
        assert_eq!(orphan.state, ProcessState::Ready);

        // The root can still reap the exited middle process.
        let parent_out = table.wait_child(root, parent).unwrap();
        assert_eq!(parent_out.exit_code, 11);

        // The kernel-owned orphan is auto-reaped on exit: no zombie remains.
        assert_eq!(table.exit(living, 13), Ok(()));
        assert_eq!(table.process(living), None);
        assert_eq!(table.wait_child(root, living), Err(LifecycleError::UnknownProcess));
        assert_eq!(table.len(), 1);

        // A process spawned without a parent is also auto-reaped on exit.
        let kernel_owned = table.spawn(None).unwrap();
        assert_eq!(table.exit(kernel_owned, 0), Ok(()));
        assert_eq!(table.process(kernel_owned), None);
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn blocked_and_running_children_can_be_reparented_and_reaped() {
        let mut table = ProcessTable::new();
        let root = table.spawn(None).unwrap();
        let parent = table.spawn(Some(root)).unwrap();
        let child = table.spawn(Some(parent)).unwrap();

        assert_eq!(table.block(parent), Ok(()));
        assert_eq!(table.run(child), Ok(()));
        assert_eq!(table.block(child), Ok(()));
        assert_eq!(table.exit(child, 3), Ok(()));
        // A blocked parent is still allowed to reap its child.
        let outcome = table.wait_any(parent).unwrap();
        assert_eq!(outcome.pid, child);
        assert_eq!(outcome.exit_code, 3);

        let second = table.spawn(Some(parent)).unwrap();
        assert_eq!(table.run(second), Ok(()));
        assert_eq!(table.exit(parent, 4), Ok(()));
        // A running child is reparented, not destroyed.
        let adopted = table.process(second).unwrap();
        assert_eq!(adopted.parent, None);
        assert_eq!(adopted.state, ProcessState::Running);
        assert_eq!(table.exit(second, 0), Ok(()));
        assert_eq!(table.process(second), None);

        let parent_out = table.wait_child(root, parent).unwrap();
        assert_eq!(parent_out.exit_code, 4);
        assert_eq!(table.len(), 1);
    }
}
