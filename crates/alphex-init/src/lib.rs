//! Host-testable init and service-manager core for Alphex OS.
//!
//! This crate is dependency-free and models the service supervision logic the
//! Alphex init system needs: registration, capability gates, dependency
//! ordering, lifecycle transitions, failure handling and restart policy.
//!
//! The implementation is deliberately synchronous and single-threaded so it can
//! be exercised on any host without a real init environment. All collections are
//! bounded and no public API panics on adversarial input.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::fmt;
use std::str::FromStr;

/// Maximum number of services that can be registered at once.
pub const MAX_SERVICES: usize = 64;
/// Maximum length in bytes of a service or capability identifier.
pub const MAX_NAME_LEN: usize = 64;
/// Maximum number of dependencies a single service may declare.
pub const MAX_DEPENDENCIES: usize = 64;
/// Maximum number of capabilities a single service may require.
pub const MAX_CAPABILITIES: usize = 64;

/// Returns `true` when `raw` is a safe, bounded identifier.
///
/// Rules:
/// - non-empty and at most [`MAX_NAME_LEN`] bytes;
/// - first byte is ASCII alphanumeric (rejects leading `-` or `.`);
/// - remaining bytes are ASCII alphanumeric, `.`, `_` or `-`.
///
/// The same rule is applied to service names and capability names.
pub fn is_valid_identifier(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_NAME_LEN {
        return false;
    }
    let Some(first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Produces a bounded, allocation-safe label for error messages.
fn bounded_label(raw: &str) -> String {
    raw.chars().take(MAX_NAME_LEN).collect()
}

/// A validated service (or capability) name.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ServiceName(String);

impl ServiceName {
    /// Validates `raw` and wraps it as a [`ServiceName`].
    pub fn new(raw: &str) -> Result<Self, InitError> {
        if is_valid_identifier(raw) {
            Ok(Self(raw.to_string()))
        } else {
            Err(InitError::InvalidName(bounded_label(raw)))
        }
    }

    /// Returns the validated name as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServiceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ServiceName {
    type Err = InitError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for ServiceName {
    type Error = InitError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl AsRef<str> for ServiceName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Restart policy applied when a running service fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum RestartPolicy {
    /// Never restart the service automatically.
    Never,
    /// Restart only after a failure, not after a clean stop.
    OnFailure,
    /// Restart after any exit.
    Always,
}

impl RestartPolicy {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::OnFailure => "on-failure",
            Self::Always => "always",
        }
    }

    /// Whether the policy calls for a restart after a failure.
    pub const fn restarts_on_failure(self) -> bool {
        !matches!(self, Self::Never)
    }

    /// Whether the policy calls for a restart after a clean stop.
    pub const fn restarts_on_clean_exit(self) -> bool {
        matches!(self, Self::Always)
    }
}

impl fmt::Display for RestartPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lifecycle state of a managed service.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum ServiceState {
    /// Registered but not running.
    Stopped,
    /// Start requested; dependencies and capabilities are being resolved.
    Starting,
    /// Running normally.
    Running,
    /// Stop requested; waiting for teardown.
    Stopping,
    /// Exited abnormally.
    Failed,
}

impl ServiceState {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for ServiceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Declarative description of a managed service.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceSpec {
    /// Service identifier; validated when registered.
    pub name: String,
    /// Names of services that must be running first.
    pub dependencies: Vec<String>,
    /// Policy applied when the service fails.
    pub restart: RestartPolicy,
    /// Capabilities that must be granted before the service may start.
    pub required_capabilities: Vec<String>,
}

impl ServiceSpec {
    /// Creates a minimal spec: no dependencies, no capabilities, `Never` restart.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            dependencies: Vec::new(),
            restart: RestartPolicy::Never,
            required_capabilities: Vec::new(),
        }
    }

    /// Sets the restart policy.
    pub fn with_restart(mut self, restart: RestartPolicy) -> Self {
        self.restart = restart;
        self
    }

    /// Appends a single dependency.
    pub fn with_dependency(mut self, dependency: impl Into<String>) -> Self {
        self.dependencies.push(dependency.into());
        self
    }

    /// Replaces the dependency list.
    pub fn with_dependencies<I, S>(mut self, dependencies: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.dependencies = dependencies.into_iter().map(Into::into).collect();
        self
    }

    /// Appends a single required capability.
    pub fn with_capability(mut self, capability: impl Into<String>) -> Self {
        self.required_capabilities.push(capability.into());
        self
    }

    /// Replaces the required-capability list.
    pub fn with_capabilities<I, S>(mut self, capabilities: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.required_capabilities = capabilities.into_iter().map(Into::into).collect();
        self
    }
}

/// Errors returned by [`ServiceManager`] and [`ServiceName`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InitError {
    /// No service is registered under the given name.
    UnknownService(String),
    /// A service with the same name is already registered.
    DuplicateService(String),
    /// Adding or starting the service would introduce or traverse a cycle.
    DependencyCycle(String),
    /// A service depends on a name that is not registered.
    MissingDependency {
        /// Service that declares the dependency.
        service: String,
        /// Dependency name that is not registered.
        dependency: String,
    },
    /// Start requested for a service that is already starting.
    AlreadyRunning(String),
    /// Stop or failure transition requested for a service that is not running.
    NotRunning(String),
    /// Service or capability identifier failed validation.
    InvalidName(String),
    /// A required capability was not present in the granted set.
    CapabilityDenied {
        /// Service whose requirement was denied.
        service: String,
        /// First denied capability in declaration order.
        capability: String,
    },
    /// The fixed service-table capacity has been reached.
    TooManyServices(usize),
    /// A stop was refused because running services depend on the target.
    HasRunningDependents {
        /// Service that was being stopped.
        service: String,
        /// Sorted list of running or starting dependents.
        dependents: Vec<String>,
    },
    /// The service declares more dependencies than [`MAX_DEPENDENCIES`].
    TooManyDependencies(String),
    /// The service requires more capabilities than [`MAX_CAPABILITIES`].
    TooManyCapabilities(String),
}

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownService(name) => write!(f, "unknown service: '{name}'"),
            Self::DuplicateService(name) => write!(f, "duplicate service: '{name}'"),
            Self::DependencyCycle(detail) => {
                write!(f, "dependency cycle detected involving: {detail}")
            }
            Self::MissingDependency {
                service,
                dependency,
            } => write!(
                f,
                "service '{service}' depends on missing service '{dependency}'"
            ),
            Self::AlreadyRunning(name) => {
                write!(f, "service is already running or starting: '{name}'")
            }
            Self::NotRunning(name) => write!(f, "service is not running: '{name}'"),
            Self::InvalidName(label) => {
                write!(f, "invalid service or capability name: '{label}'")
            }
            Self::CapabilityDenied {
                service,
                capability,
            } => write!(
                f,
                "service '{service}' denied required capability '{capability}'"
            ),
            Self::TooManyServices(limit) => {
                write!(f, "service limit reached (max {limit} services)")
            }
            Self::HasRunningDependents {
                service,
                dependents,
            } => write!(
                f,
                "cannot stop service '{service}': running dependents: {}",
                dependents.join(", ")
            ),
            Self::TooManyDependencies(name) => {
                write!(
                    f,
                    "service '{name}' declares too many dependencies (max {MAX_DEPENDENCIES})"
                )
            }
            Self::TooManyCapabilities(name) => {
                write!(
                    f,
                    "service '{name}' requires too many capabilities (max {MAX_CAPABILITIES})"
                )
            }
        }
    }
}

