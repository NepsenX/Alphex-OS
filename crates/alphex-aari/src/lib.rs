//! Advisory AARI/DSA core for Milestone T10.
//!
//! # No authority
//!
//! This crate has **no ML authority and no kernel authority**. It only audits
//! observations and proposes bounded, deterministic advisory plans. The Alphex
//! kernel remains the sole authority for policy, capabilities, isolation,
//! quotas and scheduling, and it may reject every hint produced here.
//! Missing, stale, malformed or out-of-range telemetry is never treated as
//! zero and never becomes an implicit permission. Unknown critical telemetry
//! falls back to a conservative deterministic fraction (50%) of the supplied
//! envelope; nothing in this crate can widen the operator-provided envelope.

#![forbid(unsafe_code)]

/// Maximum number of segments DSA-2 will emit for a single workload.
///
/// Prevents unbounded allocation when a tiny envelope cap would otherwise
/// require billions of segments for a large budget.
pub const MAX_SEGMENTS: u32 = 1024;

/// Conservative fraction of the envelope used when critical telemetry is
/// unknown. Expressed in permille: 500 = 50%.
pub const UNKNOWN_FALLBACK_PERMILLE: u32 = 500;

/// Reason a telemetry field is unavailable. Unknown values are explicit and
/// are never converted into zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnknownReason {
    NotExposed,
    Unsupported,
    TemporarilyUnavailable,
    PermissionDenied,
}

/// A single observed telemetry value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservationValue {
    Known(u64),
    Unknown(UnknownReason),
}

impl ObservationValue {
    /// Returns true only when the value was explicitly observed.
    pub const fn is_known(&self) -> bool {
        matches!(self, Self::Known(_))
    }

    /// Returns the observed value, or `None` for `Unknown`.
    pub const fn known(&self) -> Option<u64> {
        match self {
            Self::Known(value) => Some(*value),
            Self::Unknown(_) => None,
        }
    }
}

/// Timestamped observation frame supplied by the UPUP/ADI path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TelemetryFrame {
    pub sequence: u64,
    pub timestamp_ms: u64,
    pub cpu_load_permille: ObservationValue,
    pub memory_used_bytes: ObservationValue,
    pub memory_total_bytes: ObservationValue,
}

/// Reasons a telemetry frame is rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValidationError {
    ZeroTimestamp,
    StaleFrame,
    FutureTimestamp,
    CpuLoadOutOfRange,
    UsedMemoryExceedsTotal,
}

/// Validate a frame against freshness bounds and physical range limits.
///
/// `max_age_ms` bounds both staleness (`now_ms - timestamp_ms`) and clock skew
/// into the future (`timestamp_ms - now_ms`). `Unknown` fields are preserved
/// and never treated as zero; only known values are range-checked.
pub fn validate_frame(
    frame: &TelemetryFrame,
    max_age_ms: u64,
    now_ms: u64,
) -> Result<(), ValidationError> {
    if frame.timestamp_ms == 0 {
        return Err(ValidationError::ZeroTimestamp);
    }
    if frame.timestamp_ms > now_ms {
        if frame.timestamp_ms - now_ms > max_age_ms {
            return Err(ValidationError::FutureTimestamp);
        }
    } else if now_ms - frame.timestamp_ms > max_age_ms {
        return Err(ValidationError::StaleFrame);
    }
    if let Some(cpu) = frame.cpu_load_permille.known() {
        if cpu > 1000 {
            return Err(ValidationError::CpuLoadOutOfRange);
        }
    }
    if let (Some(used), Some(total)) = (
        frame.memory_used_bytes.known(),
        frame.memory_total_bytes.known(),
    ) {
        if used > total {
            return Err(ValidationError::UsedMemoryExceedsTotal);
        }
    }
    Ok(())
}

/// Confidence band for a DSA-1 telemetry audit. This describes completeness
/// of the observation, not model certainty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfidenceBand {
    Low,
    Medium,
    High,
}

/// Deterministic DSA-1 audit result. Advisory only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dsa1Audit {
    pub sequence: u64,
    pub timestamp_ms: u64,
    pub valid: bool,
    pub known_fields: u8,
    pub total_fields: u8,
    pub confidence: ConfidenceBand,
    pub confidence_permille: u16,
}

