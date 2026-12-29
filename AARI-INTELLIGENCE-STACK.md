# AARI High-Capability Intelligence Stack

**Status:** Research and implementation plan; no production capability is implied until its acceptance tests pass.  
**Scope:** Resource prediction and 2DSA control, defensive code security, debugging/repair, and the higher-level orchestration layer.

## 1. What AARI is

AARI (Alphex Adaptive Resource Intelligence) is the policy-bounded intelligence coordinator for Alphex OS. It is not one enormous model and it is not a replacement for the kernel, operating-system permissions, a compiler, or a verified test suite.

AARI is a hybrid system made from:

1. **ML estimators** for workload/resource forecasting, security-risk ranking, and diagnostic triage.
2. **Deterministic algorithms** for data validation, scheduling, segmentation, policy enforcement, verification, and rollback.
3. **A capability/knowledge registry** containing measured hardware limits, task types, model metadata, package provenance, error signatures, and supported operations.
4. **A separately budgeted reasoning/repair worker** (Co-Model/Oracus or another approved code model) that can inspect a task, propose a patch, and explain evidence. It is not resident inside the small AARI core.
5. **A policy gate** that is authoritative over every ML or language-model suggestion.

This is how AARI gains broader capability than a single ML predictor: it combines evidence, tools, algorithms, memory, planning, models, and verified actions. It is not a claim of Artificial General Intelligence. The current deterministic DSA prototype is `research/aari-intelligence/workload_router.py`; the debugging research pipeline includes `research/aari-intelligence/train_repair_ranker.py` and the non-destructive candidate scorer `research/aari-intelligence/score_repair_candidate.py`; it reads verified workload/device requirements and chooses LOCAL, QUANTIZED_LOCAL, SEGMENTED_LOCAL, AUTHORIZED_REMOTE, QUEUE, or an explicit unsupported/unknown result. Its JSON contract is `research/aari-intelligence/WORKLOAD-MANIFEST-SCHEMA.json`.

## 2. Hard runtime boundary

The AARI core must stay within the project's current limits:

| Resource | Hard target |
|---|---:|
| AARI core peak resident RAM | 128 MB maximum |
| AARI local package, models, configuration and bounded state | 200 MB maximum |
| CPU | Up to the maximum capacity permitted by host/device policy; no fixed 0.1-CPU cap |
| AARI GPU | None |

The 128 MB boundary applies to AARI's own core, not the entire OS, a browser, a compiler, a test runner, or a separate code-generation worker. Each helper is a distinct workload and must be budgeted, metered, and stopped independently. The AARI core must not secretly grow its resident-memory target when a large model is requested.

A 1-million-parameter model, a trillion-parameter model, a large commercial coding model, or a large game is a *workload to manage*, not a model that AARI itself can absorb. DSA must inspect real model/runtime metadata and actual device capabilities, estimate memory/CPU/GPU/storage/network requirements, then choose one of: run locally, use a smaller quantized variant, stream/segment supported work, delegate to an authorized remote worker, queue, or report that the device cannot run it. Segmentation cannot make a monolithic model fit in insufficient memory, and it cannot make an unsupported game executable.

For large AI workloads, use verified model cards/runtime metadata and device-specific measurements. Record parameter count, quantization, context length, weights size, peak RAM/VRAM, CPU/GPU requirements, disk, network, license, and measured latency when those fields are actually available. Unknown values stay UNKNOWN; do not invent hardware requirements.

## 3. 2DSA — AARI guides both engines

### DSA-1 — Data Science & Algorithms

DSA-1 is the analysis and algorithm-selection engine. It validates telemetry and task metadata, cleans/normalizes data, calculates statistics, discovers workload patterns, engineers features, chooses among candidate algorithms, evaluates models on held-out data, checks drift, and emits evidence-backed estimates with uncertainty.

It must reject malformed, stale, impossible, out-of-range, or provenance-free measurements. Missing fields stay UNKNOWN; DSA-1 must not fabricate CPU, RAM, GPU, process-count, or timing data.

### DSA-2 — Dynamic Segmentation Algorithm

DSA-2 consumes approved estimates from AARI ML and DSA-1. It partitions supported workloads by dependencies, predicted resource cost, hard available memory, deadlines, and checkpointability. It schedules bounded segments, verifies outputs, checkpoints only validated results, and recovers/resumes after interruption.

ML may recommend segment sizes and order. Deterministic OS policy sets the hard ceiling and may reduce or reject the recommendation at any time. If a workload cannot be safely segmented, DSA-2 must not pretend that it can.

### Required task state machine

QUEUED -> VALIDATE -> PROFILE -> ESTIMATE -> PLAN -> RUN_SEGMENT -> VERIFY -> CHECKPOINT -> NEXT_SEGMENT -> COMPLETE

On failure: STOP -> PRESERVE_LAST_VERIFIED_CHECKPOINT -> RETRY_WITH_LIMIT | ROLLBACK | REPORT.

Every segment has a bounded input size, output size, memory budget, runtime, retry count, temporary-storage quota, and explicit dependency list. No partial output is marked complete.

## 4. Security — defensive code and package protection

Security is a layered *defensive* pipeline, not a single "hacking-code detector".

1. **Provenance and package checks:** verify package origin, signature, checksum, dependency lockfile, version and declared permissions.
2. **Deterministic scanners:** use language-aware parsing where available, secret scanning, dependency/advisory checks, static-analysis rules, allowlists, and known-bad indicators. Rules must be versioned and explainable.
3. **Security ML:** rank code or changes for vulnerability patterns and CWE categories. ML output is a risk signal, never a permission grant or proof that code is safe.
4. **Policy gate:** block execution/integration of confirmed high-risk or unauthorized changes; classify uncertain results as REVIEW/UNKNOWN and fail closed for privileged operations.
5. **Audit and recovery:** preserve the original, store the evidence and proposed diff, record the rule/model version, and provide an administrator-reviewed restore path.