impl std::error::Error for InitError {}

/// Outcome of a failure transition reported by [`ServiceManager::mark_failed`].
///
/// When `restart_eligible` is `true`, the caller is expected to invoke
/// [`ServiceManager::start`] with the granted capabilities to restart the
/// service; the manager never restarts services behind the caller's back.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FailureReport {
    /// Service that failed.
    pub service: String,
    /// Restart policy attached to the service.
    pub policy: RestartPolicy,
    /// Whether the policy calls for a restart after this failure.
    pub restart_eligible: bool,
    /// State after the failure transition (always [`ServiceState::Failed`]).
    pub state: ServiceState,
}

#[derive(Clone, Debug)]
struct ServiceEntry {
    spec: ServiceSpec,
    state: ServiceState,
}

/// Bounded, deterministic service manager with dependency and capability gates.
#[derive(Clone, Debug, Default)]
pub struct ServiceManager {
    services: BTreeMap<String, ServiceEntry>,
}

impl ServiceManager {
    /// Creates an empty manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of registered services.
    pub fn len(&self) -> usize {
        self.services.len()
    }

    /// Returns `true` when no services are registered.
    pub fn is_empty(&self) -> bool {
        self.services.is_empty()
    }

    /// Returns `true` when a valid name is registered.
    pub fn is_registered(&self, name: &str) -> bool {
        self.services.contains_key(name)
    }

    /// Iterates over registered specs in ascending name order.
    pub fn specs(&self) -> impl Iterator<Item = &ServiceSpec> {
        self.services.values().map(|entry| &entry.spec)
    }

    fn lookup(&self, name: &str) -> Result<&ServiceEntry, InitError> {
        let key = ServiceName::new(name)?;
        self.services
            .get(key.as_str())
            .ok_or_else(|| InitError::UnknownService(key.as_str().to_string()))
    }

    /// Registers a service after validating its name, dependencies, capabilities
    /// and bounds. Forward references to not-yet-registered dependencies are
    /// allowed; missing dependencies are reported by [`Self::start`] and
    /// [`Self::start_order`].
    ///
    /// Dependencies and capabilities are deduplicated and stored in sorted
    /// order. The table is never mutated when an error is returned.
    pub fn add_service(&mut self, spec: ServiceSpec) -> Result<(), InitError> {
        let key = ServiceName::new(&spec.name)?;
        let name = key.as_str();

        if self.services.contains_key(name) {
            return Err(InitError::DuplicateService(name.to_string()));
        }
        if self.services.len() >= MAX_SERVICES {
            return Err(InitError::TooManyServices(MAX_SERVICES));
        }
        if spec.dependencies.len() > MAX_DEPENDENCIES {
            return Err(InitError::TooManyDependencies(name.to_string()));
        }
        if spec.required_capabilities.len() > MAX_CAPABILITIES {
            return Err(InitError::TooManyCapabilities(name.to_string()));
        }

        let mut dependencies = BTreeSet::new();
        for raw in &spec.dependencies {
            let dependency = ServiceName::new(raw)?;
            if dependency.as_str() == name {
                return Err(InitError::DependencyCycle(name.to_string()));
            }
            dependencies.insert(dependency.as_str().to_string());
        }

        let mut capabilities = BTreeSet::new();
        for raw in &spec.required_capabilities {
            let capability = ServiceName::new(raw)?;
            capabilities.insert(capability.as_str().to_string());
        }

        // The existing graph is kept acyclic, so adding `name` closes a cycle
        // exactly when one of its dependencies can already reach `name`.
        for dependency in &dependencies {
            if self.reaches(dependency, name) {
                return Err(InitError::DependencyCycle(name.to_string()));
            }
        }

        let normalized = ServiceSpec {
            name: name.to_string(),
            dependencies: dependencies.into_iter().collect(),
            restart: spec.restart,
            required_capabilities: capabilities.into_iter().collect(),
        };
        self.services.insert(
            name.to_string(),
            ServiceEntry {
                spec: normalized,
                state: ServiceState::Stopped,
            },
        );
        Ok(())
    }