/// Audit a frame deterministically.
///
/// Conservative confidence mapping (based on known fields among the three
/// tracked fields, and forced to `Low` when validation fails):
/// - invalid frame: 0 permille, `Low`
/// - 0..=1 known fields: 250 permille, `Low`
/// - 2 known fields: 600 permille, `Medium`
/// - 3 known fields: 900 permille, `High`
///
/// The maximum 900 (not 1000) is intentional: even complete telemetry is only
/// advisory evidence and never grants authority.
pub fn audit_frame(frame: &TelemetryFrame, max_age_ms: u64, now_ms: u64) -> Dsa1Audit {
    let valid = validate_frame(frame, max_age_ms, now_ms).is_ok();
    let known_fields = [
        frame.cpu_load_permille,
        frame.memory_used_bytes,
        frame.memory_total_bytes,
    ]
    .iter()
    .filter(|value| value.is_known())
    .count() as u8;

    let (confidence, confidence_permille) = if !valid {
        (ConfidenceBand::Low, 0)
    } else {
        match known_fields {
            0..=1 => (ConfidenceBand::Low, 250),
            2 => (ConfidenceBand::Medium, 600),
            _ => (ConfidenceBand::High, 900),
        }
    };

    Dsa1Audit {
        sequence: frame.sequence,
        timestamp_ms: frame.timestamp_ms,
        valid,
        known_fields,
        total_fields: 3,
        confidence,
        confidence_permille,
    }
}

/// Resource amounts an operator grants to a workload or to the system
/// envelope. Units are bytes and CPU milliseconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceBudget {
    pub memory_bytes: u64,
    pub cpu_millis: u32,
    pub storage_bytes: u64,
}

/// System-level resource envelope supplied by operator policy. DSA-2 never
/// proposes more than this envelope (and less when telemetry is unknown).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Envelope {
    pub memory_bytes: u64,
    pub cpu_millis: u32,
    pub storage_bytes: u64,
}

/// Request for an advisory workload plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkloadRequest {
    pub id: String,
    pub budget: ResourceBudget,
}

/// One bounded workload segment. `index` is zero-based and ordered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Segment {
    pub index: u32,
    pub cpu_millis: u32,
    pub memory_bytes: u64,
}

/// Deterministic DSA-2 advisory plan. Advisory only; the kernel decides
/// whether any segment may run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dsa2Plan {
    pub segments: Vec<Segment>,
}

/// Reasons DSA-2 refuses to produce a plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    /// Frame failed validation. Invalid telemetry is rejected rather than
    /// guessed at.
    InvalidTelemetry(ValidationError),
    /// Workload id is empty.
    EmptyWorkloadId,
    /// Any requested budget dimension is zero.
    ZeroBudget,
    /// Requested storage exceeds the operator envelope, or the effective
    /// per-segment CPU/memory cap rounds down to zero under the conservative
    /// unknown-telemetry fallback.
    RequestExceedsEnvelope,
    /// The request would require more than [`MAX_SEGMENTS`] segments under
    /// the effective envelope cap (or an arithmetic overflow occurred).
    TooManySegments,
}

