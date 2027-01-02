//! Typed runtime errors and operation identifiers.

use alphex_fs::FsError;
use alphex_init::InitError;
use alphex_kernel_core::Capability;
use std::fmt;

/// Policy-checked runtime operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum Operation {
    /// Starting a registered service.
    ServiceStart,
    /// Stopping a running service.
    ServiceStop,
    /// Restarting a registered service.
    ServiceRestart,
    /// Registering a new managed service.
    ServiceRegister,
    /// Reading a file from the caller's workspace.
    FsRead,
    /// Writing or creating files or directories in the caller's workspace.
    FsWrite,
    /// Deleting a file or empty directory from the caller's workspace.
    FsDelete,
    /// Sending an IPC message.
    IpcSend,
    /// Receiving an IPC message.
    IpcReceive,
    /// Requesting a capability for a service.
    CapabilityRequest,
    /// Granting a capability to a service.
    CapabilityGrant,
    /// Revoking a capability from a service.
    CapabilityRevoke,
    /// Querying the granted and pending capabilities of a service.
    CapabilityQuery,
    /// Opening a network peer connection for a service.
    NetworkPeer,
    /// Spawning a process-table entry.
    ProcessSpawn,
    /// Scheduling or yielding processes in the process table.
    ProcessSchedule,
    /// Exiting a process-table entry.
    ProcessExit,
    /// Waiting for and reaping an exited process.
    ProcessWait,
    /// Mapping/allocating frames for a process.
    ProcessMap,
    /// Reclaiming a process's allocated frames.
    ProcessReclaim,
}

impl Operation {
    /// Stable machine-readable label used in diagnostics and audit records.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ServiceStart => "service-start",
            Self::ServiceStop => "service-stop",
            Self::ServiceRestart => "service-restart",
            Self::ServiceRegister => "service-register",
            Self::FsRead => "fs-read",
            Self::FsWrite => "fs-write",
            Self::FsDelete => "fs-delete",
            Self::IpcSend => "ipc-send",
            Self::IpcReceive => "ipc-receive",
            Self::CapabilityRequest => "capability-request",
            Self::CapabilityGrant => "capability-grant",
            Self::CapabilityRevoke => "capability-revoke",
            Self::CapabilityQuery => "capability-query",
            Self::NetworkPeer => "network-peer",
            Self::ProcessSpawn => "process-spawn",
            Self::ProcessSchedule => "process-schedule",
            Self::ProcessExit => "process-exit",
            Self::ProcessWait => "process-wait",
            Self::ProcessMap => "process-map",
            Self::ProcessReclaim => "process-reclaim",
        }
    }
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Errors returned by the policy layer and [`crate::SystemRuntime`].
///
/// Every variant is explicit and comparable so tests and audit consumers can
/// match on the exact failure without parsing strings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SystemError {
    /// Blood policy source could not be parsed.
    PolicyParse(String),
    /// The Blood policy or the runtime allowlist denied an operation.
    PolicyDenied {
        /// Actor that attempted the operation.
        actor: String,
        /// Operation that was denied.
        operation: Operation,
        /// Human-readable reason returned by the policy layer.
        reason: String,
    },
    /// Service or capability identifier failed validation.
    InvalidServiceName(String),
    /// The declarative executable/entry descriptor is malformed.
    InvalidExecutable(String),
    /// The requested resource budget is zero or otherwise invalid.
    InvalidBudget(String),
    /// The recovery policy is outside the supported bounds.
    InvalidRecovery(String),
    /// A generic argument failed validation.
    InvalidArgument(String),
    /// No service is registered under the given name.
    UnknownService(String),
    /// The service exists but is not in the `Running` state.
    ServiceNotRunning(String),
    /// The underlying init service manager rejected the request.
    Init(InitError),
    /// The runtime did not grant the required kernel capability.
    CapabilityDenied {
        /// Service whose capability check failed.
        service: String,
        /// Missing capability.
        capability: Capability,
    },
    /// A capability was granted without a matching pending request.
    CapabilityNotRequested {
        /// Target service.
        service: String,
        /// Capability that was not requested.
        capability: Capability,
    },
    /// A registered service attempted to grant a capability it does not hold.
    PrivilegeEscalation {
        /// Service that attempted the grant.
        actor: String,
        /// Service that would have received the capability.
        service: String,
        /// Capability that the actor lacks.
        capability: Capability,
    },
    /// An IPC endpoint identifier failed validation.
    InvalidIpcEndpoint(String),
    /// The underlying VFS rejected the operation.
    Fs(FsError),
    /// The write would exceed the service's `storage_bytes` budget.
    QuotaExceeded {
        /// Service whose workspace quota would be exceeded.
        service: String,
        /// Projected byte usage after the write.
        requested: u64,
        /// Configured quota in bytes.
        quota: u64,
    },
    /// IPC payload exceeds [`crate::MAX_IPC_PAYLOAD_BYTES`].
    IpcPayloadTooLarge {
        /// Attempted payload length.
        bytes: usize,
        /// Maximum allowed payload length.
        limit: usize,
    },
    /// The receiver's inbox is at [`crate::MAX_IPC_QUEUE`].
    IpcQueueFull {
        /// Receiver whose queue is full.
        service: String,
    },
    /// The receiver's inbox has no pending messages.
    IpcQueueEmpty {
        /// Receiver whose queue is empty.
        service: String,
    },
    /// The process table reached [`crate::MAX_PROCESSES`].
    ProcessTableFull {
        /// Maximum retained processes.
        limit: usize,
    },
    /// Monotonic PID or address-space allocation would overflow `u32`.
    IdExhausted,
    /// Process name failed validation (empty, too long, or bad characters).
    InvalidProcessName(String),
    /// Another retained process already uses this name.
    DuplicateProcessName(String),
    /// PID 0 is never a valid process identifier.
    InvalidPid(u32),
    /// No process with this PID is retained in the table.
    UnknownProcess(u32),
    /// The requested process state transition is invalid for its current state.
    InvalidProcessTransition {
        /// Process whose transition was rejected.
        pid: u32,
        /// Current state at the time of rejection.
        state: &'static str,
        /// Attempted transition label.
        action: &'static str,
    },
    /// An operation requiring a currently running process found none.
    NoRunningProcess,
    /// The target process is not a direct child of the waiting parent.
    NotChild {
        /// Parent the caller claimed.
        parent: u32,
        /// Target process that is not a child of `parent`.
        pid: u32,
    },
    /// A wait request cannot make progress without blocking the model.
    WaitWouldBlock {
        /// Target PID, or 0 when waiting for any child.
        pid: u32,
    },
    /// A frame allocation would exceed a per-process or table-wide bound.
    FrameAllocationExceeded {
        /// Process whose allocation was rejected.
        pid: u32,
        /// Frames requested in this call.
        requested: u32,
        /// Frames still available to that process.
        available: u32,
    },
}

