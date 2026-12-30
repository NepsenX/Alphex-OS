#![no_std]
//! Allocation-free policy primitives shared by Alphex user-space services.
//! This crate is not the Linux kernel, a kernel module, or a bootable kernel image.
//! Linux remains responsible for privileged scheduling, memory and device enforcement.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Capability {
    ReadTelemetry = 0, SpawnTask = 1, ReadStorage = 2, WriteStorage = 3,
    Network = 4, Accelerator = 5, ManageServices = 6, UpdateSystem = 7,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CapabilitySet { bits: u64 }

impl CapabilitySet {
    pub const fn empty() -> Self { Self { bits: 0 } }
    pub const fn with(self, capability: Capability) -> Self {
        Self { bits: self.bits | (1_u64 << capability as u8) }
    }
    pub const fn contains(self, capability: Capability) -> bool {
        (self.bits & (1_u64 << capability as u8)) != 0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ResourceBudget {
    pub memory_bytes: u64,
    pub cpu_millis: u32,
    pub storage_bytes: u64,
}
impl ResourceBudget {
    pub const fn is_nonzero(self) -> bool {
        self.memory_bytes > 0 && self.cpu_millis > 0 && self.storage_bytes > 0
    }
    pub const fn fits_within(self, envelope: Self) -> bool {
        self.memory_bytes <= envelope.memory_bytes
            && self.cpu_millis <= envelope.cpu_millis
            && self.storage_bytes <= envelope.storage_bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState { New, Ready, Running, Blocked, Exited }

pub const fn transition_allowed(from: TaskState, to: TaskState) -> bool {
    matches!((from, to),
        (TaskState::New, TaskState::Ready)
        | (TaskState::Ready, TaskState::Running)
        | (TaskState::Running, TaskState::Ready)
        | (TaskState::Running, TaskState::Blocked)
        | (TaskState::Running, TaskState::Exited)
        | (TaskState::Blocked, TaskState::Ready)
        | (TaskState::Blocked, TaskState::Exited))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_capabilities() {
        let set = CapabilitySet::empty().with(Capability::ReadTelemetry);
        assert!(set.contains(Capability::ReadTelemetry));
        assert!(!set.contains(Capability::UpdateSystem));
    }
    #[test]
    fn budgets_are_bounded() {
        let max = ResourceBudget { memory_bytes: 1024, cpu_millis: 100, storage_bytes: 4096 };
        let request = ResourceBudget { memory_bytes: 512, cpu_millis: 50, storage_bytes: 2048 };
        assert!(request.is_nonzero());
        assert!(request.fits_within(max));
        assert!(!ResourceBudget { memory_bytes: 2048, ..request }.fits_within(max));
    }
    #[test]
    fn exited_task_cannot_restart() {
        assert!(transition_allowed(TaskState::Running, TaskState::Exited));
        assert!(!transition_allowed(TaskState::Exited, TaskState::Ready));
    }
}