### Safe handling of suspicious changes

Do not silently erase source files or remove arbitrary lines from a live system. A single line may be required for a legitimate administration, debugging, or security tool; deleting it blindly can make the system less secure or unusable.

For a suspicious change, AARI should **reject the candidate patch or quarantine the changed file in an isolated staging area**, show the exact finding and affected lines, and produce a reversible remediation proposal. A separate repair worker may prepare the smallest safe diff. The diff must pass static checks, tests, policy checks, and approval rules before it can be applied. Kernel, bootloader, identity, permission, firewall, filesystem, network, and security-policy changes always require administrator approval.

## 5. Debugger and safe repair worker

AARI's debugger must fix *verified defects*, not rewrite arbitrary files because a model believes they look wrong.

1. Capture a minimal, sanitized compiler/test/runtime report.
2. Identify the affected project, file, symbol, build target, versions, and reproducible command.
3. Reproduce in a disposable worktree/container with bounded resources and no production credentials.
4. Rank the likely cause using deterministic signatures plus the diagnostic-triage model.
5. Ask the separately budgeted code-reasoning worker for a minimal patch and explanation.
6. Check that the patch touches only expected files/lines and does not weaken security controls.
7. Run formatter, compiler/type checker, static analysis, unit tests, targeted regression tests, and relevant integration tests.
8. Apply only reversible low-risk changes after all required tests pass. Require administrator review for system-level or security-sensitive changes.
9. Monitor; revert automatically if a defined regression signal appears.
10. Preserve the original, patch, logs, test results, model/rule versions, approvals, and final decision in a bounded audit record.

If the root cause is uncertain, a test cannot be run, or the patch fails, the correct outcome is **NO PATCH — REPORT EVIDENCE**.

## 6. Model tracks and research status

| Track | Purpose | Current research data | What it can claim |
|---|---|---|---|
| AARI-RDP-02 | CPU/RAM demand forecast for DSA | Google Borg 2011-2 trace, CC-BY-4.0; one shard previously processed | Research forecast only; earlier tree lost to persistence on 3/4 test metrics |
| AARI-SEC-01 | Rank vulnerable code samples and CWE risk | ayshajavd/code-security-vulnerability-dataset, 175,419 rows; card declares Apache-2.0 | Research-only until upstream per-record provenance/licence audit is complete |
| AARI-DBG-01 | Triage bug reports into 14 bug categories | stindardlogic/code-debugging-sft-50k, 50,000 examples; card declares Apache-2.0 and labels the data synthetic | Synthetic-data triage experiment; not proof of real-world fixes |
| Repair-worker evaluation | Verify real patch quality through tests | SWE-bench Verified (500 cases) and other benchmark candidates | Evaluation only; never train/test on overlapping instances |

Dataset registry, source provenance, and limitations are maintained in research/aari-intelligence/README.md. A public dataset card is evidence of the publisher's declared terms, not a substitute for auditing the licences of the code and projects represented inside an aggregated dataset. Do not ship a model trained on a dataset with unresolved rights into a product release.

## 7. Evaluation requirements

Do not collapse all capabilities into one "accuracy" number.

- **Resource predictor:** CPU and memory MAE/RMSE, baseline comparison, per-host/workload errors, prediction intervals, drift, latency, peak RSS, artifact size, and invalid-input fallback.
- **Security classifier:** per-class precision/recall/F1, macro-F1, PR-AUC, false-positive rate, false-negative review, language/source slices, duplicate leakage checks, and out-of-distribution behavior. A clean prediction is not a security certification.
- **Debugger:** issue-level task success, tests that failed before and pass after, unrelated tests still pass, patch scope, regression rate, revert rate, time-to-diagnosis, and human-review outcomes.
- **Orchestrator:** task completion under hard budgets, policy violations (must be zero in tests), recovery correctness, reproducibility, and audit completeness.

**99.99% accuracy is not an honest current claim or a universal acceptance metric.** Accuracy depends on the task, label quality, dataset distribution, and error costs. A 99.99% claim would require a clearly defined metric, very large representative independent test sets, confidence intervals, external review, and real-device/real-repository testing. Until then publish actual per-metric results and uncertainty.

## 8. Release gates

A model cannot control a production scheduler or security gate merely because its training job completed.

- **R0 — Research:** training, provenance review, and held-out evaluation only.
- **R1 — Shadow mode:** observe real Alphex telemetry/code changes; no enforcement or automated patching.
- **R2 — Advisory:** emit recommendations with evidence; operators decide.
- **R3 — Bounded automation:** low-risk, reversible changes in isolated worktrees, with successful test and rollback proof.
- **R4 — System integration:** external security review, target-device resource proof, drift monitoring, signed model/rule manifests, and recovery validation.

Current AARI resource compliance remains unproven on target hardware until the complete core is measured under load at no more than 128 MB RSS and 200 MB local state. Research-host memory measurements do not establish device compliance.

## 9. Immediate engineering order

1. Build and test the three CPU-only research tracks without granting them authority.
2. Audit data provenance and prevent duplicate/source leakage.
3. Benchmark the models against simple baselines and report per-class/per-target failures.
4. Implement deterministic DSA and security policy before allowing model output to influence execution.
5. Integrate an isolated repair worker and test-driven rollback path.
6. Run shadow-mode tests on real Alphex devices and workloads.
7. Promote only those components that meet their own release gates.

**Core principle:** AARI may be ambitious in analysis and planning, but it must remain conservative in authority. ML predicts; DSA plans; deterministic policy enforces; tests verify; rollback protects.