impl SystemError {
    /// Stable machine-readable error code recorded in audit entries.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PolicyParse(_) => "policy-parse",
            Self::PolicyDenied { .. } => "policy-denied",
            Self::InvalidServiceName(_) => "invalid-service-name",
            Self::InvalidExecutable(_) => "invalid-executable",
            Self::InvalidBudget(_) => "invalid-budget",
            Self::InvalidRecovery(_) => "invalid-recovery",
            Self::InvalidArgument(_) => "invalid-argument",
            Self::UnknownService(_) => "unknown-service",
            Self::ServiceNotRunning(_) => "service-not-running",
            Self::Init(err) => match err {
                InitError::UnknownService(_) => "unknown-service",
                InitError::DuplicateService(_) => "duplicate-service",
                InitError::DependencyCycle(_) => "dependency-cycle",
                InitError::MissingDependency { .. } => "missing-dependency",
                InitError::AlreadyRunning(_) => "already-running",
                InitError::NotRunning(_) => "not-running",
                InitError::InvalidName(_) => "invalid-service-name",
                InitError::CapabilityDenied { .. } => "capability-denied",
                InitError::TooManyServices(_) => "capacity-exceeded",
                InitError::HasRunningDependents { .. } => "has-running-dependents",
                InitError::TooManyDependencies(_) | InitError::TooManyCapabilities(_) => {
                    "invalid-argument"
                }
            },
            Self::CapabilityDenied { .. } => "capability-denied",
            Self::CapabilityNotRequested { .. } => "capability-not-requested",
            Self::PrivilegeEscalation { .. } => "privilege-escalation",
            Self::InvalidIpcEndpoint(_) => "invalid-ipc-endpoint",
            Self::Fs(FsError::NotFound) => "fs-not-found",
            Self::Fs(FsError::NotDirectory) => "fs-not-directory",
            Self::Fs(FsError::IsDirectory) => "fs-is-directory",
            Self::Fs(FsError::AlreadyExists) => "fs-already-exists",
            Self::Fs(FsError::NameTooLong) => "fs-name-too-long",
            Self::Fs(FsError::TooManyNodes) => "fs-too-many-nodes",
            Self::Fs(FsError::QuotaExceeded) => "fs-quota-exceeded",
            Self::Fs(FsError::InvalidPath) => "fs-invalid-path",
            Self::Fs(FsError::PermissionDenied) => "fs-permission-denied",
            Self::Fs(FsError::NotEmpty) => "fs-not-empty",
            Self::QuotaExceeded { .. } => "quota-exceeded",
            Self::IpcPayloadTooLarge { .. } => "ipc-payload-too-large",
            Self::IpcQueueFull { .. } => "ipc-queue-full",
            Self::IpcQueueEmpty { .. } => "ipc-queue-empty",
            Self::ProcessTableFull { .. } => "process-table-full",
            Self::IdExhausted => "id-exhausted",
            Self::InvalidProcessName(_) => "invalid-process-name",
            Self::DuplicateProcessName(_) => "duplicate-process-name",
            Self::InvalidPid(_) => "invalid-pid",
            Self::UnknownProcess(_) => "unknown-process",
            Self::InvalidProcessTransition { .. } => "invalid-process-transition",
            Self::NoRunningProcess => "no-running-process",
            Self::NotChild { .. } => "not-child",
            Self::WaitWouldBlock { .. } => "would-block",
            Self::FrameAllocationExceeded { .. } => "frame-allocation-exceeded",
        }
    }
}

impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PolicyParse(detail) => write!(f, "policy parse failed: {detail}"),
            Self::PolicyDenied {
                actor,
                operation,
                reason,
            } => write!(f, "policy denied '{operation}' for '{actor}': {reason}"),
            Self::InvalidServiceName(label) => write!(f, "invalid service name: '{label}'"),
            Self::InvalidExecutable(label) => write!(f, "invalid executable descriptor: '{label}'"),
            Self::InvalidBudget(detail) => write!(f, "invalid resource budget: {detail}"),
            Self::InvalidRecovery(detail) => write!(f, "invalid recovery policy: {detail}"),
            Self::InvalidArgument(detail) => write!(f, "invalid argument: {detail}"),
            Self::UnknownService(name) => write!(f, "unknown service: '{name}'"),
            Self::ServiceNotRunning(name) => write!(f, "service is not running: '{name}'"),
            Self::Init(err) => write!(f, "init error: {err}"),
            Self::CapabilityDenied {
                service,
                capability,
            } => write!(
                f,
                "service '{service}' lacks capability '{}'",
                crate::policy::capability_name(*capability)
            ),
            Self::CapabilityNotRequested {
                service,
                capability,
            } => write!(
                f,
                "service '{service}' has not requested capability '{}'",
                crate::policy::capability_name(*capability)
            ),
            Self::PrivilegeEscalation {
                actor,
                service,
                capability,
            } => write!(
                f,
                "service '{actor}' lacks capability '{}' and cannot grant it to '{service}'",
                crate::policy::capability_name(*capability)
            ),
            Self::InvalidIpcEndpoint(label) => write!(f, "invalid IPC endpoint: '{label}'"),
            Self::Fs(err) => write!(f, "filesystem error: {err}"),
            Self::QuotaExceeded {
                service,
                requested,
                quota,
            } => write!(
                f,
                "workspace quota exceeded for '{service}': {requested} > {quota} bytes"
            ),
            Self::IpcPayloadTooLarge { bytes, limit } => {
                write!(f, "IPC payload of {bytes} bytes exceeds limit {limit}")
            }
            Self::IpcQueueFull { service } => {
                write!(f, "IPC queue is full for service '{service}'")
            }
            Self::IpcQueueEmpty { service } => {
                write!(f, "IPC queue is empty for service '{service}'")
            }
            Self::ProcessTableFull { limit } => {
                write!(f, "process table is full (limit {limit})")
            }
            Self::IdExhausted => write!(f, "process id or address-space id space exhausted"),
            Self::InvalidProcessName(label) => write!(f, "invalid process name: '{label}'"),
            Self::DuplicateProcessName(label) => {
                write!(f, "duplicate process name: '{label}'")
            }
            Self::InvalidPid(pid) => write!(f, "invalid process id: {pid}"),
            Self::UnknownProcess(pid) => write!(f, "unknown process: {pid}"),
            Self::InvalidProcessTransition {
                pid,
                state,
                action,
            } => write!(
                f,
                "invalid process transition '{action}' for pid {pid} in state '{state}'"
            ),
            Self::NoRunningProcess => write!(f, "no process is currently running"),
            Self::NotChild { parent, pid } => {
                write!(f, "process {pid} is not a child of process {parent}")
            }
            Self::WaitWouldBlock { pid } => {
                if *pid == 0 {
                    write!(f, "wait for any child would block: no exited child is ready")
                } else {
                    write!(f, "wait for pid {pid} would block: process is still live")
                }
            }
            Self::FrameAllocationExceeded {
                pid,
                requested,
                available,
            } => write!(
                f,
                "frame allocation of {requested} for pid {pid} exceeds available frames {available}"
            ),
        }
    }
}

impl std::error::Error for SystemError {}

impl From<InitError> for SystemError {
    fn from(error: InitError) -> Self {
        Self::Init(error)
    }
}

impl From<FsError> for SystemError {
    fn from(error: FsError) -> Self {
        Self::Fs(error)
    }
}