/// Produce a deterministic bounded advisory plan.
///
/// Rules, in order:
/// 1. Invalid frames are rejected with [`PlanError::InvalidTelemetry`].
/// 2. Requests with an empty id, any zero budget dimension, or requested
///    storage exceeding the envelope are rejected.
/// 3. The per-segment effective cap is the envelope when all three tracked
///    telemetry fields are `Known`. If any critical field is `Unknown`, the
///    cap falls back to a conservative deterministic 50% of the envelope
///    ([`UNKNOWN_FALLBACK_PERMILLE`]). If that fallback cap rounds down to
///    zero on CPU or memory, the request is rejected as
///    `RequestExceedsEnvelope`.
/// 4. The number of segments is the smallest `n` such that both total CPU and
///    total memory fit within the effective cap per segment. Totals are split
///    evenly with remainder distributed one unit at a time to the earliest
///    segments, so the sum of segments equals the request budget exactly and
///    every segment stays within the effective cap. If `n` would exceed
///    [`MAX_SEGMENTS`], the request is rejected as `TooManySegments`.
///
/// Storage is checked against the envelope but is not part of a segment.
pub fn plan_workload(
    request: &WorkloadRequest,
    frame: &TelemetryFrame,
    envelope: &Envelope,
) -> Result<Dsa2Plan, PlanError> {
    // DSA-2 has no clock of its own, so it checks freshness-independent
    // invariants here. Callers that need freshness enforcement must call
    // `validate_frame` first and reject stale or future frames.
    if frame.timestamp_ms == 0 {
        return Err(PlanError::InvalidTelemetry(ValidationError::ZeroTimestamp));
    }
    if let Some(cpu) = frame.cpu_load_permille.known() {
        if cpu > 1000 {
            return Err(PlanError::InvalidTelemetry(
                ValidationError::CpuLoadOutOfRange,
            ));
        }
    }
    if let (Some(used), Some(total)) = (
        frame.memory_used_bytes.known(),
        frame.memory_total_bytes.known(),
    ) {
        if used > total {
            return Err(PlanError::InvalidTelemetry(
                ValidationError::UsedMemoryExceedsTotal,
            ));
        }
    }

    if request.id.trim().is_empty() {
        return Err(PlanError::EmptyWorkloadId);
    }
    if request.budget.cpu_millis == 0
        || request.budget.memory_bytes == 0
        || request.budget.storage_bytes == 0
    {
        return Err(PlanError::ZeroBudget);
    }
    if request.budget.storage_bytes > envelope.storage_bytes {
        return Err(PlanError::RequestExceedsEnvelope);
    }

    let telemetry_complete = frame.cpu_load_permille.is_known()
        && frame.memory_used_bytes.is_known()
        && frame.memory_total_bytes.is_known();

    let (cpu_cap, memory_cap) = if telemetry_complete {
        (envelope.cpu_millis, envelope.memory_bytes)
    } else {
        (
            scale_permille_u32(envelope.cpu_millis, UNKNOWN_FALLBACK_PERMILLE),
            scale_permille_u64(envelope.memory_bytes, UNKNOWN_FALLBACK_PERMILLE),
        )
    };

    if cpu_cap == 0 || memory_cap == 0 {
        return Err(PlanError::RequestExceedsEnvelope);
    }

    let cpu_segments = u64::from(request.budget.cpu_millis).div_ceil(u64::from(cpu_cap));
    let memory_segments = request.budget.memory_bytes.div_ceil(memory_cap);
    let count = cpu_segments.max(memory_segments);
    if count == 0 {
        return Err(PlanError::ZeroBudget);
    }
    if count > u64::from(MAX_SEGMENTS) {
        return Err(PlanError::TooManySegments);
    }

    let cpu_total = u64::from(request.budget.cpu_millis);
    let cpu_base = cpu_total / count;
    let cpu_remainder = cpu_total % count;
    let memory_base = request.budget.memory_bytes / count;
    let memory_remainder = request.budget.memory_bytes % count;

    let mut segments = Vec::with_capacity(count as usize);
    for index in 0..count {
        let extra = u64::from(index < cpu_remainder);
        let cpu = cpu_base + extra;
        let extra_memory = if index < memory_remainder { 1 } else { 0 };
        let memory = memory_base + extra_memory;
        // count <= MAX_SEGMENTS and totals are bounded by request budget,
        // so conversion is safe; still use try_from for clarity.
        let cpu_u32 = u32::try_from(cpu).map_err(|_| PlanError::TooManySegments)?;
        segments.push(Segment {
            index: index as u32,
            cpu_millis: cpu_u32,
            memory_bytes: memory,
        });
    }

    Ok(Dsa2Plan { segments })
}

const fn scale_permille_u32(value: u32, permille: u32) -> u32 {
    ((value as u64) * (permille as u64) / 1000) as u32
}

const fn scale_permille_u64(value: u64, permille: u32) -> u64 {
    ((value as u128) * (permille as u128) / 1000) as u64
}

/// Classes of actions a policy gate can evaluate.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ActionClass {
    Advisory,
    Segmentation,
    Placement,
    Security,
}

/// Reason an action is denied by [`PolicyGate`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GateDeny {
    /// Action class was not explicitly allowed.
    ClassNotAllowed,
    /// Model id was not explicitly allowed.
    ModelNotAllowed,
    /// Security actions always require operator authority, never a model.
    SecurityRequiresOperator,
}

/// Deny-by-default policy gate for model-attributed actions.
///
/// Both the action class and the model id must be explicitly listed for the
/// action to pass. `Security` is always denied to models regardless of the
/// allow-list because kernel, boot, identity, encryption and security-policy
/// changes require authorized operator approval.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyGate {
    pub allowed_classes: Vec<ActionClass>,
    pub allowed_models: Vec<String>,
}

