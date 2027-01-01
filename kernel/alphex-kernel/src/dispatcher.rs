//! Host-testable syscall dispatcher and per-task kernel-call model (M3/M4).
//!
//! The dispatcher is bounded and allocation-free. It owns a fixed array of
//! [`MAX_TASKS`] task contexts, one shared [`PageTableModel`], and a monotonic
//! clock. Each task has its own [`CapabilityTable`] and IPC inbox.
//!
//! Capability model:
//! - `MemoryMap` / `MemoryUnmap` require `Rights::MAP` on [`MEMORY_OBJECT`].
//! - `TelemetryRead` requires `Rights::READ` on [`TELEMETRY_OBJECT`].
//! - `IpcSend { target, .. }` requires `Rights::WRITE` on the target task's IPC
//!   object [`ipc_object(target)`].
//! - `CapabilityLookup` / `CapabilityRevoke` operate on the caller's table.
//!
//! Exited tasks remain in the task table so their identifiers cannot be
//! reused, and any further dispatch from them returns
//! [`SyscallError::PermissionDenied`].

use crate::capability::CapabilityTable;
use crate::ipc::{Message, MessageQueue};
use crate::paging::PageFlags;
use crate::syscall::{SyscallError, SyscallNumber};
use crate::vm::PageTableModel;
use crate::{Capability, KernelError, PhysAddr, Rights, VirtAddr};

/// Maximum number of task contexts held by the dispatcher.
pub const MAX_TASKS: usize = 16;

/// Object id guarding the dispatcher's shared physical memory map.
pub const MEMORY_OBJECT: u64 = 1;

/// Object id guarding read-only kernel telemetry.
pub const TELEMETRY_OBJECT: u64 = 2;

/// Base object id for per-task IPC endpoints.
pub const IPC_OBJECT_BASE: u64 = 1000;

/// Object id of a task's IPC endpoint.
pub const fn ipc_object(task_id: u32) -> u64 {
    IPC_OBJECT_BASE + task_id as u64
}

/// Snapshot of kernel telemetry returned by `TelemetryRead`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Telemetry {
    /// Number of active (non-exited) task contexts.
    pub tasks: u32,
    /// Current monotonic clock value in milliseconds.
    pub clock_ms: u64,
    /// Number of pages currently mapped in the shared page-table model.
    pub mapped_pages: usize,
}

/// Per-task kernel state: capabilities, IPC inbox and liveness.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskContext {
    id: u32,
    capabilities: CapabilityTable,
    inbox: MessageQueue,
    exited: bool,
}

impl TaskContext {
    fn new(id: u32) -> Self {
        Self {
            id,
            capabilities: CapabilityTable::new(),
            inbox: MessageQueue::new(),
            exited: false,
        }
    }

    pub const fn id(&self) -> u32 {
        self.id
    }

    pub const fn capabilities(&self) -> &CapabilityTable {
        &self.capabilities
    }

    pub const fn inbox(&self) -> &MessageQueue {
        &self.inbox
    }

    pub const fn is_exited(&self) -> bool {
        self.exited
    }
}

/// Structured syscall request matching [`SyscallNumber`] variants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyscallRequest {
    Yield,
    Exit,
    CapabilityLookup { handle: u16 },
    CapabilityRevoke { handle: u16 },
    IpcSend { target: u32, message: Message },
    IpcReceive,
    MemoryMap {
        virt: VirtAddr,
        phys: PhysAddr,
        flags: PageFlags,
    },
    MemoryUnmap { virt: VirtAddr },
    ClockMonotonic,
    TelemetryRead,
}

impl SyscallRequest {
    /// Return the stable syscall number for this request.
    pub const fn number(&self) -> SyscallNumber {
        match self {
            Self::Yield => SyscallNumber::Yield,
            Self::Exit => SyscallNumber::Exit,
            Self::CapabilityLookup { .. } => SyscallNumber::CapabilityLookup,
            Self::CapabilityRevoke { .. } => SyscallNumber::CapabilityRevoke,
            Self::IpcSend { .. } => SyscallNumber::IpcSend,
            Self::IpcReceive => SyscallNumber::IpcReceive,
            Self::MemoryMap { .. } => SyscallNumber::MemoryMap,
            Self::MemoryUnmap { .. } => SyscallNumber::MemoryUnmap,
            Self::ClockMonotonic => SyscallNumber::ClockMonotonic,
            Self::TelemetryRead => SyscallNumber::TelemetryRead,
        }
    }
}

