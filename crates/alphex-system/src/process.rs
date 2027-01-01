//! Bounded in-process process table and deterministic round-robin scheduler.
//!
//! This is a host-testable model only. It does not create OS threads or
//! processes, does not switch CPU contexts, and does not provide memory
//! isolation. Each process carries a monotonically assigned `address_space`
//! tag as an isolation-identity placeholder that a future kernel integration
//! could map to a real address-space id.

use std::collections::{BTreeMap, VecDeque};

use crate::error::SystemError;

/// Fixed maximum number of live or unreaped entries in a [`ProcessTable`].
pub const MAX_PROCESSES: usize = 16;
/// Maximum byte length of a process name.
pub const MAX_PROCESS_NAME_BYTES: usize = 32;
/// Maximum number of retained process transition events.
pub const MAX_PROCESS_EVENTS: usize = 128;
/// Maximum number of frames a single process may hold at once.
pub const MAX_FRAMES_PER_PROCESS: u32 = 64;
/// Fixed size of the modelled frame pool shared by all processes.
pub const MAX_TOTAL_FRAMES: u32 = 256;

/// Lifecycle state of a modelled process.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum ProcessState {
    /// Runnable but not currently scheduled.
    Ready,
    /// Currently scheduled on the model's single execution slot.
    Running,
    /// Zombie: terminated with an exit status, retained until reaped.
    Exited,
    /// Terminal reaped state. Reaping immediately removes the table entry so
    /// its slot is freed; the transition is recorded as
    /// [`ProcessEventKind::Reaped`].
    Reaped,
}

impl ProcessState {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Reaped => "reaped",
        }
    }

    /// Returns true for the terminal [`ProcessState::Exited`] and
    /// [`ProcessState::Reaped`] states.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Exited | Self::Reaped)
    }
}

impl std::fmt::Display for ProcessState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One process-table entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Process {
    /// Monotonic process id, starting at 1.
    pub pid: u32,
    /// Optional parent process id present in the table at spawn time.
    pub parent: Option<u32>,
    /// Bounded process name.
    pub name: String,
    /// Current lifecycle state.
    pub state: ProcessState,
    /// Monotonic address-space identity tag (never reused while in the table
    /// and never reused for later processes).
    pub address_space: u32,
    /// Exit code recorded when the process exited.
    pub exit_code: Option<i32>,
    /// Number of times the scheduler selected this process.
    pub scheduled_count: u64,
    /// Frames currently allocated to this process.
    pub frames_allocated: u32,
    /// Total frames reclaimed for this process so far (saturating).
    pub frames_reclaimed: u64,
}

/// Result of reaping an exited process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExitStatus {
    /// Reaped process id.
    pub pid: u32,
    /// Exit code supplied when the process exited.
    pub code: i32,
}

/// Kinds of bounded scheduler/process transition events.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum ProcessEventKind {
    /// A process was spawned into the table.
    Spawned,
    /// The scheduler selected a process to run.
    Scheduled,
    /// A running process yielded or was preempted back to `Ready`.
    Yielded,
    /// A process transitioned to `Exited`.
    Exited,
    /// An exited process was reaped and removed from the table.
    Reaped,
    /// Frames held by a process were reclaimed into the shared frame pool.
    FramesReclaimed,
}

impl ProcessEventKind {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Spawned => "spawned",
            Self::Scheduled => "scheduled",
            Self::Yielded => "yielded",
            Self::Exited => "exited",
            Self::Reaped => "reaped",
            Self::FramesReclaimed => "frames-reclaimed",
        }
    }
}

/// One immutable, sequence-numbered process transition event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessEvent {
    /// Monotonic sequence number starting at 1.
    pub seq: u64,
    /// Process the event refers to.
    pub pid: u32,
    /// Transition kind.
    pub kind: ProcessEventKind,
}