impl PolicyGate {
    /// Construct a deny-by-default gate with no allowed classes or models.
    pub fn new() -> Self {
        Self {
            allowed_classes: Vec::new(),
            allowed_models: Vec::new(),
        }
    }

    /// Evaluate whether `model_id` may perform an action of `class` under
    /// this advisory gate. Never grants kernel authority.
    pub fn check_action(&self, class: ActionClass, model_id: &str) -> Result<(), GateDeny> {
        if class == ActionClass::Security {
            return Err(GateDeny::SecurityRequiresOperator);
        }
        if !self.allowed_classes.contains(&class) {
            return Err(GateDeny::ClassNotAllowed);
        }
        if model_id.is_empty() || !self.allowed_models.iter().any(|model| model == model_id) {
            return Err(GateDeny::ModelNotAllowed);
        }
        Ok(())
    }
}

impl Default for PolicyGate {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> TelemetryFrame {
        TelemetryFrame {
            sequence: 7,
            timestamp_ms: 1_000,
            cpu_load_permille: ObservationValue::Known(250),
            memory_used_bytes: ObservationValue::Known(2_000),
            memory_total_bytes: ObservationValue::Known(8_000),
        }
    }

    fn unknown_frame() -> TelemetryFrame {
        TelemetryFrame {
            sequence: 8,
            timestamp_ms: 1_000,
            cpu_load_permille: ObservationValue::Unknown(UnknownReason::NotExposed),
            memory_used_bytes: ObservationValue::Unknown(UnknownReason::TemporarilyUnavailable),
            memory_total_bytes: ObservationValue::Unknown(UnknownReason::Unsupported),
        }
    }

    fn envelope() -> Envelope {
        Envelope {
            memory_bytes: 10_000,
            cpu_millis: 4_000,
            storage_bytes: 1_000_000,
        }
    }

    fn request() -> WorkloadRequest {
        WorkloadRequest {
            id: "workload-a".to_string(),
            budget: ResourceBudget {
                memory_bytes: 6_000,
                cpu_millis: 3_000,
                storage_bytes: 500_000,
            },
        }
    }

    #[test]
    fn stale_frame_rejected() {
        let mut f = frame();
        f.timestamp_ms = 100;
        assert_eq!(
            validate_frame(&f, 500, 1_000),
            Err(ValidationError::StaleFrame)
        );
        assert_eq!(validate_frame(&f, 900, 1_000), Ok(()));
    }

    #[test]
    fn future_frame_beyond_bound_rejected() {
        let mut f = frame();
        f.timestamp_ms = 2_000;
        assert_eq!(
            validate_frame(&f, 500, 1_000),
            Err(ValidationError::FutureTimestamp)
        );
        f.timestamp_ms = 1_500;
        assert_eq!(validate_frame(&f, 500, 1_000), Ok(()));
    }

    #[test]
    fn zero_timestamp_rejected() {
        let mut f = frame();
        f.timestamp_ms = 0;
        assert_eq!(
            validate_frame(&f, 500, 1_000),
            Err(ValidationError::ZeroTimestamp)
        );
    }

    #[test]
    fn invalid_cpu_rejected() {
        let mut f = frame();
        f.cpu_load_permille = ObservationValue::Known(1_001);
        assert_eq!(
            validate_frame(&f, 500, 1_000),
            Err(ValidationError::CpuLoadOutOfRange)
        );
        f.cpu_load_permille = ObservationValue::Known(1_000);
        assert_eq!(validate_frame(&f, 500, 1_000), Ok(()));
    }

    #[test]
    fn invalid_memory_rejected() {
        let mut f = frame();
        f.memory_used_bytes = ObservationValue::Known(9_000);
        f.memory_total_bytes = ObservationValue::Known(8_000);
        assert_eq!(
            validate_frame(&f, 500, 1_000),
            Err(ValidationError::UsedMemoryExceedsTotal)
        );
    }

    #[test]
    fn unknown_is_preserved_and_never_zero() {
        let f = unknown_frame();
        assert_eq!(validate_frame(&f, 500, 1_000), Ok(()));
        assert!(!f.cpu_load_permille.is_known());
        assert_eq!(f.cpu_load_permille.known(), None);
        assert_eq!(
            f.cpu_load_permille,
            ObservationValue::Unknown(UnknownReason::NotExposed)
        );
        // A frame with unknown used memory and a known total still validates.
        let mut partial = frame();
        partial.memory_used_bytes =
            ObservationValue::Unknown(UnknownReason::PermissionDenied);
        assert_eq!(validate_frame(&partial, 500, 1_000), Ok(()));
        assert_eq!(partial.memory_used_bytes.known(), None);
    }