/// Raw register-style syscall arguments for number-based dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyscallArgs {
    pub handle: u16,
    pub object: u64,
    pub virt: VirtAddr,
    pub phys: PhysAddr,
    pub flags: PageFlags,
    pub target: u32,
    pub message: Option<Message>,
}

impl SyscallArgs {
    pub const fn empty() -> Self {
        Self {
            handle: 0,
            object: 0,
            virt: VirtAddr::new(0),
            phys: PhysAddr::new(0),
            flags: PageFlags::NONE,
            target: 0,
            message: None,
        }
    }
}

impl Default for SyscallArgs {
    fn default() -> Self {
        Self::empty()
    }
}

/// Result of a successfully dispatched syscall.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyscallResult {
    Ok,
    Handle(u16),
    Capability(Capability),
    Message(Message),
    Address(PhysAddr),
    Telemetry(Telemetry),
    Time(u64),
    Yielded,
    Exited,
    Revoked,
}

/// Bounded syscall dispatcher with per-task capabilities and IPC inboxes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyscallDispatcher {
    tasks: [Option<TaskContext>; MAX_TASKS],
    page_table: PageTableModel,
    clock_ms: u64,
}

impl SyscallDispatcher {
    pub const fn new() -> Self {
        Self {
            tasks: [const { None }; MAX_TASKS],
            page_table: PageTableModel::new(),
            clock_ms: 0,
        }
    }