/// Bounded process table with a deterministic round-robin scheduler.
///
/// Invariants:
/// - At most [`MAX_PROCESSES`] entries exist, including unreaped `Exited`
///   entries.
/// - At most one process is `Running`.
/// - PIDs start at 1, grow monotonically, and are never reused.
/// - Address-space tags start at 1, grow monotonically, and are never reused.
#[derive(Clone, Debug)]
pub struct ProcessTable {
    processes: BTreeMap<u32, Process>,
    next_pid: u32,
    next_address_space: u32,
    last_scheduled: Option<u32>,
    events: VecDeque<ProcessEvent>,
    next_event_seq: u64,
    events_dropped: u64,
    frames_in_use: u32,
    reclaimed_frames: u64,
}

impl Default for ProcessTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessTable {
    /// Creates an empty process table with the first PID equal to 1.
    pub fn new() -> Self {
        Self {
            processes: BTreeMap::new(),
            next_pid: 1,
            next_address_space: 1,
            last_scheduled: None,
            events: VecDeque::new(),
            next_event_seq: 0,
            events_dropped: 0,
            frames_in_use: 0,
            reclaimed_frames: 0,
        }
    }

    /// Fixed table capacity ([`MAX_PROCESSES`]).
    pub const fn capacity(&self) -> usize {
        MAX_PROCESSES
    }

    /// Number of entries currently retained (including unreaped exited ones).
    pub fn len(&self) -> usize {
        self.processes.len()
    }

    /// Returns true if the table has no entries.
    pub fn is_empty(&self) -> bool {
        self.processes.is_empty()
    }

    /// Returns true if the table is at [`MAX_PROCESSES`].
    pub fn is_full(&self) -> bool {
        self.processes.len() >= MAX_PROCESSES
    }

    /// Spawns a new `Ready` process, returning its monotonic PID.
    ///
    /// `parent`, if supplied, must be `Some(pid)` of a non-exited process
    /// currently in the table; `Some(0)` is rejected. Names are bounded by
    /// [`MAX_PROCESS_NAME_BYTES`], restricted to ASCII alphanumerics plus
    /// `-`, `_`, and `.`, and must be unique among retained processes.
    pub fn spawn(&mut self, parent: Option<u32>, name: &str) -> Result<u32, SystemError> {
        if self.processes.len() >= MAX_PROCESSES {
            return Err(SystemError::ProcessTableFull {
                limit: MAX_PROCESSES,
            });
        }
        validate_process_name(name)?;
        if let Some(parent_pid) = parent {
            if parent_pid == 0 {
                return Err(SystemError::InvalidPid(0));
            }
            let Some(parent_process) = self.processes.get(&parent_pid) else {
                return Err(SystemError::UnknownProcess(parent_pid));
            };
            if parent_process.state.is_terminal() {
                return Err(SystemError::InvalidProcessTransition {
                    pid: parent_pid,
                    state: parent_process.state.as_str(),
                    action: "spawn-child",
                });
            }
        }
        if self.processes.values().any(|process| process.name == name) {
            return Err(SystemError::DuplicateProcessName(name.to_string()));
        }
        let pid = self.next_pid;
        let next_pid = pid.checked_add(1).ok_or(SystemError::IdExhausted)?;
        let address_space = self.next_address_space;
        let next_address_space = address_space
            .checked_add(1)
            .ok_or(SystemError::IdExhausted)?;
        self.next_pid = next_pid;
        self.next_address_space = next_address_space;
        self.processes.insert(
            pid,
            Process {
                pid,
                parent,
                name: name.to_string(),
                state: ProcessState::Ready,
                address_space,
                exit_code: None,
                scheduled_count: 0,
                frames_allocated: 0,
                frames_reclaimed: 0,
            },
        );
        self.record_event(pid, ProcessEventKind::Spawned);
        Ok(pid)
    }

    /// Returns the currently running PID, if any.
    pub fn running(&self) -> Option<u32> {
        self.processes
            .values()
            .find(|process| process.state == ProcessState::Running)
            .map(|process| process.pid)
    }

    /// Returns the process with `pid`, or `None` for PID 0 or unknown PIDs.
    pub fn process(&self, pid: u32) -> Option<&Process> {
        if pid == 0 {
            return None;
        }
        self.processes.get(&pid)
    }