    #[test]
    fn dsa1_audit_is_deterministic_and_conservative() {
        let a = audit_frame(&frame(), 500, 1_000);
        let b = audit_frame(&frame(), 500, 1_000);
        assert_eq!(a, b);
        assert!(a.valid);
        assert_eq!(a.known_fields, 3);
        assert_eq!(a.confidence, ConfidenceBand::High);
        assert_eq!(a.confidence_permille, 900);

        let u = audit_frame(&unknown_frame(), 500, 1_000);
        assert!(u.valid);
        assert_eq!(u.known_fields, 0);
        assert_eq!(u.confidence, ConfidenceBand::Low);

        let mut stale = frame();
        stale.timestamp_ms = 1;
        let s = audit_frame(&stale, 500, 1_000);
        assert!(!s.valid);
        assert_eq!(s.confidence_permille, 0);
    }

    #[test]
    fn plan_is_bounded_within_envelope_and_budget() {
        let plan = plan_workload(&request(), &frame(), &envelope()).unwrap();
        assert!(!plan.segments.is_empty());
        let total_cpu: u32 = plan.segments.iter().map(|s| s.cpu_millis).sum();
        let total_mem: u64 = plan.segments.iter().map(|s| s.memory_bytes).sum();
        assert_eq!(total_cpu, request().budget.cpu_millis);
        assert_eq!(total_mem, request().budget.memory_bytes);
        for (i, seg) in plan.segments.iter().enumerate() {
            assert_eq!(seg.index, i as u32);
            assert!(seg.cpu_millis <= envelope().cpu_millis);
            assert!(seg.memory_bytes <= envelope().memory_bytes);
            assert!(seg.cpu_millis >= request().budget.cpu_millis / plan.segments.len() as u32);
        }
    }

    #[test]
    fn segmentation_rounding_sums_exactly() {
        let req = WorkloadRequest {
            id: "odd".to_string(),
            budget: ResourceBudget {
                memory_bytes: 1_001,
                cpu_millis: 101,
                storage_bytes: 10,
            },
        };
        let env = Envelope {
            memory_bytes: 1_001,
            cpu_millis: 100,
            storage_bytes: 10,
        };
        let plan = plan_workload(&req, &frame(), &env).unwrap();
        assert_eq!(plan.segments.len(), 2);
        assert_eq!(plan.segments[0].cpu_millis, 51);
        assert_eq!(plan.segments[1].cpu_millis, 50);
        assert_eq!(plan.segments[0].memory_bytes, 501);
        assert_eq!(plan.segments[1].memory_bytes, 500);
        assert_eq!(
            plan.segments.iter().map(|s| s.cpu_millis).sum::<u32>(),
            101
        );
        assert_eq!(
            plan.segments.iter().map(|s| s.memory_bytes).sum::<u64>(),
            1_001
        );
    }

    #[test]
    fn unknown_critical_telemetry_uses_half_envelope_fallback() {
        let env = Envelope {
            memory_bytes: 10_000,
            cpu_millis: 4_000,
            storage_bytes: 1_000_000,
        };
        let req = WorkloadRequest {
            id: "fallback".to_string(),
            budget: ResourceBudget {
                memory_bytes: 5_000,
                cpu_millis: 2_000,
                storage_bytes: 100,
            },
        };
        let plan = plan_workload(&req, &unknown_frame(), &env).unwrap();
        for seg in &plan.segments {
            assert!(seg.cpu_millis <= 2_000);
            assert!(seg.memory_bytes <= 5_000);
        }
        // Requesting more than the 50% fallback cap segments the workload so
        // no single segment exceeds that conservative cap.
        let too_big = WorkloadRequest {
            id: "too-big".to_string(),
            budget: ResourceBudget {
                memory_bytes: 5_001,
                cpu_millis: 2_000,
                storage_bytes: 100,
            },
        };
        let split = plan_workload(&too_big, &unknown_frame(), &env).unwrap();
        assert_eq!(split.segments.len(), 2);
        for seg in &split.segments {
            assert!(seg.cpu_millis <= 2_000);
            assert!(seg.memory_bytes <= 5_000);
        }
        assert_eq!(
            split.segments.iter().map(|s| s.memory_bytes).sum::<u64>(),
            5_001
        );
        // Even with complete telemetry, segments stay within the full envelope.
        let over = WorkloadRequest {
            id: "over".to_string(),
            budget: ResourceBudget {
                memory_bytes: 10_001,
                cpu_millis: 2_000,
                storage_bytes: 100,
            },
        };
        let split_known = plan_workload(&over, &frame(), &env).unwrap();
        assert_eq!(split_known.segments.len(), 2);
        for seg in &split_known.segments {
            assert!(seg.memory_bytes <= 10_000);
        }
        // A fallback cap that rounds down to zero cannot bound any segment.
        let tiny = Envelope {
            memory_bytes: 1,
            cpu_millis: 4_000,
            storage_bytes: 100,
        };
        let tiny_req = WorkloadRequest {
            id: "zero-cap".to_string(),
            budget: ResourceBudget {
                memory_bytes: 1,
                cpu_millis: 1,
                storage_bytes: 100,
            },
        };
        assert_eq!(
            plan_workload(&tiny_req, &unknown_frame(), &tiny),
            Err(PlanError::RequestExceedsEnvelope)
        );
    }

