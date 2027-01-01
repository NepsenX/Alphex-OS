#![no_std]
//! Allocation-free policy primitives shared by Alphex user-space services.
//! This crate is not the Linux kernel, a kernel module, or a bootable kernel image.
//! Linux remains responsible for privileged scheduling, memory and device enforcement.

pub mod policy;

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

    /// Returns a set with `capability` cleared.
    pub const fn without(self, capability: Capability) -> Self {
        Self { bits: self.bits & !(1_u64 << capability as u8) }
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
    #[test]
    fn capability_bits_are_independent_and_idempotent() {
        let all = [
            Capability::ReadTelemetry,
            Capability::SpawnTask,
            Capability::ReadStorage,
            Capability::WriteStorage,
            Capability::Network,
            Capability::Accelerator,
            Capability::ManageServices,
            Capability::UpdateSystem,
        ];
        let empty = CapabilitySet::empty();
        for capability in all {
            assert!(!empty.contains(capability));
            let set = CapabilitySet::empty().with(capability);
            assert!(set.contains(capability));
            assert_eq!(set.with(capability), set);
            for other in all {
                if other != capability {
                    assert!(!set.contains(other));
                }
            }
        }
        assert_eq!(CapabilitySet::default(), empty);
    }
    #[test]
    fn task_transitions_complete_and_safe() {
        let allowed = [
            (TaskState::New, TaskState::Ready),
            (TaskState::Ready, TaskState::Running),
            (TaskState::Running, TaskState::Ready),
            (TaskState::Running, TaskState::Blocked),
            (TaskState::Running, TaskState::Exited),
            (TaskState::Blocked, TaskState::Ready),
            (TaskState::Blocked, TaskState::Exited),
        ];
        let states = [
            TaskState::New,
            TaskState::Ready,
            TaskState::Running,
            TaskState::Blocked,
            TaskState::Exited,
        ];
        for from in states {
            assert!(!transition_allowed(from, from));
            for to in states {
                assert_eq!(transition_allowed(from, to), allowed.contains(&(from, to)));
            }
        }
        assert!(!transition_allowed(TaskState::New, TaskState::Running));
        assert!(!transition_allowed(TaskState::Blocked, TaskState::Running));
        for to in states {
            assert!(!transition_allowed(TaskState::Exited, to));
        }
    }
    #[test]
    fn budget_zero_and_boundary_checks() {
        let zero = ResourceBudget::default();
        assert!(!zero.is_nonzero());
        assert!(zero.fits_within(zero));
        assert!(!ResourceBudget { memory_bytes: 1, ..zero }.is_nonzero());
        assert!(!ResourceBudget { cpu_millis: 1, ..zero }.is_nonzero());
        assert!(!ResourceBudget { storage_bytes: 1, ..zero }.is_nonzero());
        let max = ResourceBudget { memory_bytes: u64::MAX, cpu_millis: u32::MAX, storage_bytes: u64::MAX };
        assert!(max.is_nonzero());
        assert!(max.fits_within(max));
        let envelope = ResourceBudget { memory_bytes: 10, cpu_millis: 10, storage_bytes: 10 };
        assert!(ResourceBudget { memory_bytes: 10, cpu_millis: 10, storage_bytes: 10 }.fits_within(envelope));
        assert!(!ResourceBudget { memory_bytes: 11, cpu_millis: 10, storage_bytes: 10 }.fits_within(envelope));
        assert!(!ResourceBudget { memory_bytes: 10, cpu_millis: 11, storage_bytes: 10 }.fits_within(envelope));
        assert!(!ResourceBudget { memory_bytes: 10, cpu_millis: 10, storage_bytes: 11 }.fits_within(envelope));
        assert!(ResourceBudget { memory_bytes: 0, cpu_millis: 10, storage_bytes: 10 }.fits_within(envelope));
    }
}