    /// Returns all retained processes ordered by PID.
    pub fn processes(&self) -> impl Iterator<Item = &Process> {
        self.processes.values()
    }

    /// Returns the PIDs of retained `Ready` processes in ascending order.
    pub fn ready_pids(&self) -> Vec<u32> {
        self.processes
            .values()
            .filter(|process| process.state == ProcessState::Ready)
            .map(|process| process.pid)
            .collect()
    }

    /// Returns the direct children of `parent` retained in the table,
    /// ordered by PID.
    pub fn children(&self, parent: u32) -> Vec<u32> {
        if parent == 0 {
            return Vec::new();
        }
        self.processes
            .values()
            .filter(|process| process.parent == Some(parent))
            .map(|process| process.pid)
            .collect()
    }

    /// Number of frames currently free in the fixed modelled frame pool.
    pub fn free_frame_count(&self) -> u32 {
        MAX_TOTAL_FRAMES.saturating_sub(self.frames_in_use)
    }

    /// Number of frames currently allocated across all processes.
    pub fn frames_in_use(&self) -> u32 {
        self.frames_in_use
    }

    /// Total frames reclaimed since table creation (never double-counted).
    pub fn reclaimed_frames(&self) -> u64 {
        self.reclaimed_frames
    }

    /// Allocates `count` frames to a live (`Ready` or `Running`) process.
    ///
    /// Returns the process's new total allocation. Allocation is bounded both
    /// per process by [`MAX_FRAMES_PER_PROCESS`] and table-wide by
    /// [`MAX_TOTAL_FRAMES`]; requests above either bound fail with
    /// [`SystemError::FrameAllocationExceeded`].
    pub fn allocate_frames(&mut self, pid: u32, count: u32) -> Result<u32, SystemError> {
        if pid == 0 {
            return Err(SystemError::InvalidPid(0));
        }
        let Some(process) = self.processes.get(&pid) else {
            return Err(SystemError::UnknownProcess(pid));
        };
        if process.state.is_terminal() {
            return Err(SystemError::InvalidProcessTransition {
                pid,
                state: process.state.as_str(),
                action: "allocate-frames",
            });
        }
        if count == 0 {
            return Ok(process.frames_allocated);
        }
        let per_process_available = MAX_FRAMES_PER_PROCESS.saturating_sub(process.frames_allocated);
        let available = per_process_available.min(self.free_frame_count());
        if count > available {
            return Err(SystemError::FrameAllocationExceeded {
                pid,
                requested: count,
                available,
            });
        }
        let Some(process) = self.processes.get_mut(&pid) else {
            return Err(SystemError::UnknownProcess(pid));
        };
        process.frames_allocated = process.frames_allocated.saturating_add(count);
        self.frames_in_use = self.frames_in_use.saturating_add(count);
        Ok(process.frames_allocated)
    }

    /// Reclaims all frames currently held by `pid` into the shared pool.
    ///
    /// Returns the number of frames reclaimed. This operation is idempotent:
    /// PID 0, unknown, already-reaped, or already-reclaimed processes (and
    /// processes with no frames allocated) return `0` without changing any
    /// counter or recording an event. It never double-counts.
    pub fn reclaim_frames(&mut self, pid: u32) -> u32 {
        let count = match self.processes.get_mut(&pid) {
            Some(process) if process.frames_allocated > 0 => {
                let count = process.frames_allocated;
                process.frames_allocated = 0;
                process.frames_reclaimed = process.frames_reclaimed.saturating_add(count as u64);
                count
            }
            _ => return 0,
        };
        self.frames_in_use = self.frames_in_use.saturating_sub(count);
        self.reclaimed_frames = self.reclaimed_frames.saturating_add(count as u64);
        self.record_event(pid, ProcessEventKind::FramesReclaimed);
        count
    }