    /// Returns the normalized spec for a registered service.
    pub fn spec(&self, name: &str) -> Result<&ServiceSpec, InitError> {
        Ok(&self.lookup(name)?.spec)
    }

    /// Returns the current state of a registered service.
    pub fn state(&self, name: &str) -> Result<ServiceState, InitError> {
        Ok(self.lookup(name)?.state)
    }

    /// Returns all direct dependents of `name` in ascending name order.
    pub fn dependents_of(&self, name: &str) -> Result<Vec<String>, InitError> {
        let key = ServiceName::new(name)?;
        let name = key.as_str();
        if !self.services.contains_key(name) {
            return Err(InitError::UnknownService(name.to_string()));
        }
        Ok(self.direct_dependents(name).collect())
    }

    fn direct_dependents<'a>(&'a self, name: &'a str) -> impl Iterator<Item = String> + 'a {
        self.services
            .iter()
            .filter(move |(_, entry)| {
                entry
                    .spec
                    .dependencies
                    .iter()
                    .any(|dependency| dependency == name)
            })
            .map(|(dependent, _)| dependent.clone())
    }

    /// Returns `true` if `target` is reachable by following dependency edges
    /// from `from` through currently registered services.
    fn reaches(&self, from: &str, target: &str) -> bool {
        let mut stack: Vec<&str> = Vec::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        stack.push(from);

        while let Some(current) = stack.pop() {
            if current == target {
                return true;
            }
            if !seen.insert(current) {
                continue;
            }
            if seen.len() >= MAX_SERVICES {
                break;
            }
            if let Some(entry) = self.services.get(current) {
                for dependency in &entry.spec.dependencies {
                    if !seen.contains(dependency.as_str()) {
                        stack.push(dependency.as_str());
                    }
                }
            }
        }
        false
    }

    /// Starts a service after starting all transitive dependencies in
    /// deterministic order.
    ///
    /// - Starting a service that is already [`ServiceState::Running`] is
    ///   idempotent and returns `Ok(())`.
    /// - The target's required capabilities are checked before any dependency is
    ///   started; dependencies are then checked against the same granted set.
    /// - Missing dependencies return [`InitError::MissingDependency`].
    /// - If a dependency fails to start, the target is restored to its previous
    ///   state; dependencies that already started remain running.
    pub fn start(&mut self, name: &str, granted_capabilities: &[String]) -> Result<(), InitError> {
        let key = ServiceName::new(name)?;
        let mut visiting: Vec<String> = Vec::new();
        self.start_inner(key.as_str(), granted_capabilities, &mut visiting)
    }

    fn start_inner(
        &mut self,
        name: &str,
        granted: &[String],
        visiting: &mut Vec<String>,
    ) -> Result<(), InitError> {
        if visiting.iter().any(|active| active == name) {
            return Err(InitError::DependencyCycle(name.to_string()));
        }

        let (state, dependencies, required_capabilities) = {
            let entry = self
                .services
                .get(name)
                .ok_or_else(|| InitError::UnknownService(name.to_string()))?;
            (
                entry.state,
                entry.spec.dependencies.clone(),
                entry.spec.required_capabilities.clone(),
            )
        };

        match state {
            ServiceState::Running => return Ok(()),
            ServiceState::Starting | ServiceState::Stopping => {
                return Err(InitError::AlreadyRunning(name.to_string()));
            }
            ServiceState::Stopped | ServiceState::Failed => {}
        }

        for capability in &required_capabilities {
            if !granted.iter().any(|granted_cap| granted_cap == capability) {
                return Err(InitError::CapabilityDenied {
                    service: name.to_string(),
                    capability: capability.clone(),
                });
            }
        }

        if visiting.len() >= MAX_SERVICES {
            return Err(InitError::DependencyCycle(name.to_string()));
        }
        visiting.push(name.to_string());
        if let Some(entry) = self.services.get_mut(name) {
            entry.state = ServiceState::Starting;
        }

        for dependency in &dependencies {
            let outcome = if self.services.contains_key(dependency.as_str()) {
                self.start_inner(dependency, granted, visiting)
            } else {
                Err(InitError::MissingDependency {
                    service: name.to_string(),
                    dependency: dependency.clone(),
                })
            };
            if let Err(error) = outcome {
                if let Some(entry) = self.services.get_mut(name) {
                    entry.state = state;
                }
                visiting.pop();
                return Err(error);
            }
        }

        visiting.pop();
        if let Some(entry) = self.services.get_mut(name) {
            entry.state = ServiceState::Running;
        }
        Ok(())
    }

