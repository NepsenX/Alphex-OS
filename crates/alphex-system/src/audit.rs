//! Bounded, deterministic audit log for runtime decisions.

use std::collections::VecDeque;

/// Maximum number of audit records retained in memory.
pub const MAX_AUDIT_ENTRIES: usize = 512;

/// Classification of an audited operation outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum AuditOutcome {
    /// Operation succeeded.
    Allowed,
    /// Operation was refused by policy, capability, quota, or an IPC bound.
    Denied,
    /// Operation failed for an operational or argument reason.
    Failed,
}

impl AuditOutcome {
    /// Stable machine-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Failed => "failed",
        }
    }
}

/// One immutable audit record: who did what to which target and how it ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditRecord {
    /// Monotonic sequence number starting at 1.
    pub seq: u64,
    /// Acting service name or controller actor.
    pub actor: String,
    /// Stable action label, for example `service.start` or `fs.write`.
    pub action: &'static str,
    /// Bounded target description (service, path, peer, capability).
    pub target: String,
    /// Outcome classification.
    pub outcome: AuditOutcome,
    /// Stable result code (`ok` or [`crate::SystemError::code`]).
    pub code: &'static str,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AuditLog {
    entries: VecDeque<AuditRecord>,
    next_seq: u64,
    dropped: u64,
}

impl AuditLog {
    pub(crate) fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            next_seq: 0,
            dropped: 0,
        }
    }

    pub(crate) fn record(
        &mut self,
        actor: &str,
        action: &'static str,
        target: &str,
        outcome: AuditOutcome,
        code: &'static str,
    ) {
        self.next_seq = self.next_seq.saturating_add(1);
        if self.entries.len() >= MAX_AUDIT_ENTRIES {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back(AuditRecord {
            seq: self.next_seq,
            actor: actor.to_string(),
            action,
            target: target.to_string(),
            outcome,
            code,
        });
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &AuditRecord> {
        self.entries.iter()
    }

    pub(crate) fn last(&self) -> Option<&AuditRecord> {
        self.entries.back()
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped
    }
}
