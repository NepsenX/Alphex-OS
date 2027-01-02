#![forbid(unsafe_code)]
//! `alphex-system` — policy-gated, host-testable system runtime supervisor.
//!
//! This crate composes the existing `alphex-policy`, `alphex-init`,
//! `alphex-fs`, and `alphex-kernel-core` building blocks into one
//! deterministic runtime model:
//!
//! - Every operation is checked against a deny-by-default Blood
//!   [`PolicySet`](alphex_policy::PolicySet). IPC operations, which have no
//!   Blood policy action, additionally require an explicit runtime allowlist
//!   entry via [`SystemRuntime::allow_operation`].
//! - Managed services are registered with a non-zero
//!   [`ResourceBudget`](alphex_kernel_core::ResourceBudget), started and
//!   stopped through `alphex-init`, and gated by per-service capabilities
//!   that must be requested and then granted.
//! - Each service owns an isolated directory in the in-memory VFS. File
//!   access is path-confined to the caller's workspace and writes are
//!   charged against the service's `storage_bytes` quota.
//! - Inter-service messages are bounded in payload size and queue depth.
//! - A bounded in-process [`ProcessTable`] models monotonic PIDs, parent
//!   links, distinct address-space tags, round-robin scheduling, zombie
//!   wait/reap with poll semantics, and bounded per-process frame accounting.
//!   Process operations are policy-gated through [`Operation::ProcessSpawn`]
//!   and friends (mapped to the Blood `spawn-task` action).
//! - Every public operation appends an immutable, sequence-numbered
//!   [`AuditRecord`] (bounded to [`MAX_AUDIT_ENTRIES`]).
//!
//! Scope: this is an in-process host-testable supervisor model, not a
//! privilege-separated OS service or a sandbox. It does not spawn OS
//! processes, does not wire into the kernel (`kernel/alphex-boot`), and its
//! policy checks protect only operations routed through [`SystemRuntime`].

pub mod audit;
pub mod error;
pub mod policy;
pub mod process;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use alphex_fs::{validate_name, FsError, NodeId, NodeKind, Vfs, MAX_FILE_BYTES, MAX_NODES, MAX_TOTAL_BYTES, ROOT_ID};
use alphex_init::{is_valid_identifier, FailureReport, ServiceManager, ServiceName, ServiceSpec};
use alphex_kernel_core::{Capability, CapabilitySet, ResourceBudget};
use alphex_policy::PolicySet;

pub use audit::{AuditOutcome, AuditRecord, MAX_AUDIT_ENTRIES};
pub use error::{Operation, SystemError};
pub use process::{
    ExitStatus, Process, ProcessEvent, ProcessEventKind, ProcessState, ProcessTable,
    MAX_FRAMES_PER_PROCESS, MAX_PROCESSES, MAX_PROCESS_EVENTS, MAX_PROCESS_NAME_BYTES,
    MAX_TOTAL_FRAMES,
};

use policy::capability_name;

/// Maximum IPC payload size in bytes.
pub const MAX_IPC_PAYLOAD_BYTES: usize = 64 * 1024;
/// Maximum number of queued messages per receiver inbox.
pub const MAX_IPC_QUEUE: usize = 64;
/// Maximum number of capability entries reported by a single bounded query.
///
/// The kernel capability enum currently has eight members, so a query report
/// is fixed-size regardless of how many requests a service has made.
pub const MAX_CAPABILITY_QUERY_ENTRIES: usize = 8;

/// Maximum byte length of an audit target or actor label.
const MAX_LABEL_BYTES: usize = 128;

/// A single inter-service message.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IpcMessage {
    /// Sending service.
    pub from: String,
    /// Receiving service.
    pub to: String,
    /// Message payload (at most [`MAX_IPC_PAYLOAD_BYTES`] bytes).
    pub payload: Vec<u8>,
}

/// Validated sender or recipient identifier for typed IPC endpoints.
///
/// Construction enforces the same bounded identifier rules as service names
/// (`[A-Za-z0-9][A-Za-z0-9._-]*`, at most 64 bytes), so malformed endpoints
/// are rejected before any policy check or queue access.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct IpcEndpoint(String);

impl IpcEndpoint {
    /// Validates `name` and wraps it as an endpoint.
    pub fn new(name: &str) -> Result<Self, SystemError> {
        if valid_actor_name(name) {
            Ok(Self(name.to_string()))
        } else {
            Err(SystemError::InvalidIpcEndpoint(bounded_label(name)))
        }
    }

    /// Returns the validated endpoint name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IpcEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Bounded receipt returned by [`SystemRuntime::ipc_try_send`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IpcSendReceipt {
    /// Validated sender.
    pub from: String,
    /// Validated recipient.
    pub to: String,
    /// Payload size in bytes (at most [`MAX_IPC_PAYLOAD_BYTES`]).
    pub bytes: usize,
    /// Recipient queue depth after this message was accepted (at most [`MAX_IPC_QUEUE`]).
    pub queued: usize,
}

/// Bounded capability view returned by [`SystemRuntime::query_capabilities`].
///
/// Both sets are fixed-size bit sets over the eight kernel capabilities, so
/// the report cannot grow with request history or duplicate pending entries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapabilitySummary {
    /// Bounded service label queried.
    pub service: String,
    /// Capabilities currently granted to the service.
    pub granted: CapabilitySet,
    /// Capabilities requested but not yet granted.
    pub pending: CapabilitySet,
}

impl CapabilitySummary {
    /// Returns true if `capability` is currently granted.
    pub fn is_granted(&self, capability: Capability) -> bool {
        self.granted.contains(capability)
    }