    /// Stops a running service.
    ///
    /// Refuses with [`InitError::HasRunningDependents`] when any registered
    /// service that directly depends on `name` is [`ServiceState::Running`] or
    /// [`ServiceState::Starting`]. Failed dependents do not block a stop.
    pub fn stop(&mut self, name: &str) -> Result<(), InitError> {
        let key = ServiceName::new(name)?;
        let name = key.as_str();

        let state = self.state(name)?;
        if state != ServiceState::Running {
            return Err(InitError::NotRunning(name.to_string()));
        }

        let dependents: Vec<String> = self
            .services
            .iter()
            .filter(|(_, entry)| {
                matches!(
                    entry.state,
                    ServiceState::Running | ServiceState::Starting
                ) && entry
                    .spec
                    .dependencies
                    .iter()
                    .any(|dependency| dependency == name)
            })
            .map(|(dependent, _)| dependent.clone())
            .collect();
        if !dependents.is_empty() {
            return Err(InitError::HasRunningDependents {
                service: name.to_string(),
                dependents,
            });
        }

        if let Some(entry) = self.services.get_mut(name) {
            entry.state = ServiceState::Stopping;
        }
        if let Some(entry) = self.services.get_mut(name) {
            entry.state = ServiceState::Stopped;
        }
        Ok(())
    }

    /// Records an abnormal exit for a running service and applies its restart
    /// policy.
    ///
    /// The service transitions to [`ServiceState::Failed`]. The returned
    /// [`FailureReport`] tells the caller whether the policy requires a restart;
    /// restarting is then an explicit [`Self::start`] call with granted
    /// capabilities. Failed services are allowed to start again.
    pub fn mark_failed(&mut self, name: &str) -> Result<FailureReport, InitError> {
        let key = ServiceName::new(name)?;
        let name = key.as_str();

        let state = self.state(name)?;
        if state != ServiceState::Running {
            return Err(InitError::NotRunning(name.to_string()));
        }

        let entry = self
            .services
            .get_mut(name)
            .ok_or_else(|| InitError::UnknownService(name.to_string()))?;
        entry.state = ServiceState::Failed;
        let policy = entry.spec.restart;
        Ok(FailureReport {
            service: name.to_string(),
            policy,
            restart_eligible: policy.restarts_on_failure(),
            state: ServiceState::Failed,
        })
    }

    /// Computes a deterministic topological start order for all registered
    /// services: every dependency precedes its dependents, and services that
    /// become ready at the same time are ordered by ascending name.
    ///
    /// Returns [`InitError::MissingDependency`] for forward references whose
    /// dependency was never registered, and [`InitError::DependencyCycle`] if a
    /// cycle is present.
    pub fn start_order(&self) -> Result<Vec<String>, InitError> {
        for (name, entry) in &self.services {
            for dependency in &entry.spec.dependencies {
                if !self.services.contains_key(dependency.as_str()) {
                    return Err(InitError::MissingDependency {
                        service: name.clone(),
                        dependency: dependency.clone(),
                    });
                }
            }
        }

        let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, entry) in &self.services {
            indegree.insert(name.as_str(), entry.spec.dependencies.len());
            for dependency in &entry.spec.dependencies {
                dependents
                    .entry(dependency.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }

        let mut ready: BinaryHeap<Reverse<&str>> = BinaryHeap::new();
        for (name, degree) in &indegree {
            if *degree == 0 {
                ready.push(Reverse(*name));
            }
        }

        let mut order: Vec<String> = Vec::with_capacity(self.services.len());
        while let Some(Reverse(name)) = ready.pop() {
            order.push(name.to_string());
            if let Some(list) = dependents.get(name) {
                for dependent in list {
                    if let Some(degree) = indegree.get_mut(dependent) {
                        *degree = degree.saturating_sub(1);
                        if *degree == 0 {
                            ready.push(Reverse(*dependent));
                        }
                    }
                }
            }
        }

        if order.len() != self.services.len() {
            let remaining: Vec<&str> = indegree
                .iter()
                .filter(|(_, degree)| **degree > 0)
                .map(|(name, _)| *name)
                .collect();
            return Err(InitError::DependencyCycle(remaining.join(", ")));
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| (*item).to_string()).collect()
    }

    fn string_list(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn service_name_validation_accepts_safe_and_rejects_unsafe() {
        for valid in ["db", "net-http", "a.b_c", "0", &"a".repeat(MAX_NAME_LEN)] {
            let parsed = ServiceName::new(valid);
            assert!(parsed.is_ok(), "expected valid: {valid:?}");
            assert_eq!(parsed.map(|n| n.as_str().to_string()), Ok(valid.to_string()));
        }

        let too_long = "a".repeat(MAX_NAME_LEN + 1);
        let invalid = [
            "",
            " ",
            "has space",
            "-leading",
            ".dot",
            "a/b",
            "../etc",
            "semi;colon",
            "nul\0byte",
            "колонка",
            "with:colon",
            too_long.as_str(),
        ];
        for bad in invalid {
            assert_eq!(
                ServiceName::new(bad),
                Err(InitError::InvalidName(bounded_label(bad))),
                "expected invalid: {bad:?}"
            );
        }
    }

    #[test]
    fn add_service_rejects_duplicate() {
        let mut manager = ServiceManager::new();
        assert_eq!(manager.add_service(ServiceSpec::new("db")), Ok(()));
        assert_eq!(
            manager.add_service(ServiceSpec::new("db")),
            Err(InitError::DuplicateService("db".to_string()))
        );
        assert_eq!(manager.len(), 1);
    }

    #[test]
    fn add_service_rejects_self_dependency_and_direct_cycle() {
        let mut manager = ServiceManager::new();
        assert_eq!(
            manager.add_service(ServiceSpec::new("self").with_dependency("self")),
            Err(InitError::DependencyCycle("self".to_string()))
        );
        assert!(manager.is_empty());

        assert_eq!(
            manager.add_service(ServiceSpec::new("a").with_dependency("b")),
            Ok(())
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("b").with_dependency("a")),
            Err(InitError::DependencyCycle("b".to_string()))
        );
        assert!(!manager.is_registered("b"));
        assert_eq!(manager.len(), 1);
    }

    #[test]
    fn add_service_rejects_indirect_cycle_and_keeps_graph_acyclic() {
        let mut manager = ServiceManager::new();
        assert_eq!(
            manager.add_service(ServiceSpec::new("a").with_dependency("b")),
            Ok(())
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("b").with_dependency("c")),
            Ok(())
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("c").with_dependency("a")),
            Err(InitError::DependencyCycle("c".to_string()))
        );
        assert!(!manager.is_registered("c"));

