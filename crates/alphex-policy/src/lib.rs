//! Host-testable policy bridge for Alphex OS.
//!
//! `PolicySet` is a self-contained, deny-by-default policy model with no external
//! dependencies. It can be constructed programmatically or populated from Blood
//! domain policy sources (`kernel`, `crypto`, `network`, `ai`) via
//! [`from_blood_domain_source`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[allow(dead_code)]
#[path = "../../blood-lang/src/domains.rs"]
mod domains;

/// Actions that a service may be permitted to perform.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum ActionKind {
    ReadTelemetry,
    SpawnTask,
    ReadStorage,
    WriteStorage,
    Network,
    Accelerator,
    ManageServices,
    UpdateSystem,
    ModelInference,
    PeerConnect,
    CryptoSuite,
}

impl ActionKind {
    /// Stable machine-readable label used in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadTelemetry => "read-telemetry",
            Self::SpawnTask => "spawn-task",
            Self::ReadStorage => "read-storage",
            Self::WriteStorage => "write-storage",
            Self::Network => "network",
            Self::Accelerator => "accelerator",
            Self::ManageServices => "manage-services",
            Self::UpdateSystem => "update-system",
            Self::ModelInference => "model-inference",
            Self::PeerConnect => "peer-connect",
            Self::CryptoSuite => "crypto-suite",
        }
    }
}

impl fmt::Display for ActionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Resource limit kinds tracked per service.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum LimitKind {
    Memory,
    CpuMillis,
}

impl LimitKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::CpuMillis => "cpu-millis",
        }
    }
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit reason a policy evaluation denied a request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PolicyDeny {
    ActionDenied {
        service: String,
        action: ActionKind,
    },
    LimitNotConfigured {
        service: String,
        kind: LimitKind,
    },
    LimitExceeded {
        service: String,
        kind: LimitKind,
        value: u64,
        limit: u64,
    },
    PeerNotAllowed {
        peer: String,
    },
    MessageLimitNotConfigured,
    MessageTooLarge {
        bytes: u64,
        limit: u64,
    },
    PeerLimitNotConfigured,
    PeerCapacityExceeded {
        active_peers: u32,
        max_peers: u32,
    },
    CryptoSuiteNotAllowed {
        suite: String,
    },
    ModelNotAllowed {
        model: String,
    },
}

impl fmt::Display for PolicyDeny {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ActionDenied { service, action } => {
                write!(f, "action '{action}' is not allowed for service '{service}'")
            }
            Self::LimitNotConfigured { service, kind } => {
                write!(f, "no {kind} limit configured for service '{service}'")
            }
            Self::LimitExceeded {
                service,
                kind,
                value,
                limit,
            } => write!(
                f,
                "{kind} limit exceeded for service '{service}': {value} > {limit}"
            ),
            Self::PeerNotAllowed { peer } => write!(f, "peer '{peer}' is not allowed"),
            Self::MessageLimitNotConfigured => f.write_str("no max message bytes limit configured"),
            Self::MessageTooLarge { bytes, limit } => {
                write!(f, "message of {bytes} bytes exceeds limit of {limit} bytes")
            }
            Self::PeerLimitNotConfigured => f.write_str("no max peers limit configured"),
            Self::PeerCapacityExceeded {
                active_peers,
                max_peers,
            } => write!(
                f,
                "active peers {active_peers} reached max peers {max_peers}"
            ),
            Self::CryptoSuiteNotAllowed { suite } => {
                write!(f, "crypto suite '{suite}' is not allowed")
            }
            Self::ModelNotAllowed { model } => write!(f, "model '{model}' is not allowed"),
        }
    }
}

impl std::error::Error for PolicyDeny {}

/// Self-contained policy set. Every predicate denies unless explicitly allowed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PolicySet {
    actions: BTreeMap<String, BTreeSet<ActionKind>>,
    limits: BTreeMap<String, BTreeMap<LimitKind, u64>>,
    allowed_peers: BTreeSet<String>,
    allowed_crypto_suites: BTreeSet<String>,
    allowed_models: BTreeSet<String>,
    max_peers: Option<u32>,
    max_message_bytes: Option<u32>,
}