    /// Returns true if `capability` is pending (requested, not granted).
    pub fn is_pending(&self, capability: Capability) -> bool {
        self.pending.contains(capability)
    }

    /// Stable names of granted capabilities in declaration order.
    pub fn granted_names(&self) -> Vec<&'static str> {
        all_capabilities()
            .into_iter()
            .filter(|capability| self.granted.contains(*capability))
            .map(capability_name)
            .collect()
    }

    /// Stable names of pending capabilities in declaration order.
    pub fn pending_names(&self) -> Vec<&'static str> {
        all_capabilities()
            .into_iter()
            .filter(|capability| self.pending.contains(*capability))
            .map(capability_name)
            .collect()
    }
}

/// Policy-gated system runtime supervisor.
#[derive(Clone, Debug)]
pub struct SystemRuntime {
    policy: PolicySet,
    allowed_operations: BTreeMap<String, BTreeSet<Operation>>,
    services: ServiceManager,
    vfs: Vfs,
    workspaces: BTreeMap<String, NodeId>,
    budgets: BTreeMap<String, ResourceBudget>,
    granted: BTreeMap<String, CapabilitySet>,
    pending_capabilities: Vec<(String, Capability)>,
    ipc: BTreeMap<String, VecDeque<IpcMessage>>,
    processes: ProcessTable,
    audit: audit::AuditLog,
}

impl Default for SystemRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemRuntime {
    /// Creates a runtime with an empty deny-by-default policy.
    pub fn new() -> Self {
        Self::with_policy(PolicySet::new())
    }

    /// Creates a runtime using `policy` as its Blood policy set.
    pub fn with_policy(policy: PolicySet) -> Self {
        Self {
            policy,
            allowed_operations: BTreeMap::new(),
            services: ServiceManager::new(),
            vfs: Vfs::new(),
            workspaces: BTreeMap::new(),
            budgets: BTreeMap::new(),
            granted: BTreeMap::new(),
            pending_capabilities: Vec::new(),
            ipc: BTreeMap::new(),
            processes: ProcessTable::new(),
            audit: audit::AuditLog::new(),
        }
    }

    /// Creates a runtime from Blood domain policy source.
    ///
    /// Parse failures are returned as [`SystemError::PolicyParse`].
    pub fn from_blood_source(source: &str) -> Result<Self, SystemError> {
        let policy =
            alphex_policy::from_blood_domain_source(source).map_err(SystemError::PolicyParse)?;
        Ok(Self::with_policy(policy))
    }

    /// Adds `operation` to the explicit runtime allowlist for `actor`.
    ///
    /// This is the only way to permit IPC send/receive, since Blood kernel
    /// policy has no IPC action. Operations that map to a Blood action still
    /// require the corresponding policy grant.
    pub fn allow_operation(&mut self, actor: impl Into<String>, operation: Operation) -> &mut Self {
        self.allowed_operations
            .entry(actor.into())
            .or_default()
            .insert(operation);
        self
    }

    /// Replaces the runtime policy set and returns the previous one.
    pub fn replace_policy(&mut self, policy: PolicySet) -> PolicySet {
        std::mem::replace(&mut self.policy, policy)
    }

    /// Returns the current policy set.
    pub fn policy(&self) -> &PolicySet {
        &self.policy
    }

    // --- Policy and audit helpers -----------------------------------------

    fn authorize(&self, actor: &str, operation: Operation) -> Result<(), SystemError> {
        if let Some(action) = policy::operation_action(operation) {
            if self.policy.is_action_allowed(actor, action) {
                return Ok(());
            }
            return Err(SystemError::PolicyDenied {
                actor: actor.to_string(),
                operation,
                reason: format!(
                    "action '{}' is not allowed for service '{actor}'",
                    action.as_str()
                ),
            });
        }
        if self
            .allowed_operations
            .get(actor)
            .is_some_and(|set| set.contains(&operation))
        {
            return Ok(());
        }
        Err(SystemError::PolicyDenied {
            actor: actor.to_string(),
            operation,
            reason: format!("operation '{operation}' is not allowlisted for '{actor}'"),
        })
    }

    fn finish<T>(
        &mut self,
        actor: &str,
        action: &'static str,
        target: &str,
        result: Result<T, SystemError>,
    ) -> Result<T, SystemError> {
        let (outcome, code) = match &result {
            Ok(_) => (AuditOutcome::Allowed, "ok"),
            Err(error) => (audit_outcome(error), error.code()),
        };
        self.audit.record(
            &bounded_label(actor),
            action,
            &bounded_label(target),
            outcome,
            code,
        );
        result
    }

    /// Returns the retained audit records in sequence order.
    pub fn audit_entries(&self) -> Vec<AuditRecord> {
        self.audit.entries().cloned().collect()
    }

    /// Returns the most recent audit record, if any.
    pub fn last_audit(&self) -> Option<AuditRecord> {
        self.audit.last().cloned()
    }

    /// Returns how many oldest audit records were dropped because the
    /// [`MAX_AUDIT_ENTRIES`] bound was reached.
    pub fn audit_dropped(&self) -> u64 {
        self.audit.dropped()
    }

    // --- Service lifecycle -------------------------------------------------