    #[test]
    fn invalid_telemetry_rejected_by_planner() {
        let mut stale_zero = frame();
        stale_zero.timestamp_ms = 0;
        assert_eq!(
            plan_workload(&request(), &stale_zero, &envelope()),
            Err(PlanError::InvalidTelemetry(ValidationError::ZeroTimestamp))
        );

        let mut bad_cpu = frame();
        bad_cpu.cpu_load_permille = ObservationValue::Known(2_000);
        assert_eq!(
            plan_workload(&request(), &bad_cpu, &envelope()),
            Err(PlanError::InvalidTelemetry(ValidationError::CpuLoadOutOfRange))
        );

        let mut bad_mem = frame();
        bad_mem.memory_used_bytes = ObservationValue::Known(50_000);
        assert_eq!(
            plan_workload(&request(), &bad_mem, &envelope()),
            Err(PlanError::InvalidTelemetry(
                ValidationError::UsedMemoryExceedsTotal
            ))
        );
    }

    #[test]
    fn invalid_request_rejected() {
        let env = envelope();

        let mut empty_id = request();
        empty_id.id = "   ".to_string();
        assert_eq!(
            plan_workload(&empty_id, &frame(), &env),
            Err(PlanError::EmptyWorkloadId)
        );

        for mutate in [
            |r: &mut WorkloadRequest| r.budget.cpu_millis = 0,
            |r: &mut WorkloadRequest| r.budget.memory_bytes = 0,
            |r: &mut WorkloadRequest| r.budget.storage_bytes = 0,
        ] {
            let mut req = request();
            mutate(&mut req);
            assert_eq!(
                plan_workload(&req, &frame(), &env),
                Err(PlanError::ZeroBudget)
            );
        }

        let mut over_storage = request();
        over_storage.budget.storage_bytes = env.storage_bytes + 1;
        assert_eq!(
            plan_workload(&over_storage, &frame(), &env),
            Err(PlanError::RequestExceedsEnvelope)
        );
    }

    #[test]
    fn edge_zero_and_overflow_are_handled() {
        let env = Envelope {
            memory_bytes: u64::MAX,
            cpu_millis: u32::MAX,
            storage_bytes: u64::MAX,
        };
        let one = WorkloadRequest {
            id: "max".to_string(),
            budget: ResourceBudget {
                memory_bytes: u64::MAX,
                cpu_millis: u32::MAX,
                storage_bytes: u64::MAX,
            },
        };
        let full = plan_workload(&one, &frame(), &env).unwrap();
        assert_eq!(full.segments.len(), 1);
        assert_eq!(full.segments[0].cpu_millis, u32::MAX);
        assert_eq!(full.segments[0].memory_bytes, u64::MAX);

        // Tiny cap with large budget exceeds MAX_SEGMENTS rather than
        // overflowing or allocating unbounded memory.
        let tiny_env = Envelope {
            memory_bytes: u64::MAX,
            cpu_millis: 1,
            storage_bytes: 1,
        };
        let huge = WorkloadRequest {
            id: "too-many".to_string(),
            budget: ResourceBudget {
                memory_bytes: u64::MAX,
                cpu_millis: u32::MAX,
                storage_bytes: 1,
            },
        };
        assert_eq!(
            plan_workload(&huge, &frame(), &tiny_env),
            Err(PlanError::TooManySegments)
        );

        // Fallback scaling of max values must not overflow.
        let unknown = plan_workload(
            &WorkloadRequest {
                id: "fallback-max".to_string(),
                budget: ResourceBudget {
                    memory_bytes: u64::MAX / 2,
                    cpu_millis: u32::MAX / 2,
                    storage_bytes: 1,
                },
            },
            &unknown_frame(),
            &env,
        )
        .unwrap();
        assert!(!unknown.segments.is_empty());
    }

