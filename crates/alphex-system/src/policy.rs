//! Mapping between runtime operations, policy actions, and kernel
//! capabilities.

use alphex_kernel_core::Capability;
use alphex_policy::ActionKind;

use crate::error::Operation;

/// Stable machine-readable name of a kernel capability.
///
/// The names match the capability identifiers accepted by the Blood kernel
/// policy parser (`crates/blood-lang/src/domains.rs`).
pub const fn capability_name(capability: Capability) -> &'static str {
    match capability {
        Capability::ReadTelemetry => "read-telemetry",
        Capability::SpawnTask => "spawn-task",
        Capability::ReadStorage => "read-storage",
        Capability::WriteStorage => "write-storage",
        Capability::Network => "network",
        Capability::Accelerator => "accelerator",
        Capability::ManageServices => "manage-services",
        Capability::UpdateSystem => "update-system",
    }
}

/// Parses a capability name back into [`Capability`].
pub fn capability_from_name(name: &str) -> Option<Capability> {
    match name {
        "read-telemetry" => Some(Capability::ReadTelemetry),
        "spawn-task" => Some(Capability::SpawnTask),
        "read-storage" => Some(Capability::ReadStorage),
        "write-storage" => Some(Capability::WriteStorage),
        "network" => Some(Capability::Network),
        "accelerator" => Some(Capability::Accelerator),
        "manage-services" => Some(Capability::ManageServices),
        "update-system" => Some(Capability::UpdateSystem),
        _ => None,
    }
}

/// Blood policy action that governs `operation`.
///
/// IPC operations return `None` because the kernel Blood policy language has
/// no IPC action; those operations require an explicit runtime allowlist
/// entry via [`crate::SystemRuntime::allow_operation`] instead.
pub const fn operation_action(operation: Operation) -> Option<ActionKind> {
    match operation {
        Operation::ServiceStart
        | Operation::ServiceStop
        | Operation::ServiceRestart
        | Operation::ServiceRegister
        | Operation::CapabilityGrant
        | Operation::CapabilityRevoke
        | Operation::CapabilityQuery => Some(ActionKind::ManageServices),
        Operation::FsRead => Some(ActionKind::ReadStorage),
        Operation::FsWrite | Operation::FsDelete => Some(ActionKind::WriteStorage),
        Operation::CapabilityRequest
        | Operation::ProcessSpawn
        | Operation::ProcessSchedule
        | Operation::ProcessExit
        | Operation::ProcessWait
        | Operation::ProcessMap
        | Operation::ProcessReclaim => Some(ActionKind::SpawnTask),
        Operation::NetworkPeer => Some(ActionKind::Network),
        Operation::IpcSend | Operation::IpcReceive => None,
    }
}