    /// Registers a managed service with a non-zero resource budget.
    ///
    /// Requires [`Operation::ServiceRegister`] authorization. A workspace
    /// directory named after the service is created in the VFS.
    pub fn register_service(
        &mut self,
        actor: &str,
        spec: ServiceSpec,
        budget: ResourceBudget,
    ) -> Result<(), SystemError> {
        let target = bounded_label(&spec.name);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::ServiceRegister)?;
            if !budget.is_nonzero() {
                return Err(SystemError::InvalidBudget(
                    "memory_bytes, cpu_millis, and storage_bytes must all be non-zero"
                        .to_string(),
                ));
            }
            ServiceName::new(&spec.name)
                .map_err(|_| SystemError::InvalidServiceName(spec.name.clone()))?;
            if self.services.is_registered(&spec.name) {
                return Err(SystemError::Init(alphex_init::InitError::DuplicateService(
                    spec.name.clone(),
                )));
            }
            if self.vfs.node_count() >= MAX_NODES {
                return Err(SystemError::Fs(FsError::TooManyNodes));
            }
            let name = spec.name.clone();
            self.services.add_service(spec)?;
            let root = self.vfs.mkdir(ROOT_ID, &name)?;
            self.workspaces.insert(name.clone(), root);
            self.budgets.insert(name.clone(), budget);
            self.granted.entry(name.clone()).or_default();
            self.ipc.entry(name).or_default();
            Ok(())
        })();
        self.finish(actor, "service.register", &target, result)
    }

    /// Returns true if a service with `name` is registered.
    pub fn is_registered(&self, name: &str) -> bool {
        self.services.is_registered(name)
    }

    /// Returns the current lifecycle state of `name`.
    pub fn service_state(&self, name: &str) -> Result<alphex_init::ServiceState, SystemError> {
        self.services.state(name).map_err(SystemError::Init)
    }

    /// Returns the configured budget of `name`.
    pub fn service_budget(&self, name: &str) -> Result<ResourceBudget, SystemError> {
        self.budgets
            .get(name)
            .copied()
            .ok_or_else(|| SystemError::UnknownService(name.to_string()))
    }

    fn granted_names(&self, service: &str) -> Vec<String> {
        let set = self.granted.get(service).copied().unwrap_or_default();
        all_capabilities()
            .into_iter()
            .filter(|capability| set.contains(*capability))
            .map(|capability| capability_name(capability).to_string())
            .collect()
    }

    /// Validates the capability requirements of every service that starting
    /// `name` would start, each against that service's own runtime-granted
    /// capabilities, and returns the union of those grants for the underlying
    /// `alphex-init` start call.
    ///
    /// `alphex-init` passes one grant slice down the dependency chain, so
    /// without this check a dependent's grants could authorize a dependency
    /// (or a dependency's grants could fail to authorize itself).
    fn start_closure_grants(&self, name: &str) -> Result<Vec<String>, SystemError> {
        let mut union = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut visiting = Vec::new();
        self.collect_start_grants(name, &mut visiting, &mut visited, &mut union)?;
        Ok(union.into_iter().collect())
    }

    fn collect_start_grants(
        &self,
        name: &str,
        visiting: &mut Vec<String>,
        visited: &mut BTreeSet<String>,
        union: &mut BTreeSet<String>,
    ) -> Result<(), SystemError> {
        if visited.contains(name) {
            return Ok(());
        }
        if visiting.iter().any(|active| active == name) {
            return Err(SystemError::Init(
                alphex_init::InitError::DependencyCycle(name.to_string()),
            ));
        }
        let spec = self.services.spec(name).map_err(SystemError::Init)?;
        if self.services.state(name).map_err(SystemError::Init)?
            == alphex_init::ServiceState::Running
        {
            // Already-running services are not re-gated by `alphex-init` on
            // start; they are simply reused and their dependencies untouched.
            visited.insert(name.to_string());
            return Ok(());
        }
        let own = self.granted_names(name);
        for required in &spec.required_capabilities {
            if !own.iter().any(|granted| granted == required) {
                return Err(SystemError::Init(
                    alphex_init::InitError::CapabilityDenied {
                        service: name.to_string(),
                        capability: required.clone(),
                    },
                ));
            }
        }
        union.extend(own);
        visiting.push(name.to_string());
        for dependency in &spec.dependencies {
            if !self.services.is_registered(dependency) {
                return Err(SystemError::Init(
                    alphex_init::InitError::MissingDependency {
                        service: name.to_string(),
                        dependency: dependency.clone(),
                    },
                ));
            }
            self.collect_start_grants(dependency, visiting, visited, union)?;
        }
        visiting.pop();
        visited.insert(name.to_string());
        Ok(())
    }

    /// Starts `name` and its dependencies after checking the capability
    /// requirements of each started service against runtime-granted
    /// capabilities. Each service is gated only by its own grants.
    pub fn start_service(&mut self, actor: &str, name: &str) -> Result<(), SystemError> {
        let target = bounded_label(name);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::ServiceStart)?;
            if !self.services.is_registered(name) {
                return Err(SystemError::UnknownService(name.to_string()));
            }
            let granted = self.start_closure_grants(name)?;
            self.services.start(name, &granted)?;
            Ok(())
        })();
        self.finish(actor, "service.start", &target, result)
    }

    /// Stops a running service; running dependents block the stop.
    pub fn stop_service(&mut self, actor: &str, name: &str) -> Result<(), SystemError> {
        let target = bounded_label(name);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::ServiceStop)?;
            if !self.services.is_registered(name) {
                return Err(SystemError::UnknownService(name.to_string()));
            }
            self.services.stop(name)?;
            Ok(())
        })();
        self.finish(actor, "service.stop", &target, result)
    }

    /// Stops and restarts a running service.
    pub fn restart_service(&mut self, actor: &str, name: &str) -> Result<(), SystemError> {
        let target = bounded_label(name);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::ServiceRestart)?;
            if !self.services.is_registered(name) {
                return Err(SystemError::UnknownService(name.to_string()));
            }
            let state = self.services.state(name)?;
            if state != alphex_init::ServiceState::Running {
                return Err(SystemError::ServiceNotRunning(name.to_string()));
            }
            self.services.stop(name)?;
            let granted = self.start_closure_grants(name)?;
            self.services.start(name, &granted)?;
            Ok(())
        })();
        self.finish(actor, "service.restart", &target, result)
    }

    /// Records an abnormal exit for `name` and returns its restart policy
    /// decision.
    ///
    /// A service may report its own failure; any other actor needs
    /// `manage-services` policy permission.
    pub fn report_failure(
        &mut self,
        actor: &str,
        name: &str,
    ) -> Result<FailureReport, SystemError> {
        let target = bounded_label(name);
        let result = (|| -> Result<FailureReport, SystemError> {
            if actor != name {
                self.authorize(actor, Operation::ServiceRestart)?;
            }
            if !self.services.is_registered(name) {
                return Err(SystemError::UnknownService(name.to_string()));
            }
            let report = self.services.mark_failed(name)?;
            Ok(report)
        })();
        self.finish(actor, "service.fail", &target, result)
    }

    // --- Capabilities ------------------------------------------------------

    /// Records that `actor` requests `capability` for itself.
    pub fn request_capability(
        &mut self,
        actor: &str,
        capability: Capability,
    ) -> Result<(), SystemError> {
        let target = capability_name(capability);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::CapabilityRequest)?;
            if !self.services.is_registered(actor) {
                return Err(SystemError::UnknownService(actor.to_string()));
            }
            let already = self
                .granted
                .get(actor)
                .copied()
                .unwrap_or_default()
                .contains(capability);
            if !already
                && !self
                    .pending_capabilities
                    .iter()
                    .any(|(service, pending)| service == actor && *pending == capability)
            {
                self.pending_capabilities
                    .push((actor.to_string(), capability));
            }
            Ok(())
        })();
        self.finish(actor, "capability.request", target, result)
    }

    /// Grants a previously requested capability to `service`.
    ///
    /// A service actor may only grant a capability it already holds itself;
    /// attempting to grant a right it lacks returns
    /// [`SystemError::PrivilegeEscalation`] without consuming the pending
    /// request. Non-service controller actors (not registered) are governed
    /// solely by the `manage-services` policy action.
    pub fn grant_capability(
        &mut self,
        actor: &str,
        service: &str,
        capability: Capability,
    ) -> Result<(), SystemError> {
        let target = capability_name(capability);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::CapabilityGrant)?;
            if self.services.is_registered(actor) {
                let held = self.granted.get(actor).copied().unwrap_or_default();
                if !held.contains(capability) {
                    return Err(SystemError::PrivilegeEscalation {
                        actor: actor.to_string(),
                        service: service.to_string(),
                        capability,
                    });
                }
            }
            if !self.services.is_registered(service) {
                return Err(SystemError::UnknownService(service.to_string()));
            }
            let position = self
                .pending_capabilities
                .iter()
                .position(|(pending_service, pending_cap)| {
                    pending_service == service && *pending_cap == capability
                });
            let Some(position) = position else {
                return Err(SystemError::CapabilityNotRequested {
                    service: service.to_string(),
                    capability,
                });
            };
            self.pending_capabilities.remove(position);
            let current = self.granted.get(service).copied().unwrap_or_default();
            self.granted.insert(service.to_string(), current.with(capability));
            Ok(())
        })();
        self.finish(actor, "capability.grant", target, result)
    }

    /// Revokes a granted capability from `service` (idempotent).
    ///
    /// Revocation does not stop a running service; the capability set is
    /// re-checked on the next start.
    pub fn revoke_capability(
        &mut self,
        actor: &str,
        service: &str,
        capability: Capability,
    ) -> Result<(), SystemError> {
        let target = capability_name(capability);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::CapabilityRevoke)?;
            if !self.services.is_registered(service) {
                return Err(SystemError::UnknownService(service.to_string()));
            }
            let current = self.granted.get(service).copied().unwrap_or_default();
            self.granted
                .insert(service.to_string(), current.without(capability));
            self.pending_capabilities.retain(|(pending_service, pending_cap)| {
                !(pending_service == service && *pending_cap == capability)
            });
            Ok(())
        })();
        self.finish(actor, "capability.revoke", target, result)
    }

    /// Returns the capability set currently granted to `service`.
    ///
    /// This legacy read-only accessor is not policy-gated or audited;
    /// policy-gated queries should use [`SystemRuntime::query_capabilities`].
    pub fn capability_set(&self, service: &str) -> Result<CapabilitySet, SystemError> {
        if !self.services.is_registered(service) {
            return Err(SystemError::UnknownService(service.to_string()));
        }
        Ok(self.granted.get(service).copied().unwrap_or_default())
    }

    /// Policy-gated, audited capability query for `service`.
    ///
    /// Requires [`Operation::CapabilityQuery`] (`manage-services`). The
    /// authorization check runs before target existence is inspected, so an
    /// unauthorized actor cannot use this query to probe for registered
    /// services. The returned [`CapabilitySummary`] is bounded to the eight
    /// kernel capabilities.
    pub fn query_capabilities(
        &mut self,
        actor: &str,
        service: &str,
    ) -> Result<CapabilitySummary, SystemError> {
        let target = bounded_label(service);
        let result = (|| -> Result<CapabilitySummary, SystemError> {
            self.authorize(actor, Operation::CapabilityQuery)?;
            if !self.services.is_registered(service) {
                return Err(SystemError::UnknownService(service.to_string()));
            }
            let granted = self.granted.get(service).copied().unwrap_or_default();
            let mut pending = CapabilitySet::empty();
            for (pending_service, capability) in &self.pending_capabilities {
                if pending_service == service && !granted.contains(*capability) {
                    pending = pending.with(*capability);
                }
            }
            Ok(CapabilitySummary {
                service: target.clone(),
                granted,
                pending,
            })
        })();
        self.finish(actor, "capability.query", &target, result)
    }

    // --- Workspace filesystem ---------------------------------------------

    fn workspace_root(&self, actor: &str) -> Result<NodeId, SystemError> {
        self.workspaces
            .get(actor)
            .copied()
            .ok_or_else(|| SystemError::UnknownService(actor.to_string()))
    }

    /// Creates a directory at a relative path in the caller's workspace.
    ///
    /// The parent directory must already exist.
    pub fn fs_mkdir(&mut self, actor: &str, path: &str) -> Result<NodeId, SystemError> {
        let target = bounded_label(path);
        let result = (|| -> Result<NodeId, SystemError> {
            self.authorize(actor, Operation::FsWrite)?;
            let root = self.workspace_root(actor)?;
            let parts = split_relative(path)?;
            let parent = resolve_parent(&self.vfs, root, &parts)?;
            let name = parts[parts.len() - 1];
            if self.vfs.lookup(parent, name).is_some() {
                return Err(SystemError::Fs(FsError::AlreadyExists));
            }
            Ok(self.vfs.mkdir(parent, name)?)
        })();
        self.finish(actor, "fs.mkdir", &target, result)
    }

    /// Creates an empty file at a relative path in the caller's workspace.
    pub fn fs_create_file(&mut self, actor: &str, path: &str) -> Result<NodeId, SystemError> {
        let target = bounded_label(path);
        let result = (|| -> Result<NodeId, SystemError> {
            self.authorize(actor, Operation::FsWrite)?;
            let root = self.workspace_root(actor)?;
            let parts = split_relative(path)?;
            let parent = resolve_parent(&self.vfs, root, &parts)?;
            let name = parts[parts.len() - 1];
            if self.vfs.lookup(parent, name).is_some() {
                return Err(SystemError::Fs(FsError::AlreadyExists));
            }
            Ok(self.vfs.create_file(parent, name)?)
        })();
        self.finish(actor, "fs.write", &target, result)
    }

    /// Creates or replaces a file with `data` in the caller's workspace.
    ///
    /// The write is rejected with [`SystemError::QuotaExceeded`] if the
    /// service's `storage_bytes` budget or the VFS-wide byte quota would be
    /// exceeded. On any error the previous file contents are preserved.
    pub fn fs_write_file(
        &mut self,
        actor: &str,
        path: &str,
        data: &[u8],
    ) -> Result<(), SystemError> {
        let target = bounded_label(path);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::FsWrite)?;
            let root = self.workspace_root(actor)?;
            let parts = split_relative(path)?;
            let parent = resolve_parent(&self.vfs, root, &parts)?;
            let name = parts[parts.len() - 1];
            let existing = self.vfs.lookup(parent, name);
            let old_len = match existing {
                Some(id) => {
                    if self.vfs.kind(id) != Some(NodeKind::File) {
                        return Err(SystemError::Fs(FsError::IsDirectory));
                    }
                    self.vfs.read_file(id)?.len() as u64
                }
                None => 0,
            };
            if data.len() > MAX_FILE_BYTES {
                return Err(SystemError::Fs(FsError::QuotaExceeded));
            }
            let usage = workspace_usage(&self.vfs, root)?;
            let projected = usage
                .checked_sub(old_len)
                .and_then(|rest| rest.checked_add(data.len() as u64))
                .ok_or_else(|| SystemError::InvalidArgument("workspace size overflow".to_string()))?;
            let quota = self
                .budgets
                .get(actor)
                .map(|budget| budget.storage_bytes)
                .unwrap_or(0);
            if projected > quota {
                return Err(SystemError::QuotaExceeded {
                    service: actor.to_string(),
                    requested: projected,
                    quota,
                });
            }
            let global_projected = (self.vfs.total_bytes() as u64)
                .checked_sub(old_len)
                .and_then(|rest| rest.checked_add(data.len() as u64))
                .ok_or(SystemError::Fs(FsError::QuotaExceeded))?;
            if global_projected > MAX_TOTAL_BYTES as u64 {
                return Err(SystemError::Fs(FsError::QuotaExceeded));
            }
            if let Some(id) = existing {
                self.vfs.remove(id)?;
            }
            let file = self.vfs.create_file(parent, name)?;
            self.vfs.write_file(file, 0, data)?;
            Ok(())
        })();
        self.finish(actor, "fs.write", &target, result)
    }

    /// Reads a file from the caller's workspace.
    pub fn fs_read_file(&mut self, actor: &str, path: &str) -> Result<Vec<u8>, SystemError> {
        let target = bounded_label(path);
        let result = (|| -> Result<Vec<u8>, SystemError> {
            self.authorize(actor, Operation::FsRead)?;
            let root = self.workspace_root(actor)?;
            let parts = split_relative(path)?;
            let id = resolve_node(&self.vfs, root, &parts)?;
            Ok(self.vfs.read_file(id)?.to_vec())
        })();
        self.finish(actor, "fs.read", &target, result)
    }

    /// Deletes a file or empty directory from the caller's workspace.
    pub fn fs_delete(&mut self, actor: &str, path: &str) -> Result<(), SystemError> {
        let target = bounded_label(path);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::FsDelete)?;
            let root = self.workspace_root(actor)?;
            let parts = split_relative(path)?;
            let id = resolve_node(&self.vfs, root, &parts)?;
            self.vfs.remove(id)?;
            Ok(())
        })();
        self.finish(actor, "fs.delete", &target, result)
    }

    /// Sum of file bytes currently stored in `actor`'s workspace.
    pub fn workspace_bytes(&self, actor: &str) -> Result<u64, SystemError> {
        let root = self.workspace_root(actor)?;
        workspace_usage(&self.vfs, root)
    }

    // --- IPC ---------------------------------------------------------------

    fn require_running_service(&self, name: &str) -> Result<(), SystemError> {
        match self.services.state(name) {
            Ok(alphex_init::ServiceState::Running) => Ok(()),
            Ok(_) => Err(SystemError::ServiceNotRunning(name.to_string())),
            Err(_) => Err(SystemError::UnknownService(name.to_string())),
        }
    }

    /// Sends a payload from `actor` to a registered receiver.
    ///
    /// Requires `Operation::IpcSend` authorization (runtime allowlist).
    pub fn ipc_send(
        &mut self,
        actor: &str,
        to: &str,
        payload: &[u8],
    ) -> Result<(), SystemError> {
        let target = bounded_label(to);
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::IpcSend)?;
            if !self.services.is_registered(actor) {
                return Err(SystemError::UnknownService(actor.to_string()));
            }
            if !self.services.is_registered(to) {
                return Err(SystemError::UnknownService(to.to_string()));
            }
            if payload.len() > MAX_IPC_PAYLOAD_BYTES {
                return Err(SystemError::IpcPayloadTooLarge {
                    bytes: payload.len(),
                    limit: MAX_IPC_PAYLOAD_BYTES,
                });
            }
            let queue = self
                .ipc
                .get_mut(to)
                .ok_or_else(|| SystemError::UnknownService(to.to_string()))?;
            if queue.len() >= MAX_IPC_QUEUE {
                return Err(SystemError::IpcQueueFull {
                    service: to.to_string(),
                });
            }
            queue.push_back(IpcMessage {
                from: actor.to_string(),
                to: to.to_string(),
                payload: payload.to_vec(),
            });
            Ok(())
        })();
        self.finish(actor, "ipc.send", &target, result)
    }

    /// Receives the oldest queued message for `actor`.
    pub fn ipc_receive(&mut self, actor: &str) -> Result<IpcMessage, SystemError> {
        let target = bounded_label(actor);
        let result = (|| -> Result<IpcMessage, SystemError> {
            self.authorize(actor, Operation::IpcReceive)?;
            if !self.services.is_registered(actor) {
                return Err(SystemError::UnknownService(actor.to_string()));
            }
            let queue = self
                .ipc
                .get_mut(actor)
                .ok_or_else(|| SystemError::UnknownService(actor.to_string()))?;
            queue.pop_front().ok_or_else(|| SystemError::IpcQueueEmpty {
                service: actor.to_string(),
            })
        })();
        self.finish(actor, "ipc.receive", &target, result)
    }

    /// Number of queued messages waiting for `actor`.
    pub fn ipc_pending(&self, actor: &str) -> Result<usize, SystemError> {
        if !self.services.is_registered(actor) {
            return Err(SystemError::UnknownService(actor.to_string()));
        }
        Ok(self.ipc.get(actor).map_or(0, VecDeque::len))
    }

    /// Typed non-blocking IPC send between two live service endpoints.
    ///
    /// Differences from the legacy [`SystemRuntime::ipc_send`]:
    /// - endpoints are pre-validated [`IpcEndpoint`] values;
    /// - both sender and recipient must be registered and `Running`
    ///   (`UnknownService` / `ServiceNotRunning`);
    /// - authorization (`Operation::IpcSend`) is checked before either
    ///   endpoint or the recipient's existence/state is inspected, so an
    ///   unallowlisted actor learns nothing about the target;
    /// - payload size (`MAX_IPC_PAYLOAD_BYTES`) and queue depth
    ///   (`MAX_IPC_QUEUE`) remain enforced, and the accepted message returns
    ///   a bounded [`IpcSendReceipt`].
    ///
    /// Audited as `ipc.send`.
    pub fn ipc_try_send(
        &mut self,
        from: &IpcEndpoint,
        to: &IpcEndpoint,
        payload: &[u8],
    ) -> Result<IpcSendReceipt, SystemError> {
        let actor = from.as_str();
        let target = bounded_label(to.as_str());
        let result = (|| -> Result<IpcSendReceipt, SystemError> {
            self.authorize(actor, Operation::IpcSend)?;
            self.require_running_service(actor)?;
            if payload.len() > MAX_IPC_PAYLOAD_BYTES {
                return Err(SystemError::IpcPayloadTooLarge {
                    bytes: payload.len(),
                    limit: MAX_IPC_PAYLOAD_BYTES,
                });
            }
            let recipient = to.as_str();
            self.require_running_service(recipient)?;
            let queue = self
                .ipc
                .get_mut(recipient)
                .ok_or_else(|| SystemError::UnknownService(recipient.to_string()))?;
            if queue.len() >= MAX_IPC_QUEUE {
                return Err(SystemError::IpcQueueFull {
                    service: recipient.to_string(),
                });
            }
            queue.push_back(IpcMessage {
                from: actor.to_string(),
                to: recipient.to_string(),
                payload: payload.to_vec(),
            });
            Ok(IpcSendReceipt {
                from: actor.to_string(),
                to: recipient.to_string(),
                bytes: payload.len(),
                queued: queue.len(),
            })
        })();
        self.finish(actor, "ipc.send", &target, result)
    }

    /// Non-blocking poll/receive for a live service endpoint.
    ///
    /// Returns `Ok(None)` when the inbox is empty instead of a blocking-style
    /// `IpcQueueEmpty` error. Requires `Operation::IpcReceive` allowlisting
    /// (checked before registration/state) and a `Running` service. Audited
    /// as `ipc.try-recv`.
    pub fn ipc_try_recv(
        &mut self,
        endpoint: &IpcEndpoint,
    ) -> Result<Option<IpcMessage>, SystemError> {
        let actor = endpoint.as_str();
        let result = (|| -> Result<Option<IpcMessage>, SystemError> {
            self.authorize(actor, Operation::IpcReceive)?;
            self.require_running_service(actor)?;
            let queue = self
                .ipc
                .get_mut(actor)
                .ok_or_else(|| SystemError::UnknownService(actor.to_string()))?;
            Ok(queue.pop_front())
        })();
        self.finish(actor, "ipc.try-recv", actor, result)
    }

    /// Polls the current bounded queue depth of a live service endpoint.
    ///
    /// Requires `Operation::IpcReceive` allowlisting and a `Running` service.
    /// Returns at most [`MAX_IPC_QUEUE`]. Audited as `ipc.poll`.
    pub fn ipc_poll_depth(&mut self, endpoint: &IpcEndpoint) -> Result<usize, SystemError> {
        let actor = endpoint.as_str();
        let result = (|| -> Result<usize, SystemError> {
            self.authorize(actor, Operation::IpcReceive)?;
            self.require_running_service(actor)?;
            let queue = self
                .ipc
                .get(actor)
                .ok_or_else(|| SystemError::UnknownService(actor.to_string()))?;
            Ok(queue.len())
        })();
        self.finish(actor, "ipc.poll", actor, result)
    }

    // --- Process table and scheduler --------------------------------------

    /// Returns the in-process process table.
    ///
    /// Process operations are modelled only in this crate; they are not
    /// linked to `alphex-init` services or kernel tasks.
    pub fn process_table(&self) -> &ProcessTable {
        &self.processes
    }

    /// Returns a process-table entry by PID, if retained.
    pub fn process(&self, pid: u32) -> Option<&Process> {
        self.processes.process(pid)
    }

    /// Spawns a `Ready` process after checking `Operation::ProcessSpawn`
    /// against the Blood `spawn-task` policy action for `actor`.
    ///
    /// A parentless spawn is audited as `process.spawn`; a spawn with a
    /// validated `Some(parent)` is audited as `process.spawn-child`.
    pub fn spawn_process(
        &mut self,
        actor: &str,
        parent: Option<u32>,
        name: &str,
    ) -> Result<u32, SystemError> {
        let target = bounded_label(name);
        let action = if parent.is_some() {
            "process.spawn-child"
        } else {
            "process.spawn"
        };
        let result = (|| -> Result<u32, SystemError> {
            self.authorize(actor, Operation::ProcessSpawn)?;
            self.processes.spawn(parent, name)
        })();
        self.finish(actor, action, &target, result)
    }

    /// Schedules the next `Ready` process round-robin after checking
    /// `Operation::ProcessSchedule`.
    pub fn schedule_process(&mut self, actor: &str) -> Result<Option<u32>, SystemError> {
        let result = (|| -> Result<Option<u32>, SystemError> {
            self.authorize(actor, Operation::ProcessSchedule)?;
            Ok(self.processes.schedule_next())
        })();
        self.finish(actor, "process.schedule", "scheduler", result)
    }

    /// Yields the running process and schedules the next `Ready` one after
    /// checking `Operation::ProcessSchedule`.
    pub fn yield_process(&mut self, actor: &str) -> Result<Option<u32>, SystemError> {
        let result = (|| -> Result<Option<u32>, SystemError> {
            self.authorize(actor, Operation::ProcessSchedule)?;
            Ok(self.processes.yield_now())
        })();
        self.finish(actor, "process.yield", "scheduler", result)
    }

    /// Exits the currently running process with `code` after checking
    /// `Operation::ProcessExit`.
    pub fn exit_process(&mut self, actor: &str, code: i32) -> Result<(), SystemError> {
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::ProcessExit)?;
            self.processes.exit(code)
        })();
        self.finish(actor, "process.exit", "current", result)
    }

    /// Exits a specific process by PID after checking `Operation::ProcessExit`.
    pub fn exit_process_pid(
        &mut self,
        actor: &str,
        pid: u32,
        code: i32,
    ) -> Result<(), SystemError> {
        let target = pid.to_string();
        let result = (|| -> Result<(), SystemError> {
            self.authorize(actor, Operation::ProcessExit)?;
            self.processes.exit_pid(pid, code)
        })();
        self.finish(actor, "process.exit", &target, result)
    }

    /// Waits for and reaps an exited process after checking
    /// `Operation::ProcessWait`. Returns `None` when `pid` is not exited or
    /// was already reaped.
    pub fn wait_process(
        &mut self,
        actor: &str,
        pid: u32,
    ) -> Result<Option<ExitStatus>, SystemError> {
        let target = pid.to_string();
        let result = (|| -> Result<Option<ExitStatus>, SystemError> {
            self.authorize(actor, Operation::ProcessWait)?;
            Ok(self.processes.wait(pid))
        })();
        self.finish(actor, "process.wait", &target, result)
    }

    /// Strict parent-validated wait/reap after checking
    /// `Operation::ProcessWait`.
    ///
    /// `target == 0` reaps the lowest-PID exited direct child of `parent`;
    /// `target != 0` requires that child to belong to `parent`. Live children,
    /// non-children, PID 0, and unknown PIDs fail closed (see
    /// [`ProcessTable::wait_child_status`]). Audited as `process.reap`.
    pub fn wait_child_process(
        &mut self,
        actor: &str,
        parent: u32,
        target: u32,
        poll_only: bool,
    ) -> Result<Option<ExitStatus>, SystemError> {
        let target_label = if target == 0 {
            "any".to_string()
        } else {
            target.to_string()
        };
        let result = (|| -> Result<Option<ExitStatus>, SystemError> {
            self.authorize(actor, Operation::ProcessWait)?;
            self.processes.wait_child_status(parent, target, poll_only)
        })();
        self.finish(actor, "process.reap", &target_label, result)
    }

    /// Allocates frames to a live process after checking
    /// `Operation::ProcessMap`. Audited as `process.map`.
    pub fn map_process_frames(
        &mut self,
        actor: &str,
        pid: u32,
        count: u32,
    ) -> Result<u32, SystemError> {
        let target = pid.to_string();
        let result = (|| -> Result<u32, SystemError> {
            self.authorize(actor, Operation::ProcessMap)?;
            self.processes.allocate_frames(pid, count)
        })();
        self.finish(actor, "process.map", &target, result)
    }

    /// Reclaims a process's allocated frames after checking
    /// `Operation::ProcessReclaim`. Returns the number of frames reclaimed;
    /// reclaiming an already-reaped process is an idempotent `Ok(0)`.
    /// Audited as `process.reclaim`.
    pub fn reclaim_process_frames(
        &mut self,
        actor: &str,
        pid: u32,
    ) -> Result<u32, SystemError> {
        let target = pid.to_string();
        let result = (|| -> Result<u32, SystemError> {
            self.authorize(actor, Operation::ProcessReclaim)?;
            if pid == 0 {
                return Err(SystemError::InvalidPid(0));
            }
            Ok(self.processes.reclaim_frames(pid))
        })();
        self.finish(actor, "process.reclaim", &target, result)
    }
}