    fn find_task_index(&self, task_id: u32) -> Option<usize> {
        self.tasks
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|task| task.id == task_id))
    }

    fn task_ref(&self, index: usize) -> Result<&TaskContext, SyscallError> {
        self.tasks
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(SyscallError::NotFound)
    }

    fn task_mut(&mut self, index: usize) -> Result<&mut TaskContext, SyscallError> {
        self.tasks
            .get_mut(index)
            .and_then(Option::as_mut)
            .ok_or(SyscallError::NotFound)
    }

    fn task_has_right(&self, index: usize, object: u64, right: Rights) -> Result<bool, SyscallError> {
        let table = &self.task_ref(index)?.capabilities;
        for handle in 0..table.capacity() as u16 {
            if let Some(capability) = table.lookup(handle) {
                if capability.object == object && capability.allows(right) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn require_right(&self, index: usize, object: u64, right: Rights) -> Result<(), SyscallError> {
        if self.task_has_right(index, object, right)? {
            Ok(())
        } else {
            Err(SyscallError::PermissionDenied)
        }
    }

    /// Spawn a new task context with empty capabilities and inbox.
    pub fn spawn_task(&mut self, id: u32) -> Result<(), SyscallError> {
        if self.find_task_index(id).is_some() {
            return Err(SyscallError::InvalidArgument);
        }
        for slot in &mut self.tasks {
            if slot.is_none() {
                *slot = Some(TaskContext::new(id));
                return Ok(());
            }
        }
        Err(SyscallError::CapacityExceeded)
    }

    /// Number of occupied task slots (including exited tasks).
    pub fn task_count(&self) -> usize {
        self.tasks.iter().filter(|slot| slot.is_some()).count()
    }

    /// Number of active (non-exited) tasks.
    pub fn active_task_count(&self) -> usize {
        self.tasks
            .iter()
            .filter_map(Option::as_ref)
            .filter(|task| !task.exited)
            .count()
    }

    /// Read-only access to a task context.
    pub fn task(&self, task_id: u32) -> Option<&TaskContext> {
        self.find_task_index(task_id)
            .and_then(|index| self.tasks.get(index))
            .and_then(Option::as_ref)
    }

    /// Grant a capability to a task, returning its handle.
    pub fn grant_capability(
        &mut self,
        task_id: u32,
        object: u64,
        rights: Rights,
    ) -> Result<u16, SyscallError> {
        let index = self
            .find_task_index(task_id)
            .ok_or(SyscallError::NotFound)?;
        let task = self.task_mut(index)?;
        task.capabilities
            .grant(object, rights)
            .map_err(map_kernel_error)
    }

    /// Revoke a capability handle from a task.
    pub fn revoke_capability(&mut self, task_id: u32, handle: u16) -> Result<(), SyscallError> {
        let index = self
            .find_task_index(task_id)
            .ok_or(SyscallError::NotFound)?;
        let task = self.task_mut(index)?;
        task.capabilities
            .revoke(handle)
            .map(|_| ())
            .map_err(map_kernel_error)
    }

    /// Advance the monotonic clock without ever decreasing it.
    pub fn advance_clock(&mut self, ms: u64) -> u64 {
        self.clock_ms = self.clock_ms.saturating_add(ms);
        self.clock_ms
    }

    pub const fn clock_ms(&self) -> u64 {
        self.clock_ms
    }

    pub const fn mapped_pages(&self) -> usize {
        self.page_table.len()
    }

    /// Read-only view of the shared page-table model.
    pub const fn page_table(&self) -> &PageTableModel {
        &self.page_table
    }

    /// Dispatch a structured syscall request from `task_id`.
    pub fn dispatch(
        &mut self,
        task_id: u32,
        request: SyscallRequest,
    ) -> Result<SyscallResult, SyscallError> {
        let index = self
            .find_task_index(task_id)
            .ok_or(SyscallError::NotFound)?;
        if self.task_ref(index)?.exited {
            return Err(SyscallError::PermissionDenied);
        }

        match request {
            SyscallRequest::Yield => Ok(SyscallResult::Yielded),
            SyscallRequest::Exit => {
                self.task_mut(index)?.exited = true;
                Ok(SyscallResult::Exited)
            }
            SyscallRequest::CapabilityLookup { handle } => {
                let capability = self
                    .task_ref(index)?
                    .capabilities
                    .lookup(handle)
                    .ok_or(SyscallError::NotFound)?;
                Ok(SyscallResult::Capability(capability))
            }
            SyscallRequest::CapabilityRevoke { handle } => {
                self.task_mut(index)?
                    .capabilities
                    .revoke(handle)
                    .map_err(map_kernel_error)?;
                Ok(SyscallResult::Revoked)
            }
            SyscallRequest::IpcSend { target, message } => {
                // Authorize against the target's IPC object before looking up
                // the target, so a caller without WRITE cannot probe live or
                // exited task ids through error differences.
                self.require_right(index, ipc_object(target), Rights::WRITE)?;
                let target_index = self
                    .find_task_index(target)
                    .ok_or(SyscallError::NotFound)?;
                if self.task_ref(target_index)?.exited {
                    return Err(SyscallError::NotFound);
                }
                self.task_mut(target_index)?
                    .inbox
                    .push(message)
                    .map_err(map_kernel_error)?;
                Ok(SyscallResult::Ok)
            }
            SyscallRequest::IpcReceive => {
                let message = self
                    .task_mut(index)?
                    .inbox
                    .pop()
                    .ok_or(SyscallError::NotFound)?;
                Ok(SyscallResult::Message(message))
            }
            SyscallRequest::MemoryMap { virt, phys, flags } => {
                self.require_right(index, MEMORY_OBJECT, Rights::MAP)?;
                self.page_table
                    .map(virt, phys, flags)
                    .map_err(map_kernel_error)?;
                Ok(SyscallResult::Ok)
            }
            SyscallRequest::MemoryUnmap { virt } => {
                self.require_right(index, MEMORY_OBJECT, Rights::MAP)?;
                let removed = self.page_table.unmap(virt).map_err(map_kernel_error)?;
                Ok(SyscallResult::Address(removed.phys))
            }
            SyscallRequest::ClockMonotonic => Ok(SyscallResult::Time(self.clock_ms)),
            SyscallRequest::TelemetryRead => {
                self.require_right(index, TELEMETRY_OBJECT, Rights::READ)?;
                Ok(SyscallResult::Telemetry(Telemetry {
                    tasks: self.active_task_count() as u32,
                    clock_ms: self.clock_ms,
                    mapped_pages: self.page_table.len(),
                }))
            }
        }
    }

    /// Dispatch by stable syscall number using raw-style arguments.
    ///
    /// Unknown syscall numbers return [`SyscallError::NotFound`].
    pub fn dispatch_number(
        &mut self,
        task_id: u32,
        number: SyscallNumber,
        args: SyscallArgs,
    ) -> Result<SyscallResult, SyscallError> {
        let request = request_from_number(number, args)?;
        self.dispatch(task_id, request)
    }

    /// Dispatch by raw numeric syscall number.
    pub fn dispatch_raw(
        &mut self,
        task_id: u32,
        raw_number: u64,
        args: SyscallArgs,
    ) -> Result<SyscallResult, SyscallError> {
        let number = SyscallNumber::from_raw(raw_number).ok_or(SyscallError::NotFound)?;
        self.dispatch_number(task_id, number, args)
    }
}

impl Default for SyscallDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

fn request_from_number(
    number: SyscallNumber,
    args: SyscallArgs,
) -> Result<SyscallRequest, SyscallError> {
    match number {
        SyscallNumber::Yield => Ok(SyscallRequest::Yield),
        SyscallNumber::Exit => Ok(SyscallRequest::Exit),
        SyscallNumber::CapabilityLookup => Ok(SyscallRequest::CapabilityLookup {
            handle: args.handle,
        }),
        SyscallNumber::CapabilityRevoke => Ok(SyscallRequest::CapabilityRevoke {
            handle: args.handle,
        }),
        SyscallNumber::IpcSend => {
            let message = args.message.ok_or(SyscallError::InvalidArgument)?;
            Ok(SyscallRequest::IpcSend {
                target: args.target,
                message,
            })
        }
        SyscallNumber::IpcReceive => Ok(SyscallRequest::IpcReceive),
        SyscallNumber::MemoryMap => Ok(SyscallRequest::MemoryMap {
            virt: args.virt,
            phys: args.phys,
            flags: args.flags,
        }),
        SyscallNumber::MemoryUnmap => Ok(SyscallRequest::MemoryUnmap { virt: args.virt }),
        SyscallNumber::ClockMonotonic => Ok(SyscallRequest::ClockMonotonic),
        SyscallNumber::TelemetryRead => Ok(SyscallRequest::TelemetryRead),
    }
}

const fn map_kernel_error(error: KernelError) -> SyscallError {
    match error {
        KernelError::OutOfBounds
        | KernelError::AlreadyManaged
        | KernelError::NonCanonical => SyscallError::InvalidArgument,
        KernelError::NotAllocated => SyscallError::NotFound,
        KernelError::CapacityExceeded => SyscallError::CapacityExceeded,
        KernelError::InvalidRights => SyscallError::PermissionDenied,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::QUEUE_CAPACITY;
    use crate::paging::PageMapping;
    use crate::PAGE_SIZE;

    const PAGE: u64 = PAGE_SIZE as u64;

    fn user_rw() -> PageFlags {
        PageFlags::PRESENT
            .union(PageFlags::WRITABLE)
            .union(PageFlags::USER)
            .union(PageFlags::NO_EXECUTE)
    }

    fn present() -> PageFlags {
        PageFlags::PRESENT
    }

    fn dispatcher_with_task() -> SyscallDispatcher {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher
    }

    #[test]
    fn spawn_task_tracks_count_and_rejects_duplicates() {
        let mut dispatcher = SyscallDispatcher::new();
        assert_eq!(dispatcher.task_count(), 0);
        dispatcher.spawn_task(1).unwrap();
        assert_eq!(dispatcher.task_count(), 1);
        assert_eq!(
            dispatcher.spawn_task(1),
            Err(SyscallError::InvalidArgument)
        );
        dispatcher.spawn_task(2).unwrap();
        assert_eq!(dispatcher.task_count(), 2);
        assert_eq!(dispatcher.active_task_count(), 2);
    }

    #[test]
    fn spawn_task_is_bounded_to_max_tasks() {
        let mut dispatcher = SyscallDispatcher::new();
        for id in 0..MAX_TASKS as u32 {
            dispatcher.spawn_task(id).unwrap();
        }
        assert_eq!(dispatcher.task_count(), MAX_TASKS);
        assert_eq!(
            dispatcher.spawn_task(MAX_TASKS as u32),
            Err(SyscallError::CapacityExceeded)
        );
        assert_eq!(dispatcher.task_count(), MAX_TASKS);
    }

    #[test]
    fn memory_map_requires_map_capability() {
        let mut dispatcher = dispatcher_with_task();
        let request = SyscallRequest::MemoryMap {
            virt: VirtAddr::new(0x10_0000),
            phys: PhysAddr::new(0x20_0000),
            flags: present(),
        };
        assert_eq!(
            dispatcher.dispatch(1, request),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(dispatcher.mapped_pages(), 0);

        // A capability with the wrong right (READ) is not sufficient.
        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::READ)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, request),
            Err(SyscallError::PermissionDenied)
        );

        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();
        assert_eq!(dispatcher.dispatch(1, request), Ok(SyscallResult::Ok));
        assert_eq!(dispatcher.mapped_pages(), 1);
        assert_eq!(
            dispatcher.page_table().translate(VirtAddr::new(0x10_0000)),
            Some(PhysAddr::new(0x20_0000))
        );
    }

    #[test]
    fn memory_unmap_requires_map_capability_and_returns_phys() {
        let mut dispatcher = dispatcher_with_task();
        let map = SyscallRequest::MemoryMap {
            virt: VirtAddr::new(0x10_0000),
            phys: PhysAddr::new(0x20_0000),
            flags: present(),
        };
        assert_eq!(
            dispatcher.dispatch(1, map),
            Err(SyscallError::PermissionDenied)
        );
        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();
        dispatcher.dispatch(1, map).unwrap();

        let unmap = SyscallRequest::MemoryUnmap {
            virt: VirtAddr::new(0x10_0000),
        };
        assert_eq!(
            dispatcher.dispatch(1, unmap),
            Ok(SyscallResult::Address(PhysAddr::new(0x20_0000)))
        );
        assert_eq!(dispatcher.mapped_pages(), 0);
        assert_eq!(
            dispatcher.dispatch(1, unmap),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn memory_unmap_without_capability_is_denied() {
        let mut dispatcher = dispatcher_with_task();
        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();
        dispatcher
            .dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x10_0000),
                    phys: PhysAddr::new(0x20_0000),
                    flags: present(),
                },
            )
            .unwrap();
        let _ = dispatcher.revoke_capability(1, 0);
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryUnmap {
                    virt: VirtAddr::new(0x10_0000),
                },
            ),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(dispatcher.mapped_pages(), 1);
    }

    #[test]
    fn memory_map_rejects_wx_violation_and_missing_present() {
        let mut dispatcher = dispatcher_with_task();
        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();

        let wx_flags = PageFlags::PRESENT
            .union(PageFlags::WRITABLE)
            .union(PageFlags::USER);
        let wx = PageMapping::new(
            VirtAddr::new(0x10_0000),
            PhysAddr::new(0x20_0000),
            wx_flags,
        );
        // PageMapping only checks alignment/present; the W^X policy is checked
        // when the mapping is applied to the page-table model.
        assert!(wx.is_ok());
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x10_0000),
                    phys: PhysAddr::new(0x20_0000),
                    flags: wx_flags,
                },
            ),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(dispatcher.mapped_pages(), 0);

        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x10_0000),
                    phys: PhysAddr::new(0x20_0000),
                    flags: PageFlags::NONE,
                },
            ),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(dispatcher.mapped_pages(), 0);

        // Valid W^X-compliant user mapping succeeds.
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x10_0000),
                    phys: PhysAddr::new(0x20_0000),
                    flags: user_rw(),
                },
            ),
            Ok(SyscallResult::Ok)
        );
        assert_eq!(dispatcher.mapped_pages(), 1);
    }

    #[test]
    fn memory_map_rejects_misaligned_and_noncanonical_arguments() {
        let mut dispatcher = dispatcher_with_task();
        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x10_0001),
                    phys: PhysAddr::new(0x20_0000),
                    flags: present(),
                },
            ),
            Err(SyscallError::InvalidArgument)
        );
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x0000_8000_0000_0000),
                    phys: PhysAddr::new(0x20_0000),
                    flags: present(),
                },
            ),
            Err(SyscallError::InvalidArgument)
        );
        assert_eq!(dispatcher.mapped_pages(), 0);
    }

    #[test]
    fn ipc_send_requires_write_capability_on_target_object() {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher.spawn_task(2).unwrap();
        let message = Message::new(1, 7, b"ping").unwrap();
        let send = SyscallRequest::IpcSend {
            target: 2,
            message,
        };
        assert_eq!(
            dispatcher.dispatch(1, send),
            Err(SyscallError::PermissionDenied)
        );

        // READ is not enough, and a cap on another object is not enough.
        dispatcher
            .grant_capability(1, ipc_object(2), Rights::READ)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, send),
            Err(SyscallError::PermissionDenied)
        );
        dispatcher
            .grant_capability(1, ipc_object(3), Rights::WRITE)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, send),
            Err(SyscallError::PermissionDenied)
        );

        dispatcher
            .grant_capability(1, ipc_object(2), Rights::WRITE)
            .unwrap();
        assert_eq!(dispatcher.dispatch(1, send), Ok(SyscallResult::Ok));
        assert_eq!(dispatcher.task(2).unwrap().inbox().len(), 1);
    }

    #[test]
    fn ipc_send_rejects_missing_or_exited_target() {
        let mut dispatcher = dispatcher_with_task();
        dispatcher
            .grant_capability(1, ipc_object(9), Rights::WRITE)
            .unwrap();
        let message = Message::new(1, 1, b"x").unwrap();
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::IpcSend {
                    target: 9,
                    message,
                },
            ),
            Err(SyscallError::NotFound)
        );

        dispatcher.spawn_task(2).unwrap();
        dispatcher
            .grant_capability(1, ipc_object(2), Rights::WRITE)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(2, SyscallRequest::Exit),
            Ok(SyscallResult::Exited)
        );
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::IpcSend {
                    target: 2,
                    message,
                },
            ),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn ipc_send_without_right_does_not_probe_target_existence() {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher.spawn_task(2).unwrap();
        let message = Message::new(1, 1, b"probe").unwrap();

        // Neither a live target nor a missing target leaks information to a
        // caller that lacks WRITE on the target's IPC object.
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::IpcSend {
                    target: 2,
                    message,
                },
            ),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::IpcSend {
                    target: 9,
                    message,
                },
            ),
            Err(SyscallError::PermissionDenied)
        );

        dispatcher.dispatch(2, SyscallRequest::Exit).unwrap();
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::IpcSend {
                    target: 2,
                    message,
                },
            ),
            Err(SyscallError::PermissionDenied)
        );
    }

    #[test]
    fn ipc_inbox_is_bounded() {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher.spawn_task(2).unwrap();
        dispatcher
            .grant_capability(1, ipc_object(2), Rights::WRITE)
            .unwrap();
        for tag in 0..QUEUE_CAPACITY as u16 {
            let message = Message::new(1, tag, b"m").unwrap();
            assert_eq!(
                dispatcher.dispatch(
                    1,
                    SyscallRequest::IpcSend {
                        target: 2,
                        message,
                    },
                ),
                Ok(SyscallResult::Ok)
            );
        }
        let overflow = Message::new(1, 99, b"m").unwrap();
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::IpcSend {
                    target: 2,
                    message: overflow,
                },
            ),
            Err(SyscallError::CapacityExceeded)
        );
        assert_eq!(dispatcher.task(2).unwrap().inbox().len(), QUEUE_CAPACITY);
    }

    #[test]
    fn ipc_receive_pops_in_order_and_empty_is_not_found() {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher.spawn_task(2).unwrap();
        assert_eq!(
            dispatcher.dispatch(2, SyscallRequest::IpcReceive),
            Err(SyscallError::NotFound)
        );

        dispatcher
            .grant_capability(1, ipc_object(2), Rights::WRITE)
            .unwrap();
        let first = Message::new(1, 10, b"first").unwrap();
        let second = Message::new(1, 11, b"second").unwrap();
        dispatcher
            .dispatch(1, SyscallRequest::IpcSend { target: 2, message: first })
            .unwrap();
        dispatcher
            .dispatch(1, SyscallRequest::IpcSend { target: 2, message: second })
            .unwrap();

        assert_eq!(
            dispatcher.dispatch(2, SyscallRequest::IpcReceive),
            Ok(SyscallResult::Message(first))
        );
        assert_eq!(
            dispatcher.dispatch(2, SyscallRequest::IpcReceive),
            Ok(SyscallResult::Message(second))
        );
        assert_eq!(
            dispatcher.dispatch(2, SyscallRequest::IpcReceive),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn capability_lookup_returns_only_callers_capability() {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher.spawn_task(2).unwrap();
        let handle = dispatcher
            .grant_capability(1, TELEMETRY_OBJECT, Rights::READ)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::CapabilityLookup { handle }),
            Ok(SyscallResult::Capability(Capability::new(
                TELEMETRY_OBJECT,
                Rights::READ,
            )))
        );
        assert_eq!(
            dispatcher.dispatch(2, SyscallRequest::CapabilityLookup { handle }),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::CapabilityLookup { handle: 63 }),
            Err(SyscallError::NotFound)
        );
        // The handle-space sentinel at capacity is not valid.
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::CapabilityLookup {
                    handle: u16::MAX
                },
            ),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn capability_revoke_removes_capability_and_blocks_future_use() {
        let mut dispatcher = dispatcher_with_task();
        let handle = dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::CapabilityRevoke { handle }),
            Ok(SyscallResult::Revoked)
        );
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::CapabilityLookup { handle }),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::CapabilityRevoke { handle }),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(0x10_0000),
                    phys: PhysAddr::new(0x20_0000),
                    flags: present(),
                },
            ),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(
            dispatcher.revoke_capability(1, handle),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn grant_and_revoke_validate_task_and_rights() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.grant_capability(9, MEMORY_OBJECT, Rights::MAP),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.grant_capability(1, MEMORY_OBJECT, Rights::NONE),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(
            dispatcher.revoke_capability(9, 0),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.revoke_capability(1, 0),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn api_capability_revoke_removes_capability() {
        let mut dispatcher = dispatcher_with_task();
        let handle = dispatcher
            .grant_capability(1, TELEMETRY_OBJECT, Rights::READ)
            .unwrap();
        assert!(dispatcher.task(1).unwrap().capabilities().lookup(handle).is_some());
        dispatcher.revoke_capability(1, handle).unwrap();
        assert!(dispatcher.task(1).unwrap().capabilities().lookup(handle).is_none());
    }

    #[test]
    fn exit_marks_task_exited_and_blocks_further_calls() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::Exit),
            Ok(SyscallResult::Exited)
        );
        assert!(dispatcher.task(1).unwrap().is_exited());
        assert_eq!(dispatcher.task_count(), 1);
        assert_eq!(dispatcher.active_task_count(), 0);

        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::Yield),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::ClockMonotonic),
            Err(SyscallError::PermissionDenied)
        );
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::Exit),
            Err(SyscallError::PermissionDenied)
        );
        // Task ids are not reused after exit.
        assert_eq!(
            dispatcher.spawn_task(1),
            Err(SyscallError::InvalidArgument)
        );
    }

    #[test]
    fn dispatch_for_unknown_task_is_not_found() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.dispatch(42, SyscallRequest::Yield),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.dispatch(0, SyscallRequest::ClockMonotonic),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn unknown_syscall_number_is_not_found() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.dispatch_raw(1, 10, SyscallArgs::empty()),
            Err(SyscallError::NotFound)
        );
        assert_eq!(
            dispatcher.dispatch_raw(1, u64::MAX, SyscallArgs::empty()),
            Err(SyscallError::NotFound)
        );
    }

    #[test]
    fn number_dispatch_maps_arguments_to_requests() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.dispatch_number(1, SyscallNumber::Yield, SyscallArgs::empty()),
            Ok(SyscallResult::Yielded)
        );
        assert_eq!(
            dispatcher.dispatch_raw(1, SyscallNumber::Exit as u64, SyscallArgs::empty()),
            Ok(SyscallResult::Exited)
        );
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.dispatch_number(1, SyscallNumber::IpcSend, SyscallArgs::empty()),
            Err(SyscallError::InvalidArgument)
        );
    }

    #[test]
    fn clock_is_monotonic_and_saturates() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(dispatcher.clock_ms(), 0);
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::ClockMonotonic),
            Ok(SyscallResult::Time(0))
        );
        assert_eq!(dispatcher.advance_clock(25), 25);
        assert_eq!(dispatcher.advance_clock(0), 25);
        assert_eq!(dispatcher.advance_clock(100), 125);
        assert_eq!(dispatcher.clock_ms(), 125);
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::ClockMonotonic),
            Ok(SyscallResult::Time(125))
        );
        // Saturation never wraps the monotonic clock.
        dispatcher.advance_clock(u64::MAX - 10);
        assert_eq!(dispatcher.clock_ms(), u64::MAX);
        assert_eq!(dispatcher.advance_clock(5), u64::MAX);
    }

    #[test]
    fn telemetry_requires_read_capability() {
        let mut dispatcher = dispatcher_with_task();
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::TelemetryRead),
            Err(SyscallError::PermissionDenied)
        );
        dispatcher
            .grant_capability(1, TELEMETRY_OBJECT, Rights::WRITE)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::TelemetryRead),
            Err(SyscallError::PermissionDenied)
        );
        dispatcher
            .grant_capability(1, TELEMETRY_OBJECT, Rights::READ)
            .unwrap();
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::TelemetryRead),
            Ok(SyscallResult::Telemetry(Telemetry {
                tasks: 1,
                clock_ms: 0,
                mapped_pages: 0,
            }))
        );
    }

    #[test]
    fn telemetry_counts_active_tasks_clock_and_mapped_pages() {
        let mut dispatcher = SyscallDispatcher::new();
        dispatcher.spawn_task(1).unwrap();
        dispatcher.spawn_task(2).unwrap();
        dispatcher.spawn_task(3).unwrap();
        dispatcher
            .grant_capability(1, TELEMETRY_OBJECT, Rights::READ)
            .unwrap();
        dispatcher
            .grant_capability(1, MEMORY_OBJECT, Rights::MAP)
            .unwrap();
        dispatcher.advance_clock(77);
        dispatcher
            .dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(PAGE),
                    phys: PhysAddr::new(2 * PAGE),
                    flags: present(),
                },
            )
            .unwrap();
        dispatcher
            .dispatch(
                1,
                SyscallRequest::MemoryMap {
                    virt: VirtAddr::new(3 * PAGE),
                    phys: PhysAddr::new(4 * PAGE),
                    flags: user_rw(),
                },
            )
            .unwrap();
        dispatcher.dispatch(3, SyscallRequest::Exit).unwrap();

        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::TelemetryRead),
            Ok(SyscallResult::Telemetry(Telemetry {
                tasks: 2,
                clock_ms: 77,
                mapped_pages: 2,
            }))
        );
        assert_eq!(dispatcher.mapped_pages(), 2);
    }

    #[test]
    fn yield_succeeds_without_exiting_and_keeps_state() {
        let mut dispatcher = dispatcher_with_task();
        dispatcher.advance_clock(5);
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::Yield),
            Ok(SyscallResult::Yielded)
        );
        assert!(!dispatcher.task(1).unwrap().is_exited());
        assert_eq!(dispatcher.clock_ms(), 5);
        assert_eq!(dispatcher.active_task_count(), 1);
        // Task still accepts subsequent calls.
        assert_eq!(
            dispatcher.dispatch(1, SyscallRequest::ClockMonotonic),
            Ok(SyscallResult::Time(5))
        );
    }
}