impl PolicySet {
    /// Create an empty, deny-all policy set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Grant `action` to `service`.
    pub fn allow_action(&mut self, service: impl Into<String>, action: ActionKind) -> &mut Self {
        self.actions
            .entry(service.into())
            .or_default()
            .insert(action);
        self
    }

    /// Set a resource limit for `service`.
    pub fn set_limit(
        &mut self,
        service: impl Into<String>,
        kind: LimitKind,
        value: u64,
    ) -> &mut Self {
        self.limits
            .entry(service.into())
            .or_default()
            .insert(kind, value);
        self
    }

    /// Add an allowed peer identifier.
    pub fn allow_peer(&mut self, peer: impl Into<String>) -> &mut Self {
        self.allowed_peers.insert(peer.into());
        self
    }

    /// Add an allowed crypto suite.
    pub fn allow_crypto_suite(&mut self, suite: impl Into<String>) -> &mut Self {
        self.allowed_crypto_suites.insert(suite.into());
        self
    }

    /// Add an allowed AI model identifier.
    pub fn allow_model(&mut self, model: impl Into<String>) -> &mut Self {
        self.allowed_models.insert(model.into());
        self
    }

    /// Set network limits. `None` leaves that limit unconfigured (deny-by-default).
    pub fn set_network_limits(
        &mut self,
        max_peers: Option<u32>,
        max_message_bytes: Option<u32>,
    ) -> &mut Self {
        self.max_peers = max_peers;
        self.max_message_bytes = max_message_bytes;
        self
    }

    pub fn max_peers(&self) -> Option<u32> {
        self.max_peers
    }

    pub fn max_message_bytes(&self) -> Option<u32> {
        self.max_message_bytes
    }

    /// Returns true only if `service` was explicitly granted `action`.
    pub fn is_action_allowed(&self, service: &str, action: ActionKind) -> bool {
        self.actions
            .get(service)
            .is_some_and(|actions| actions.contains(&action))
    }

    /// Returns true only if a limit is configured for `service`/`kind` and
    /// `value <= limit`. A value exactly equal to the limit is allowed.
    pub fn within_limit(&self, service: &str, kind: LimitKind, value: u64) -> bool {
        self.limits
            .get(service)
            .and_then(|limits| limits.get(&kind))
            .is_some_and(|limit| value <= *limit)
    }

    /// Check a real-world limit using explicit deny reasons.
    pub fn check_limit(
        &self,
        service: &str,
        kind: LimitKind,
        value: u64,
    ) -> Result<(), PolicyDeny> {
        let Some(limit) = self
            .limits
            .get(service)
            .and_then(|limits| limits.get(&kind))
            .copied()
        else {
            return Err(PolicyDeny::LimitNotConfigured {
                service: service.to_owned(),
                kind,
            });
        };
        if value > limit {
            return Err(PolicyDeny::LimitExceeded {
                service: service.to_owned(),
                kind,
                value,
                limit,
            });
        }
        Ok(())
    }

    pub fn is_peer_allowed(&self, peer: &str) -> bool {
        self.allowed_peers.contains(peer)
    }

    pub fn is_crypto_suite_allowed(&self, suite: &str) -> bool {
        self.allowed_crypto_suites.contains(suite)
    }

    pub fn is_model_allowed(&self, model: &str) -> bool {
        self.allowed_models.contains(model)
    }