        // The rejected service can still be registered without closing the cycle.
        assert_eq!(manager.add_service(ServiceSpec::new("c")), Ok(()));
        assert_eq!(
            manager.start_order(),
            Ok(string_list(&["c", "b", "a"]))
        );
    }

    #[test]
    fn add_service_rejects_invalid_names_in_spec() {
        let mut manager = ServiceManager::new();
        assert_eq!(
            manager.add_service(ServiceSpec::new("")),
            Err(InitError::InvalidName(String::new()))
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("bad name")),
            Err(InitError::InvalidName("bad name".to_string()))
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("app").with_dependency("bad/dep")),
            Err(InitError::InvalidName("bad/dep".to_string()))
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("app").with_capability("net:admin")),
            Err(InitError::InvalidName("net:admin".to_string()))
        );
        assert!(manager.is_empty());
    }

    #[test]
    fn add_service_rejects_too_many_dependencies_and_capabilities() {
        let mut manager = ServiceManager::new();

        // Raw list length is rejected before deduplication.
        let deps = vec!["dep".to_string(); MAX_DEPENDENCIES + 1];
        assert_eq!(
            manager.add_service(ServiceSpec::new("deps").with_dependencies(deps)),
            Err(InitError::TooManyDependencies("deps".to_string()))
        );

        let many_caps = vec!["cap".to_string(); MAX_CAPABILITIES + 1];
        assert_eq!(
            manager.add_service(ServiceSpec::new("caps").with_capabilities(many_caps)),
            Err(InitError::TooManyCapabilities("caps".to_string()))
        );
        assert!(manager.is_empty());

        // Duplicate entries within the limit are deduplicated.
        assert_eq!(
            manager.add_service(
                ServiceSpec::new("ok").with_dependencies(["a", "a", "a"])
            ),
            Ok(())
        );
        let stored = manager.spec("ok").map(|s| s.dependencies.clone());
        assert_eq!(stored, Ok(string_list(&["a"])));
    }

    #[test]
    fn start_rejects_missing_dependency_and_unknown_service() {
        let mut manager = ServiceManager::new();
        assert_eq!(
            manager.add_service(ServiceSpec::new("app").with_dependency("db")),
            Ok(())
        );
        assert_eq!(
            manager.start("app", &[]),
            Err(InitError::MissingDependency {
                service: "app".to_string(),
                dependency: "db".to_string(),
            })
        );
        assert_eq!(manager.state("app"), Ok(ServiceState::Stopped));
        assert_eq!(
            manager.start_order(),
            Err(InitError::MissingDependency {
                service: "app".to_string(),
                dependency: "db".to_string(),
            })
        );
        assert_eq!(
            manager.start("ghost", &[]),
            Err(InitError::UnknownService("ghost".to_string()))
        );
        assert_eq!(
            manager.start("bad name", &[]),
            Err(InitError::InvalidName("bad name".to_string()))
        );

        // Registering the dependency afterwards makes the same service startable.
        assert_eq!(manager.add_service(ServiceSpec::new("db")), Ok(()));
        assert_eq!(manager.start("app", &[]), Ok(()));
        assert_eq!(manager.state("db"), Ok(ServiceState::Running));
        assert_eq!(manager.state("app"), Ok(ServiceState::Running));
    }

    #[test]
    fn start_enforces_capabilities() {
        let mut manager = ServiceManager::new();
        assert_eq!(
            manager.add_service(ServiceSpec::new("net").with_capability("net.client")),
            Ok(())
        );
        assert_eq!(
            manager.start("net", &[]),
            Err(InitError::CapabilityDenied {
                service: "net".to_string(),
                capability: "net.client".to_string(),
            })
        );
        // Exact matching only: similar-looking grants do not satisfy the requirement.
        assert_eq!(
            manager.start("net", &caps(&["net.clientX", "net", "client"])),
            Err(InitError::CapabilityDenied {
                service: "net".to_string(),
                capability: "net.client".to_string(),
            })
        );
        assert_eq!(manager.state("net"), Ok(ServiceState::Stopped));

        assert_eq!(manager.start("net", &caps(&["net.client"])), Ok(()));
        assert_eq!(manager.state("net"), Ok(ServiceState::Running));

        // Extra grants are ignored.
        let mut other = ServiceManager::new();
        assert_eq!(
            other.add_service(ServiceSpec::new("net").with_capability("net.client")),
            Ok(())
        );
        assert_eq!(
            other.start("net", &caps(&["alpha", "net.client", "zeta"])),
            Ok(())
        );
    }

    #[test]
    fn capability_denied_on_dependency_prevents_dependent_start() {
        let mut manager = ServiceManager::new();
        assert_eq!(
            manager.add_service(ServiceSpec::new("vault").with_capability("key.read")),
            Ok(())
        );
        assert_eq!(
            manager.add_service(
                ServiceSpec::new("app").with_dependencies(["vault"])
            ),
            Ok(())
        );

        assert_eq!(
            manager.start("app", &caps(&["unrelated"])),
            Err(InitError::CapabilityDenied {
                service: "vault".to_string(),
                capability: "key.read".to_string(),
            })
        );
        // Target is restored to its previous state; the denied dependency never started.
        assert_eq!(manager.state("app"), Ok(ServiceState::Stopped));
        assert_eq!(manager.state("vault"), Ok(ServiceState::Stopped));

        assert_eq!(manager.start("app", &caps(&["key.read"])), Ok(()));
        assert_eq!(manager.state("vault"), Ok(ServiceState::Running));
        assert_eq!(manager.state("app"), Ok(ServiceState::Running));
    }

    #[test]
    fn start_orders_dependencies_before_dependents() {
        let mut manager = ServiceManager::new();
        // Forward references: dependents may be added before their dependencies.
        assert_eq!(
            manager.add_service(
                ServiceSpec::new("app").with_dependencies(["db", "cache"])
            ),
            Ok(())
        );
        assert_eq!(
            manager.add_service(
                ServiceSpec::new("db").with_dependency("storage")
            ),
            Ok(())
        );
        assert_eq!(
            manager.add_service(
                ServiceSpec::new("cache").with_dependency("storage")
            ),
            Ok(())
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("storage")),
            Ok(())
        );

        assert_eq!(
            manager.start_order(),
            Ok(string_list(&["storage", "cache", "db", "app"]))
        );
        assert_eq!(manager.start("app", &[]), Ok(()));
        for name in ["storage", "cache", "db", "app"] {
            assert_eq!(manager.state(name), Ok(ServiceState::Running), "{name}");
        }
        assert_eq!(manager.len(), 4);
        let _ = caps(&[]);
    }

    #[test]
    fn start_is_idempotent() {
        let mut manager = ServiceManager::new();
        assert_eq!(manager.add_service(ServiceSpec::new("db")), Ok(()));
        assert_eq!(manager.start("db", &[]), Ok(()));
        let first = manager.state("db");
        assert_eq!(manager.start("db", &[]), Ok(()));
        assert_eq!(manager.start("db", &[]), Ok(()));
        assert_eq!(first, Ok(ServiceState::Running));
        assert_eq!(manager.state("db"), Ok(ServiceState::Running));
        assert_eq!(manager.len(), 1);

        // Idempotent start also holds for a service that required a capability.
        let mut guarded = ServiceManager::new();
        assert_eq!(
            guarded.add_service(ServiceSpec::new("net").with_capability("net.client")),
            Ok(())
        );
        assert_eq!(guarded.start("net", &caps(&["net.client"])), Ok(()));
        assert_eq!(guarded.start("net", &[]), Ok(()));
        assert_eq!(guarded.state("net"), Ok(ServiceState::Running));
    }

    #[test]
    fn start_order_is_deterministic_and_topological() {
        fn build(order: &[&str]) -> Result<Vec<String>, InitError> {
            let mut manager = ServiceManager::new();
            for name in order {
                let spec = match *name {
                    "web" => ServiceSpec::new("web").with_dependency("api"),
                    "api" => ServiceSpec::new("api").with_dependencies(["db", "cache"]),
                    "db" | "cache" => ServiceSpec::new(*name).with_dependency("base"),
                    _ => ServiceSpec::new(*name),
                };
                manager.add_service(spec)?;
            }
            manager.start_order()
        }

        let expected = string_list(&["base", "cache", "db", "api", "metrics", "web"]);
        let forward = build(&["web", "api", "db", "cache", "base", "metrics"]);
        let backward = build(&["metrics", "base", "cache", "db", "api", "web"]);
        let shuffled = build(&["db", "web", "base", "api", "metrics", "cache"]);
        assert_eq!(forward, Ok(expected.clone()));
        assert_eq!(backward, Ok(expected.clone()));
        assert_eq!(shuffled, Ok(expected.clone()));

        // Every dependency appears before its dependents.
        let position = |name: &str| {
            expected
                .iter()
                .position(|item| item == name)
                .unwrap_or(usize::MAX)
        };
        assert!(position("base") < position("cache"));
        assert!(position("base") < position("db"));
        assert!(position("cache") < position("api"));
        assert!(position("db") < position("api"));
        assert!(position("api") < position("web"));
    }

    #[test]
    fn stop_refuses_while_dependents_are_running() {
        let mut manager = ServiceManager::new();
        assert_eq!(manager.add_service(ServiceSpec::new("db")), Ok(()));
        assert_eq!(
            manager.add_service(ServiceSpec::new("api").with_dependency("db")),
            Ok(())
        );
        assert_eq!(
            manager.add_service(ServiceSpec::new("web").with_dependency("api")),
            Ok(())
        );
        assert_eq!(manager.add_service(ServiceSpec::new("worker").with_dependency("db")), Ok(()));
        assert_eq!(manager.start("db", &[]), Ok(()));
        assert_eq!(manager.dependents_of("db"), Ok(string_list(&["api", "worker"])));

        assert_eq!(manager.start("api", &[]), Ok(()));
        assert_eq!(
            manager.stop("db"),
            Err(InitError::HasRunningDependents {
                service: "db".to_string(),
                dependents: string_list(&["api"]),
            })
        );
        assert_eq!(manager.state("db"), Ok(ServiceState::Running));

        // web depends on api, so api cannot stop while web is running either.
        assert_eq!(manager.start("web", &[]), Ok(()));
        assert_eq!(manager.state("web"), Ok(ServiceState::Running));
        assert_eq!(
            manager.stop("api"),
            Err(InitError::HasRunningDependents {
                service: "api".to_string(),
                dependents: string_list(&["web"]),
            })
        );

        assert_eq!(manager.stop("web"), Ok(()));
        assert_eq!(manager.stop("api"), Ok(()));
        assert_eq!(manager.stop("db"), Ok(()));
        for name in ["db", "api", "web", "worker"] {
            assert_eq!(manager.state(name), Ok(ServiceState::Stopped), "{name}");
        }
    }

    #[test]
    fn failed_dependent_does_not_block_dependency_stop() {
        let mut manager = ServiceManager::new();
        assert_eq!(manager.add_service(ServiceSpec::new("db")), Ok(()));
        assert_eq!(
            manager.add_service(ServiceSpec::new("api").with_dependency("db")),
            Ok(())
        );
        assert_eq!(manager.start("api", &[]), Ok(()));

        let report = manager.mark_failed("api");
        assert_eq!(
            report.map(|r| (r.state, r.restart_eligible)),
            Ok((ServiceState::Failed, false))
        );
        assert_eq!(manager.stop("db"), Ok(()));
        assert_eq!(manager.state("db"), Ok(ServiceState::Stopped));
        assert_eq!(
            manager.stop("api"),
            Err(InitError::NotRunning("api".to_string()))
        );
    }

    #[test]
    fn stop_and_state_error_cases() {
        let mut manager = ServiceManager::new();
        assert_eq!(manager.add_service(ServiceSpec::new("db")), Ok(()));
        assert_eq!(
            manager.stop("db"),
            Err(InitError::NotRunning("db".to_string()))
        );
        assert_eq!(
            manager.state("ghost"),
            Err(InitError::UnknownService("ghost".to_string()))
        );
        assert_eq!(
            manager.state(""),
            Err(InitError::InvalidName(String::new()))
        );
        assert_eq!(
            manager.stop("ghost"),
            Err(InitError::UnknownService("ghost".to_string()))
        );
        assert_eq!(
            manager.dependents_of("ghost"),
            Err(InitError::UnknownService("ghost".to_string()))
        );
        assert_eq!(manager.start("db", &[]), Ok(()));
        assert_eq!(manager.stop("db"), Ok(()));
        assert_eq!(manager.state("db"), Ok(ServiceState::Stopped));
    }

    #[test]
    fn state_transitions_follow_lifecycle() {
        let mut manager = ServiceManager::new();
        assert_eq!(manager.add_service(ServiceSpec::new("svc")), Ok(()));

        assert_eq!(manager.state("svc"), Ok(ServiceState::Stopped));
        assert_eq!(manager.start("svc", &[]), Ok(()));
        assert_eq!(manager.state("svc"), Ok(ServiceState::Running));

        let failed = manager.mark_failed("svc");
        assert_eq!(
            failed,
            Ok(FailureReport {
                service: "svc".to_string(),
                policy: RestartPolicy::Never,
                restart_eligible: false,
                state: ServiceState::Failed,
            })
        );
        assert_eq!(manager.state("svc"), Ok(ServiceState::Failed));

        // Failed services can be started again and return to Running.
        assert_eq!(manager.start("svc", &[]), Ok(()));
        assert_eq!(manager.state("svc"), Ok(ServiceState::Running));
        assert_eq!(manager.stop("svc"), Ok(()));
        assert_eq!(manager.state("svc"), Ok(ServiceState::Stopped));

        // Distinct states are representable and labeled.
        assert_ne!(ServiceState::Starting, ServiceState::Stopping);
        assert_eq!(ServiceState::Starting.as_str(), "starting");
        assert_eq!(ServiceState::Stopping.to_string(), "stopping");
    }

    #[test]
    fn restart_policies_are_applied_on_failure() {
        let mut manager = ServiceManager::new();
        let specs = [
            ("never", RestartPolicy::Never, false),
            ("onfailure", RestartPolicy::OnFailure, true),
            ("always", RestartPolicy::Always, true),
        ];
        for (name, policy, _) in specs {
            assert_eq!(
                manager.add_service(ServiceSpec::new(name).with_restart(policy)),
                Ok(())
            );
            assert_eq!(manager.start(name, &[]), Ok(()));
        }

        for (name, policy, eligible) in specs {
            let report = manager.mark_failed(name);
            assert_eq!(
                report,
                Ok(FailureReport {
                    service: name.to_string(),
                    policy,
                    restart_eligible: eligible,
                    state: ServiceState::Failed,
                }),
                "{name}"
            );
            assert_eq!(manager.state(name), Ok(ServiceState::Failed));

            if eligible {
                // Caller-driven restart is permitted from Failed.
                assert_eq!(manager.start(name, &[]), Ok(()));
                assert_eq!(manager.state(name), Ok(ServiceState::Running));
            }
        }

        assert_eq!(RestartPolicy::Never.restarts_on_failure(), false);
        assert_eq!(RestartPolicy::OnFailure.restarts_on_failure(), true);
        assert_eq!(RestartPolicy::Always.restarts_on_failure(), true);
        assert_eq!(RestartPolicy::Never.restarts_on_clean_exit(), false);
        assert_eq!(RestartPolicy::OnFailure.restarts_on_clean_exit(), false);
        assert_eq!(RestartPolicy::Always.restarts_on_clean_exit(), true);

        assert_eq!(
            manager.mark_failed("ghost"),
            Err(InitError::UnknownService("ghost".to_string()))
        );
        assert_eq!(
            manager.mark_failed("never"),
            Err(InitError::NotRunning("never".to_string()))
        );
    }

    #[test]
    fn max_services_limit_is_enforced() {
        let mut manager = ServiceManager::new();
        for index in 0..MAX_SERVICES {
            let name = format!("svc-{index:02}");
            assert_eq!(manager.add_service(ServiceSpec::new(name)), Ok(()));
        }
        assert_eq!(manager.len(), MAX_SERVICES);
        assert!(!manager.is_empty());

        assert_eq!(
            manager.add_service(ServiceSpec::new("svc-overflow")),
            Err(InitError::TooManyServices(MAX_SERVICES))
        );
        assert!(!manager.is_registered("svc-overflow"));
        assert_eq!(manager.len(), MAX_SERVICES);

        // Duplicate detection still wins over the capacity check.
        assert_eq!(
            manager.add_service(ServiceSpec::new("svc-00")),
            Err(InitError::DuplicateService("svc-00".to_string()))
        );

        // The table is not corrupted by the rejected insert.
        assert_eq!(manager.start("svc-63", &[]), Ok(()));
        assert_eq!(manager.state("svc-63"), Ok(ServiceState::Running));
        let order = manager.start_order();
        assert_eq!(order.as_ref().map(|v| v.len()), Ok(MAX_SERVICES));
    }

    #[test]
    fn bounded_error_labels_for_long_invalid_names() {
        let mut manager = ServiceManager::new();
        let huge = "x".repeat(4096);
        let error = manager
            .add_service(ServiceSpec::new(huge.clone()))
            .err()
            .unwrap_or(InitError::UnknownService(String::new()));
        match error {
            InitError::InvalidName(label) => {
                assert_eq!(label.chars().count(), MAX_NAME_LEN);
                assert!(label.len() <= MAX_NAME_LEN);
            }
            other => panic!("unexpected error: {other}"),
        }

        // Multi-byte input is truncated on a character boundary.
        let unicode = "é".repeat(200);
        match ServiceName::new(&unicode) {
            Err(InitError::InvalidName(label)) => {
                assert!(label.chars().count() <= MAX_NAME_LEN);
                assert!(label.len() <= MAX_NAME_LEN * 2);
            }
            other => panic!("unexpected result: {other:?}"),
        }
        assert!(manager.is_empty());
    }

    #[test]
    fn errors_render_informative_display_text() {
        let cases = [
            (
                InitError::UnknownService("db".to_string()),
                vec!["unknown", "db"],
            ),
            (
                InitError::DuplicateService("db".to_string()),
                vec!["duplicate", "db"],
            ),
            (
                InitError::DependencyCycle("a, b".to_string()),
                vec!["cycle", "a, b"],
            ),
            (
                InitError::MissingDependency {
                    service: "web".to_string(),
                    dependency: "db".to_string(),
                },
                vec!["web", "missing", "db"],
            ),
            (
                InitError::AlreadyRunning("db".to_string()),
                vec!["already", "db"],
            ),
            (
                InitError::NotRunning("db".to_string()),
                vec!["not running", "db"],
            ),
            (
                InitError::InvalidName("bad name".to_string()),
                vec!["invalid", "bad name"],
            ),
            (
                InitError::CapabilityDenied {
                    service: "net".to_string(),
                    capability: "net.raw".to_string(),
                },
                vec!["net", "net.raw", "capability"],
            ),
            (
                InitError::TooManyServices(MAX_SERVICES),
                vec!["limit", "64"],
            ),
            (
                InitError::HasRunningDependents {
                    service: "db".to_string(),
                    dependents: string_list(&["api", "web"]),
                },
                vec!["db", "api", "web"],
            ),
        ];
        for (error, needles) in cases {
            let rendered = error.to_string();
            assert!(!rendered.is_empty());
            for needle in needles {
                assert!(
                    rendered.contains(needle),
                    "expected {needle:?} in {rendered:?}"
                );
            }
        }
    }
}