    /// Schedules the next `Ready` process round-robin.
    ///
    /// If a process is currently `Running`, it is first demoted to `Ready`
    /// (recording a `Yielded` event), then the next `Ready` PID strictly
    /// greater than the last scheduled PID is selected, wrapping to the
    /// smallest `Ready` PID. Returns `None` if no process is `Ready`.
    pub fn schedule_next(&mut self) -> Option<u32> {
        if let Some(running) = self.running() {
            if let Some(process) = self.processes.get_mut(&running) {
                process.state = ProcessState::Ready;
            }
            self.record_event(running, ProcessEventKind::Yielded);
        }
        let next = self.pick_next_ready()?;
        if let Some(process) = self.processes.get_mut(&next) {
            process.state = ProcessState::Running;
            process.scheduled_count = process.scheduled_count.saturating_add(1);
        }
        self.last_scheduled = Some(next);
        self.record_event(next, ProcessEventKind::Scheduled);
        Some(next)
    }

    /// Yields the currently running process and schedules the next one.
    ///
    /// Returns `None` if no process is currently `Running`.
    pub fn yield_now(&mut self) -> Option<u32> {
        self.running()?;
        self.schedule_next()
    }

    /// Exits the currently running process with `code`.
    ///
    /// Returns [`SystemError::NoRunningProcess`] when nothing is running.
    pub fn exit(&mut self, code: i32) -> Result<(), SystemError> {
        let pid = self.running().ok_or(SystemError::NoRunningProcess)?;
        self.exit_pid(pid, code)
    }

    /// Exits a specific `Ready` or `Running` process with `code`.
    ///
    /// Exiting an already exited process is an invalid transition. The exited
    /// entry remains in the table until reaped by [`ProcessTable::wait`].
    pub fn exit_pid(&mut self, pid: u32, code: i32) -> Result<(), SystemError> {
        if pid == 0 {
            return Err(SystemError::InvalidPid(0));
        }
        let Some(process) = self.processes.get_mut(&pid) else {
            return Err(SystemError::UnknownProcess(pid));
        };
        if process.state.is_terminal() {
            return Err(SystemError::InvalidProcessTransition {
                pid,
                state: process.state.as_str(),
                action: "exit",
            });
        }
        process.state = ProcessState::Exited;
        process.exit_code = Some(code);
        self.record_event(pid, ProcessEventKind::Exited);
        // Exiting releases the process's frames immediately; reaping calls
        // the same idempotent reclaim path as a safety net.
        self.reclaim_frames(pid);
        Ok(())
    }

    /// Reaps an exited process, removing it from the table and returning its
    /// exit status.
    ///
    /// Returns `None` for PID 0, unknown PIDs, live processes, and processes
    /// already reaped. Reaping reclaims any remaining frames, frees a table
    /// slot, and never reuses the PID.
    pub fn wait(&mut self, pid: u32) -> Option<ExitStatus> {
        self.reap(pid)
    }

    /// Reaps `pid` only if its recorded parent is `parent`.
    ///
    /// Returns `None` when `pid` is not a child of `parent` or is not exited.
    pub fn wait_child(&mut self, parent: u32, pid: u32) -> Option<ExitStatus> {
        if parent == 0 {
            return None;
        }
        match self.processes.get(&pid) {
            Some(process) if process.parent == Some(parent) => {}
            _ => return None,
        }
        self.reap(pid)
    }

