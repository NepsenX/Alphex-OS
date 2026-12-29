# AARI High-Capability Intelligence Stack

**Status:** Research and implementation plan; no production capability is implied until its acceptance tests pass.  
**Scope:** Resource prediction and 2DSA control, defensive code security, debugging/repair, and the higher-level orchestration layer.

## 1. What AARI is

AARI (Alphex Adaptive Resource Intelligence) is the policy-bounded intelligence coordinator for Alphex OS. It is not one enormous model and it is not a replacement for the kernel, operating-system permissions, a compiler, or a verified test suite.

AARI is a hybrid system made from:

1. **ML estimators** for workload/resource forecasting, security-risk ranking, and diagnostic triage.
2. **Deterministic algorithms** for data validation, scheduling, segmentation, policy enforcement, verification, and rollback.
3. **A capability/knowledge registry** containing measured hardware limits, workload manifests, model metadata and supported routes.
4. **A separately budgeted worker interface** for compilers, test runners, model inference, diagnostics and repair.
5. **A deterministic policy gate** that enforces permissions and resource ceilings.

## 2. Alphex 1.0 system-wide resource boundary

The 1.0 constrained system profile has these whole-system acceptance targets:

| Resource | Whole-system target |
|---|---:|
| RAM | 128 MiB total |
| Persistent native system image | 200 MiB total |
| GPU | None required |
| CPU | Use only capacity allowed by host/device policy |

These limits include the kernel, user space, shared core, AARI, Desktop or Server profile, services, libraries, buffers and required state. The 128 MiB is **not** an additional AARI allowance. AARI's own process must receive a measured sub-budget within the whole-system ceiling. Its model/state files are part of the total image/storage budget when shipped in the image.

The current Docker Desktop preview is tested with a 128 MiB cgroup memory limit, but that does not certify a complete booted OS. A native 128 MiB system and a 200 MiB image are unproven until a reproducible image is built and measured on target devices.

A large model, compiler, debugger, game or renderer is a separately scheduled workload. It cannot be assumed to fit inside the constrained system profile. DSA must measure its requirements and choose local execution, a supported smaller variant, safe segmentation, explicitly authorized remote execution, queueing or an unsupported result.

## 3. 2DSA — AARI guides both engines

### DSA-1 — Data Science & Algorithms

DSA-1 validates telemetry and task metadata, cleans/normalizes data, calculates statistics, discovers workload patterns, engineers features, chooses among candidate algorithms, evaluates models on held-out data, checks drift, and emits evidence-backed estimates with uncertainty.

### DSA-2 — Dynamic Segmentation Algorithm

DSA-2 consumes approved estimates from AARI ML and DSA-1. It partitions supported workloads by dependencies, predicted resource cost, available memory, deadlines, and checkpointability. It schedules bounded segments, verifies outputs, checkpoints only validated results, and recovers/resumes after interruption.

ML may recommend segment sizes and order. Deterministic OS policy sets the hard ceiling and may reduce or reject the recommendation at any time. If a workload cannot be safely segmented, DSA-2 must not pretend that it can.

## 4. Task state machine

QUEUED -> VALIDATE -> PROFILE -> ESTIMATE -> PLAN -> RUN_SEGMENT -> VERIFY -> CHECKPOINT -> NEXT_SEGMENT -> COMPLETE

On failure: STOP -> PRESERVE_LAST_VERIFIED_CHECKPOINT -> RETRY_WITH_LIMIT | ROLLBACK | REPORT.

Every segment has bounded input, output, memory, runtime, retry count, temporary-storage quota and dependency list. No partial output is marked complete.

## 5. Defensive security

Security combines signed package/provenance verification, dependency/advisory checks, secret scanning, language-aware static checks, security ML ranking, deterministic policy and audit logging.

Security ML is a risk signal, never a permission grant or proof that code is safe. Unknown results remain REVIEW/UNKNOWN. Preserve originals and use reversible quarantine/remediation. Kernel, bootloader, identity, permission, firewall, filesystem, network and security-policy changes require administrator approval.

## 6. Debugger and safe repair

AARI should reduce avoidable regressions, not promise bugs can never occur.

1. Capture minimal sanitized compiler/test/runtime evidence.
2. Reproduce in a disposable workspace with no production credentials.
3. Identify likely cause using deterministic diagnostics and ranking models.
4. Prepare the smallest candidate patch in an isolated worktree.
5. Run formatting, compile/type, static, security, unit and regression checks.
6. Reject unexpected scope, failed tests or weakened controls.
7. Apply only reversible low-risk changes after policy checks.
8. Require administrator review for system/security-sensitive changes.
9. Preserve original, patch, test evidence, versions and rollback status.

If a bug cannot be reproduced or verified, the correct result is NO PATCH — REPORT EVIDENCE.

## 7. Model tracks and research status

The AARI resource predictor, security classifier and repair ranker are research components. Training completion does not establish model quality or production readiness. Their dataset provenance, evaluation splits and measured device performance must be reviewed independently.

No model may bypass policy, write its own security rules or self-promote into production.

## 8. Evaluation and release gates

Measure each capability independently:

- Resource prediction: MAE/RMSE, baseline comparison, per-device error, drift, latency, RSS and artifact size.
- Security: per-class precision/recall/F1, false positives/negatives, provenance and out-of-distribution tests.
- Debugger: issue-level success, tests passing before/after, unrelated regressions, patch scope and revert rate.
- Orchestrator: hard-budget compliance, safe recovery, audit completeness and zero policy violations in tests.

**99.99% accuracy is not an honest current claim.** Define metrics, use representative independent data and publish actual results with uncertainty.

## 9. Engineering rule

AARI may be ambitious in analysis and planning, but it must remain conservative in authority. ML predicts; DSA plans; deterministic policy enforces; tests verify; rollback protects.