fn all_capabilities() -> [Capability; 8] {
    [
        Capability::ReadTelemetry,
        Capability::SpawnTask,
        Capability::ReadStorage,
        Capability::WriteStorage,
        Capability::Network,
        Capability::Accelerator,
        Capability::ManageServices,
        Capability::UpdateSystem,
    ]
}

fn audit_outcome(error: &SystemError) -> AuditOutcome {
    match error {
        SystemError::PolicyDenied { .. }
        | SystemError::CapabilityDenied { .. }
        | SystemError::CapabilityNotRequested { .. }
        | SystemError::PrivilegeEscalation { .. }
        | SystemError::QuotaExceeded { .. }
        | SystemError::IpcPayloadTooLarge { .. }
        | SystemError::IpcQueueFull { .. }
        | SystemError::IpcQueueEmpty { .. }
        | SystemError::ProcessTableFull { .. }
        | SystemError::FrameAllocationExceeded { .. } => AuditOutcome::Denied,
        _ => AuditOutcome::Failed,
    }
}

fn bounded_label(text: &str) -> String {
    if text.len() <= MAX_LABEL_BYTES {
        return text.to_string();
    }
    let mut end = MAX_LABEL_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn split_relative(path: &str) -> Result<Vec<&str>, SystemError> {
    if path.is_empty() || path.starts_with('/') {
        return Err(SystemError::InvalidArgument(
            "workspace path must be a non-empty relative path".to_string(),
        ));
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        validate_name(part).map_err(SystemError::Fs)?;
        parts.push(part);
    }
    Ok(parts)
}

fn resolve_parent(vfs: &Vfs, root: NodeId, parts: &[&str]) -> Result<NodeId, SystemError> {
    let mut current = root;
    for part in &parts[..parts.len() - 1] {
        let next = vfs
            .lookup(current, part)
            .ok_or(SystemError::Fs(FsError::NotFound))?;
        if vfs.kind(next) != Some(NodeKind::Directory) {
            return Err(SystemError::Fs(FsError::NotDirectory));
        }
        current = next;
    }
    Ok(current)
}

fn resolve_node(vfs: &Vfs, root: NodeId, parts: &[&str]) -> Result<NodeId, SystemError> {
    let parent = resolve_parent(vfs, root, parts)?;
    vfs.lookup(parent, parts[parts.len() - 1])
        .ok_or(SystemError::Fs(FsError::NotFound))
}

fn workspace_usage(vfs: &Vfs, root: NodeId) -> Result<u64, SystemError> {
    let mut total = 0u64;
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        for (name, kind) in vfs.list(node)? {
            let child = vfs
                .lookup(node, &name)
                .ok_or(SystemError::Fs(FsError::NotFound))?;
            match kind {
                NodeKind::Directory => stack.push(child),
                NodeKind::File => {
                    let len = vfs.read_file(child)?.len() as u64;
                    total = total
                        .checked_add(len)
                        .ok_or_else(|| SystemError::InvalidArgument("workspace size overflow".to_string()))?;
                }
            }
        }
    }
    Ok(total)
}

/// Returns true if `name` is a valid service or actor identifier.
pub fn valid_actor_name(name: &str) -> bool {
    is_valid_identifier(name)
}

#[cfg(test)]
mod tests;