    /// Validate a network request against the deny-by-default network policy.
    ///
    /// `active_peers` is the number of peers currently active before this peer
    /// is added; a request is denied once `active_peers >= max_peers`.
    pub fn validate_network_request(
        &self,
        peer: &str,
        message_bytes: u64,
        active_peers: u32,
    ) -> Result<(), PolicyDeny> {
        if !self.is_peer_allowed(peer) {
            return Err(PolicyDeny::PeerNotAllowed {
                peer: peer.to_owned(),
            });
        }

        let Some(max_message_bytes) = self.max_message_bytes else {
            return Err(PolicyDeny::MessageLimitNotConfigured);
        };
        if message_bytes > u64::from(max_message_bytes) {
            return Err(PolicyDeny::MessageTooLarge {
                bytes: message_bytes,
                limit: u64::from(max_message_bytes),
            });
        }

        let Some(max_peers) = self.max_peers else {
            return Err(PolicyDeny::PeerLimitNotConfigured);
        };
        if active_peers >= max_peers {
            return Err(PolicyDeny::PeerCapacityExceeded {
                active_peers,
                max_peers,
            });
        }

        Ok(())
    }
}

/// Parse a Blood domain policy source and map it into a [`PolicySet`].
///
/// Mapping:
/// - `kernel`: capability grants become allowed actions per service; resource
///   limits become per-service limits.
/// - `crypto`: allowed crypto suites.
/// - `network`: allowed peers, max peers, and max message bytes.
/// - `ai`: allowed models.
///
/// Elements not represented by `PolicySet` (devices, listen/bootstrap
/// endpoints, telemetry providers, AI action classes) are validated by the
/// parser but not retained here.
pub fn from_blood_domain_source(source: &str) -> Result<PolicySet, String> {
    let parsed = domains::parse_domain_policy(source).map_err(|err| err.to_string())?;
    let mut policy = PolicySet::new();

    match parsed.kind {
        domains::DomainKind::Kernel => {
            for grant in &parsed.capability_grants {
                let action = match grant.capability {
                    domains::CapabilityName::ReadTelemetry => ActionKind::ReadTelemetry,
                    domains::CapabilityName::SpawnTask => ActionKind::SpawnTask,
                    domains::CapabilityName::ReadStorage => ActionKind::ReadStorage,
                    domains::CapabilityName::WriteStorage => ActionKind::WriteStorage,
                    domains::CapabilityName::Network => ActionKind::Network,
                    domains::CapabilityName::Accelerator => ActionKind::Accelerator,
                    domains::CapabilityName::ManageServices => ActionKind::ManageServices,
                    domains::CapabilityName::UpdateSystem => ActionKind::UpdateSystem,
                };
                policy.allow_action(grant.service.clone(), action);
            }
            for limit in &parsed.resource_limits {
                let kind = match limit.resource.as_str() {
                    "memory" => LimitKind::Memory,
                    "cpu-millis" => LimitKind::CpuMillis,
                    other => {
                        return Err(format!("unsupported kernel limit resource: {other}"));
                    }
                };
                policy.set_limit(limit.service.clone(), kind, limit.value);
            }
        }
        domains::DomainKind::Crypto => {
            for suite in &parsed.crypto_suites {
                policy.allow_crypto_suite(suite.clone());
            }
        }
        domains::DomainKind::Network => {
            for peer in &parsed.allowed_peers {
                policy.allow_peer(peer.clone());
            }
            policy.set_network_limits(parsed.max_peers, parsed.max_message_bytes);
        }
        domains::DomainKind::Ai => {
            for model in &parsed.models {
                policy.allow_model(model.clone());
            }
        }
    }

    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KERNEL_POLICY: &str = "\
blood 1
kind kernel
system \"Alphex OS\"
capability grant alphex-init spawn-task
capability grant telemetry read-telemetry
capability grant storage read-storage
limit telemetry memory 134217728
limit telemetry cpu-millis 500
device allow serial0
";

    const CRYPTO_POLICY: &str = "\
blood 1
kind crypto
system \"Alphex OS\"
crypto allow ed25519
crypto allow x25519
";

    const NETWORK_POLICY: &str = "\
blood 1
kind network
system \"Alphex OS\"
p2p listen 0.0.0.0:7443
p2p bootstrap alphex1abc@127.0.0.1:7443
p2p allow-peer alphex1def
p2p allow-peer alphex1ghi
p2p max-peers 16
p2p max-message-bytes 1048576
";

    const AI_POLICY: &str = "\
blood 1
kind ai
system \"Alphex OS\"
model allow aari-cpu-01
model allow aari-cpu-02
telemetry provider linux-procfs
action allow advisory
";

    #[test]
    fn deny_by_default_for_everything() {
        let policy = PolicySet::new();
        for action in [
            ActionKind::ReadTelemetry,
            ActionKind::SpawnTask,
            ActionKind::ReadStorage,
            ActionKind::WriteStorage,
            ActionKind::Network,
            ActionKind::Accelerator,
            ActionKind::ManageServices,
            ActionKind::UpdateSystem,
            ActionKind::ModelInference,
            ActionKind::PeerConnect,
            ActionKind::CryptoSuite,
        ] {
            assert!(!policy.is_action_allowed("telemetry", action));
        }
        assert!(!policy.within_limit("telemetry", LimitKind::Memory, 0));
        assert!(!policy.within_limit("telemetry", LimitKind::CpuMillis, 0));
        assert!(!policy.is_peer_allowed("alphex1def"));
        assert!(!policy.is_crypto_suite_allowed("ed25519"));
        assert!(!policy.is_model_allowed("aari-cpu-01"));
        assert_eq!(
            policy.validate_network_request("alphex1def", 1, 0),
            Err(PolicyDeny::PeerNotAllowed {
                peer: "alphex1def".to_owned()
            })
        );
    }

    #[test]
    fn allow_action_is_per_service_and_per_action() {
        let mut policy = PolicySet::new();
        policy
            .allow_action("telemetry", ActionKind::ReadTelemetry)
            .allow_action("alphex-init", ActionKind::SpawnTask);

        assert!(policy.is_action_allowed("telemetry", ActionKind::ReadTelemetry));
        assert!(!policy.is_action_allowed("telemetry", ActionKind::SpawnTask));
        assert!(policy.is_action_allowed("alphex-init", ActionKind::SpawnTask));
        assert!(!policy.is_action_allowed("other", ActionKind::SpawnTask));
        assert!(!policy.is_action_allowed("unknown", ActionKind::Network));
    }

    #[test]
    fn limit_boundary_allows_equal_and_denies_above() {
        let mut policy = PolicySet::new();
        policy.set_limit("telemetry", LimitKind::Memory, 1024);

        assert!(policy.within_limit("telemetry", LimitKind::Memory, 0));
        assert!(policy.within_limit("telemetry", LimitKind::Memory, 1024));
        assert!(!policy.within_limit("telemetry", LimitKind::Memory, 1025));
        assert!(!policy.within_limit("telemetry", LimitKind::CpuMillis, 0));
        assert!(!policy.within_limit("other", LimitKind::Memory, 0));

        assert_eq!(policy.check_limit("telemetry", LimitKind::Memory, 1024), Ok(()));
        assert_eq!(
            policy.check_limit("telemetry", LimitKind::Memory, 1025),
            Err(PolicyDeny::LimitExceeded {
                service: "telemetry".to_owned(),
                kind: LimitKind::Memory,
                value: 1025,
                limit: 1024,
            })
        );
        assert_eq!(
            policy.check_limit("telemetry", LimitKind::CpuMillis, 0),
            Err(PolicyDeny::LimitNotConfigured {
                service: "telemetry".to_owned(),
                kind: LimitKind::CpuMillis,
            })
        );
    }

    #[test]
    fn peer_allowlist_is_explicit() {
        let mut policy = PolicySet::new();
        policy.allow_peer("alphex1def");

        assert!(policy.is_peer_allowed("alphex1def"));
        assert!(!policy.is_peer_allowed("alphex1abc"));
        assert!(!policy.is_peer_allowed("ALPHEX1DEF"));
    }

    #[test]
    fn network_request_message_limit_boundary() {
        let mut policy = PolicySet::new();
        policy
            .allow_peer("alphex1def")
            .set_network_limits(Some(16), Some(1024));

        assert_eq!(policy.validate_network_request("alphex1def", 1024, 0), Ok(()));
        assert_eq!(
            policy.validate_network_request("alphex1def", 1025, 0),
            Err(PolicyDeny::MessageTooLarge {
                bytes: 1025,
                limit: 1024,
            })
        );
        assert_eq!(
            policy.validate_network_request("alphex1abc", 1, 0),
            Err(PolicyDeny::PeerNotAllowed {
                peer: "alphex1abc".to_owned(),
            })
        );
    }

    #[test]
    fn network_request_active_peers_boundary() {
        let mut policy = PolicySet::new();
        policy
            .allow_peer("alphex1def")
            .set_network_limits(Some(2), Some(1024));

        assert_eq!(policy.validate_network_request("alphex1def", 10, 0), Ok(()));
        assert_eq!(policy.validate_network_request("alphex1def", 10, 1), Ok(()));
        assert_eq!(
            policy.validate_network_request("alphex1def", 10, 2),
            Err(PolicyDeny::PeerCapacityExceeded {
                active_peers: 2,
                max_peers: 2,
            })
        );
    }

    #[test]
    fn network_request_without_limits_denies_for_unset_limits() {
        let mut policy = PolicySet::new();
        policy.allow_peer("alphex1def");

        assert_eq!(
            policy.validate_network_request("alphex1def", 1, 0),
            Err(PolicyDeny::MessageLimitNotConfigured)
        );

        policy.set_network_limits(None, Some(64));
        assert_eq!(
            policy.validate_network_request("alphex1def", 1, 0),
            Err(PolicyDeny::PeerLimitNotConfigured)
        );
    }

    #[test]
    fn crypto_suite_and_model_allowlists() {
        let mut policy = PolicySet::new();
        policy
            .allow_crypto_suite("ed25519")
            .allow_crypto_suite("x25519")
            .allow_model("aari-cpu-01");

        assert!(policy.is_crypto_suite_allowed("ed25519"));
        assert!(policy.is_crypto_suite_allowed("x25519"));
        assert!(!policy.is_crypto_suite_allowed("md5"));
        assert!(policy.is_model_allowed("aari-cpu-01"));
        assert!(!policy.is_model_allowed("aari-cpu-02"));
    }

    #[test]
    fn blood_kernel_policy_maps_actions_and_limits() {
        let policy = from_blood_domain_source(KERNEL_POLICY).unwrap();

        assert!(policy.is_action_allowed("alphex-init", ActionKind::SpawnTask));
        assert!(policy.is_action_allowed("telemetry", ActionKind::ReadTelemetry));
        assert!(policy.is_action_allowed("storage", ActionKind::ReadStorage));
        assert!(!policy.is_action_allowed("telemetry", ActionKind::WriteStorage));
        assert!(!policy.is_action_allowed("storage", ActionKind::ReadTelemetry));

        assert!(policy.within_limit("telemetry", LimitKind::Memory, 134217728));
        assert!(!policy.within_limit("telemetry", LimitKind::Memory, 134217729));
        assert!(policy.within_limit("telemetry", LimitKind::CpuMillis, 500));
        assert!(!policy.within_limit("telemetry", LimitKind::CpuMillis, 501));
        assert!(!policy.within_limit("alphex-init", LimitKind::Memory, 0));
    }

    #[test]
    fn blood_crypto_policy_maps_suites() {
        let policy = from_blood_domain_source(CRYPTO_POLICY).unwrap();

        assert!(policy.is_crypto_suite_allowed("ed25519"));
        assert!(policy.is_crypto_suite_allowed("x25519"));
        assert!(!policy.is_crypto_suite_allowed("blake3"));
        assert!(!policy.is_action_allowed("telemetry", ActionKind::ReadTelemetry));
    }

    #[test]
    fn blood_network_policy_maps_peers_and_limits() {
        let policy = from_blood_domain_source(NETWORK_POLICY).unwrap();

        assert!(policy.is_peer_allowed("alphex1def"));
        assert!(policy.is_peer_allowed("alphex1ghi"));
        assert!(!policy.is_peer_allowed("alphex1abc"));
        assert!(!policy.is_peer_allowed("alphex1zzz"));
        assert_eq!(policy.max_peers(), Some(16));
        assert_eq!(policy.max_message_bytes(), Some(1048576));
        assert_eq!(
            policy.validate_network_request("alphex1def", 1048576, 0),
            Ok(())
        );
        assert_eq!(
            policy.validate_network_request("alphex1def", 1048577, 0),
            Err(PolicyDeny::MessageTooLarge {
                bytes: 1048577,
                limit: 1048576,
            })
        );
        assert_eq!(
            policy.validate_network_request("alphex1def", 1, 16),
            Err(PolicyDeny::PeerCapacityExceeded {
                active_peers: 16,
                max_peers: 16,
            })
        );
        // Missing max limits are not invented from defaults.
        assert!(!policy.is_crypto_suite_allowed("ed25519"));
    }

    #[test]
    fn blood_network_policy_without_limits_stays_deny_by_default() {
        let source = "\
blood 1
kind network
system \"Alphex OS\"
p2p allow-peer peer-a
";
        let policy = from_blood_domain_source(source).unwrap();
        assert!(policy.is_peer_allowed("peer-a"));
        assert_eq!(policy.max_peers(), None);
        assert_eq!(policy.max_message_bytes(), None);
        assert_eq!(
            policy.validate_network_request("peer-a", 1, 0),
            Err(PolicyDeny::MessageLimitNotConfigured)
        );
    }

    #[test]
    fn blood_ai_policy_maps_models() {
        let policy = from_blood_domain_source(AI_POLICY).unwrap();

        assert!(policy.is_model_allowed("aari-cpu-01"));
        assert!(policy.is_model_allowed("aari-cpu-02"));
        assert!(!policy.is_model_allowed("aari-cpu-03"));
        assert!(!policy.is_action_allowed("aari", ActionKind::ModelInference));
    }

    #[test]
    fn blood_invalid_policies_are_rejected() {
        assert!(from_blood_domain_source("blood 1\nsystem \"x\"\n").is_err());
        assert!(
            from_blood_domain_source(
                "blood 1\nkind network\nsystem \"x\"\ncapability grant a network\n"
            )
            .is_err()
        );
        assert!(
            from_blood_domain_source(
                "blood 1\nkind crypto\nsystem \"x\"\ncrypto allow md5\n"
            )
            .is_err()
        );
        assert!(
            from_blood_domain_source(
                "blood 1\nkind network\nsystem \"x\"\np2p max-peers 0\n"
            )
            .is_err()
        );
        assert!(
            from_blood_domain_source(
                "blood 1\nkind kernel\nsystem \"x\"\nlimit telemetry memory 0\n"
            )
            .is_err()
        );
        assert_eq!(
            from_blood_domain_source(""),
            Err("Blood line 1: incomplete policy: blood 1, kind, and system are required".to_owned())
        );
    }

    #[test]
    fn policy_deny_display_is_explicit() {
        let cases = [
            (
                PolicyDeny::ActionDenied {
                    service: "telemetry".to_owned(),
                    action: ActionKind::ReadTelemetry,
                },
                "action 'read-telemetry' is not allowed for service 'telemetry'",
            ),
            (
                PolicyDeny::PeerNotAllowed {
                    peer: "peer-x".to_owned(),
                },
                "peer 'peer-x' is not allowed",
            ),
            (
                PolicyDeny::MessageTooLarge {
                    bytes: 2048,
                    limit: 1024,
                },
                "message of 2048 bytes exceeds limit of 1024 bytes",
            ),
            (
                PolicyDeny::PeerCapacityExceeded {
                    active_peers: 16,
                    max_peers: 16,
                },
                "active peers 16 reached max peers 16",
            ),
            (
                PolicyDeny::CryptoSuiteNotAllowed {
                    suite: "md5".to_owned(),
                },
                "crypto suite 'md5' is not allowed",
            ),
            (
                PolicyDeny::ModelNotAllowed {
                    model: "unknown".to_owned(),
                },
                "model 'unknown' is not allowed",
            ),
        ];
        for (deny, expected) in cases {
            assert_eq!(deny.to_string(), expected);
        }
    }
}