    #[test]
    fn plan_is_deterministic() {
        let first = plan_workload(&request(), &frame(), &envelope()).unwrap();
        for _ in 0..16 {
            let again = plan_workload(&request(), &frame(), &envelope()).unwrap();
            assert_eq!(first, again);
        }
        let first_unknown = plan_workload(&request(), &unknown_frame(), &envelope()).unwrap();
        let again_unknown = plan_workload(&request(), &unknown_frame(), &envelope()).unwrap();
        assert_eq!(first_unknown, again_unknown);
    }

    #[test]
    fn policy_gate_denies_by_default() {
        let gate = PolicyGate::new();
        assert_eq!(
            gate.check_action(ActionClass::Advisory, "model-a"),
            Err(GateDeny::ClassNotAllowed)
        );

        let gate = PolicyGate {
            allowed_classes: vec![ActionClass::Advisory],
            allowed_models: vec!["model-a".to_string()],
        };
        assert_eq!(
            gate.check_action(ActionClass::Segmentation, "model-a"),
            Err(GateDeny::ClassNotAllowed)
        );
        assert_eq!(
            gate.check_action(ActionClass::Advisory, "model-b"),
            Err(GateDeny::ModelNotAllowed)
        );
        assert_eq!(
            gate.check_action(ActionClass::Advisory, ""),
            Err(GateDeny::ModelNotAllowed)
        );
    }

    #[test]
    fn policy_gate_allows_explicit_advisory_and_segmentation() {
        let gate = PolicyGate {
            allowed_classes: vec![ActionClass::Advisory, ActionClass::Segmentation],
            allowed_models: vec!["model-a".to_string(), "model-b".to_string()],
        };
        assert_eq!(gate.check_action(ActionClass::Advisory, "model-a"), Ok(()));
        assert_eq!(
            gate.check_action(ActionClass::Segmentation, "model-b"),
            Ok(())
        );
        assert_eq!(
            gate.check_action(ActionClass::Placement, "model-a"),
            Err(GateDeny::ClassNotAllowed)
        );
    }

    #[test]
    fn policy_gate_never_allows_model_security_actions() {
        let gate = PolicyGate {
            allowed_classes: vec![ActionClass::Security, ActionClass::Advisory],
            allowed_models: vec!["model-a".to_string()],
        };
        assert_eq!(
            gate.check_action(ActionClass::Security, "model-a"),
            Err(GateDeny::SecurityRequiresOperator)
        );
        assert_eq!(gate.check_action(ActionClass::Advisory, "model-a"), Ok(()));
        assert_eq!(
            PolicyGate::default().check_action(ActionClass::Security, "model-a"),
            Err(GateDeny::SecurityRequiresOperator)
        );
    }

    #[test]
    fn envelope_cap_and_segment_count() {
        // 4000 cpu / 1000 cap = 4 segments exactly, 6000 mem / 1000 = 6, so 6.
        let env = Envelope {
            memory_bytes: 1_000,
            cpu_millis: 1_000,
            storage_bytes: 10,
        };
        let req = WorkloadRequest {
            id: "many".to_string(),
            budget: ResourceBudget {
                memory_bytes: 6_000,
                cpu_millis: 4_000,
                storage_bytes: 10,
            },
        };
        let plan = plan_workload(&req, &frame(), &env).unwrap();
        assert_eq!(plan.segments.len(), 6);
        for seg in &plan.segments {
            assert!(seg.cpu_millis <= 1_000);
            assert!(seg.memory_bytes <= 1_000);
        }
        assert_eq!(plan.segments.iter().map(|s| s.cpu_millis).sum::<u32>(), 4_000);
        assert_eq!(plan.segments.iter().map(|s| s.memory_bytes).sum::<u64>(), 6_000);
    }
}