    /// Strict parent-validated zombie wait/reap with poll semantics.
    ///
    /// `target == 0` selects any exited direct child of `parent`, choosing the
    /// lowest (oldest) PID deterministically; otherwise `target` must be an
    /// exited direct child. On success the child transitions to
    /// [`ProcessState::Reaped`], is removed from the table (freeing its slot),
    /// any remaining frames are reclaimed idempotently, and its exit status is
    /// returned as `Ok(Some(status))`.
    ///
    /// Failure behavior fails closed:
    /// - `parent == 0` -> [`SystemError::InvalidPid`].
    /// - Unknown parent or target -> [`SystemError::UnknownProcess`].
    /// - A target that is not a direct child of `parent` ->
    ///   [`SystemError::NotChild`].
    /// - A live (`Ready`/`Running`) child -> [`SystemError::WaitWouldBlock`]
    ///   (the model has no blocking suspension primitive).
    /// - `target == 0` with no exited child: `poll_only` returns `Ok(None)`;
    ///   a blocking request returns [`SystemError::WaitWouldBlock`].
    pub fn wait_child_status(
        &mut self,
        parent: u32,
        target: u32,
        poll_only: bool,
    ) -> Result<Option<ExitStatus>, SystemError> {
        if parent == 0 {
            return Err(SystemError::InvalidPid(0));
        }
        if !self.processes.contains_key(&parent) {
            return Err(SystemError::UnknownProcess(parent));
        }
        if target != 0 {
            let Some(child) = self.processes.get(&target) else {
                return Err(SystemError::UnknownProcess(target));
            };
            if child.parent != Some(parent) {
                return Err(SystemError::NotChild {
                    parent,
                    pid: target,
                });
            }
            match child.state {
                ProcessState::Exited => {
                    let status = self
                        .reap(target)
                        .ok_or(SystemError::UnknownProcess(target))?;
                    Ok(Some(status))
                }
                ProcessState::Ready | ProcessState::Running => {
                    Err(SystemError::WaitWouldBlock { pid: target })
                }
                ProcessState::Reaped => Err(SystemError::UnknownProcess(target)),
            }
        } else {
            let next_exited = self
                .processes
                .values()
                .filter(|process| {
                    process.parent == Some(parent) && process.state == ProcessState::Exited
                })
                .map(|process| process.pid)
                .next();
            match next_exited {
                Some(pid) => {
                    let status = self.reap(pid).ok_or(SystemError::UnknownProcess(pid))?;
                    Ok(Some(status))
                }
                None if poll_only => Ok(None),
                None => Err(SystemError::WaitWouldBlock { pid: 0 }),
            }
        }
    }

    fn reap(&mut self, pid: u32) -> Option<ExitStatus> {
        if pid == 0 {
            return None;
        }
        if self.processes.get(&pid).map(|process| process.state) != Some(ProcessState::Exited) {
            return None;
        }
        // Defensive idempotent reclaim; normally `exit_pid` already reclaimed.
        self.reclaim_frames(pid);
        if let Some(process) = self.processes.get_mut(&pid) {
            process.state = ProcessState::Reaped;
        }
        let process = self.processes.remove(&pid)?;
        let code = process.exit_code.unwrap_or(0);
        self.record_event(pid, ProcessEventKind::Reaped);
        Some(ExitStatus { pid, code })
    }

    /// Returns the retained process transition events in sequence order.
    pub fn events(&self) -> Vec<ProcessEvent> {
        self.events.iter().cloned().collect()
    }

    /// Returns how many oldest process events were dropped due to
    /// [`MAX_PROCESS_EVENTS`].
    pub fn events_dropped(&self) -> u64 {
        self.events_dropped
    }

    fn pick_next_ready(&self) -> Option<u32> {
        let mut wrapped: Option<u32> = None;
        for (&pid, process) in &self.processes {
            if process.state != ProcessState::Ready {
                continue;
            }
            match self.last_scheduled {
                Some(cursor) if pid <= cursor => {
                    if wrapped.is_none() {
                        wrapped = Some(pid);
                    }
                }
                _ => return Some(pid),
            }
        }
        wrapped
    }

    fn record_event(&mut self, pid: u32, kind: ProcessEventKind) {
        self.next_event_seq = self.next_event_seq.saturating_add(1);
        if self.events.len() >= MAX_PROCESS_EVENTS {
            self.events.pop_front();
            self.events_dropped = self.events_dropped.saturating_add(1);
        }
        self.events.push_back(ProcessEvent {
            seq: self.next_event_seq,
            pid,
            kind,
        });
    }
}

fn validate_process_name(name: &str) -> Result<(), SystemError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_PROCESS_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(SystemError::InvalidProcessName(name.to_string()))
    }
}
