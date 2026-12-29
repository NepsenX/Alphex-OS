# AARI High-End Acceptance Targets

**Status:** Target specification. None of these targets is achieved until a named device, workload build, benchmark and test report prove it.

## 1. AARI is not one model

AARI is the coordination layer. Its own process keeps the existing hard budget:

- RAM: at most 128 MB peak resident memory.
- Local package/state: at most 200 MB.
- CPU: may use the maximum CPU capacity allowed by host/device policy.
- GPU: none for the AARI core.

A large code model, model server, compiler, debugger, game or rendering process is a separate workload with a separate resource budget. It must never be silently counted inside the AARI core budget.

The intended architecture is:

AARI core -> DSA-1 analysis -> DSA-2 resource plan -> approved local/quantized/segmented/remote worker -> verification -> audit/rollback.

AARI can coordinate a much larger worker than itself, but it cannot magically compress the worker's real hardware requirements.

## 2. Model and game workload targets

### Around 1 million parameters

This is a small model by modern standards. Its raw weights alone are approximately:

- FP32: 4 MB decimal.
- FP16: 2 MB decimal.
- Ideal packed 4-bit: 0.5 MB decimal.

Tokenizer, runtime, activations, KV cache, context length and supporting libraries add memory. AARI should route it locally only after measuring the actual runtime's peak memory, storage, CPU latency and quality. Parameter count alone is not sufficient.

### Around 1 trillion parameters

A one-trillion-parameter dense model's raw weights alone are roughly:

- FP16: 2 TB decimal.
- Ideal 4-bit: 500 GB decimal.

Real deployments need additional memory for scales/metadata, runtime buffers, activations, KV cache and context. Mixture-of-experts routing, sharding and offload can alter active compute and memory profiles, but all expert weights still need to be stored somewhere when the model is available.

This cannot run inside AARI's 128 MB core or a normal single-device memory budget. DSA may select an explicitly verified multi-device/remote/sharded deployment if requirements, network, provider, security and user permission are satisfied. Otherwise it must return UNSUPPORTED or UNSUPPORTED_OR_UNKNOWN, not pretend it is running.

### Named high-end models

Names such as GPT-6.3 are treated as an unverified workload label until an actual provider/model card, API endpoint, version, context limit, pricing, data-use policy, availability and measured latency are supplied. Do not invent its specifications or claim that it is locally installed.

When a user-authorized provider supports the requested model, AARI may route to it as AUTHORIZED_REMOTE. Remote execution is not local execution, and it must honor data privacy, network, provider terms, rate limits and user consent.

### Large games with a minimum 1 FPS target

A game is not made runnable merely because AARI can divide its tasks. It needs a compatible executable/build, OS APIs, drivers, CPU/GPU features, memory, storage and rendering pipeline.

For a requested minimum of 1 measured frame per second, DSA requires a real benchmark for that exact game build, settings and device. Unknown measurements return UNSUPPORTED_OR_UNKNOWN; measured performance below 1 FPS returns UNSUPPORTED; measured performance at or above 1 FPS may pass the performance gate. This is only a technical minimum, not a claim that the game is enjoyable or otherwise fully compatible.

The workload manifest supports:
- minimum_fps with a device measurement keyed by benchmark_key.
- minimum_tokens_per_second with a device measurement keyed by model.

Never substitute a predicted number for a measured benchmark at final acceptance.

## 3. DSA acceptance tests

### DSA-1 — Data Science & Algorithms

- Verify source, licence, schema, timestamps, units and group identifiers.
- Reject duplicated/leaking or malformed training records.
- Produce baselines before complex models.
- Report per-target, per-language, per-device and per-workload metrics.
- Retain calibration, confidence and an explicit UNKNOWN path.
- Reject a model that worsens a critical metric even if aggregate accuracy improves.

### DSA-2 — Dynamic Segmentation Algorithm

- Read model metadata and measured device capabilities.
- Determine whether a workload is monolithic, sharded, streamable or independently segmentable.
- Respect dependencies and bounded input/output/memory/runtime/temp-storage.
- Checkpoint only verified results and recover after a worker/browser restart.
- Do not claim that chunking makes an indivisible model or game fit.
- Verify target FPS or tokens/second from measurements rather than estimates.

### Workload release gate

A workload is accepted only if its exact manifest and test evidence prove all required constraints. Missing values stay UNKNOWN. If capacity is insufficient, choose a verified smaller/quantized alternative, a user-authorized remote route, a queue, or an explicit unsupported result.

## 4. Defensive security target

AARI's security stack combines signed package/provenance verification, dependency/advisory checks, secret scanning, language-aware static checks, security ML ranking, deterministic policy and audit logging.

Security ML is one detector, not the security boundary. Evaluate separately using per-class recall/precision, PR-AUC, false-negative review, false-positive rate, language/source slices and out-of-distribution tests.

Confirmed high-risk or untrusted changes can be rejected or quarantined. Preserve the original. Do not silently delete arbitrary lines: legitimate administration or security code can look suspicious out of context. Security-sensitive changes always require review. The model cannot change its own security policy or grant itself privileges.

## 5. Extreme-debugging target

The current AARI-DBG-02 research track ranks an externally proposed repair against past repair pairs. It does not generate code or prove correctness.

The intended full repair loop is:

1. Capture a reproducible compiler/test/runtime failure.
2. Reproduce it in a disposable sandbox with no production credentials.
3. Inspect the project's code, dependency graph and diagnostic evidence.
4. Ask a separately budgeted high-capability code-reasoning worker to propose the smallest patch.
5. Use AARI-DBG-02 to rank candidate patches as a secondary signal.
6. Run formatter, compiler/type checker, static analysis, security checks, failing tests and regression tests.
7. Reject patches that modify unexpected files, weaken security, fail tests or lack rollback.
8. Apply low-risk reversible changes only after approval rules pass.
9. Require administrator review for kernel, bootloader, identity, permission, firewall, filesystem, network and service changes.
10. Record the original, patch, test evidence, model versions and rollback status.

If a bug cannot be reproduced or verified, the safe outcome is NO_PATCH — REPORT EVIDENCE. No debugger can guarantee it will solve every possible bug.

## 6. Training beyond the first baseline

Do not train forever without gates. Use finite, versioned runs:

1. Add a new dataset only after reviewing its exact licence, source lineage, privacy and benchmark overlap.
2. Store exact revision, download size, SHA-256, row counts and filtering rules.
3. Deduplicate and split by project/device/time before model selection.
4. Compare with a simple baseline and keep an untouched test set.
5. Repeat across multiple datasets and real Alphex hardware.
6. Promote only if critical metrics improve and no safety/regression gate fails.
7. Run shadow mode, then advisory mode, then bounded reversible automation.
8. Retrain when drift or new evidence justifies it; retain older known-good models for rollback.

More rows are not automatically better. Duplicated prompts, low-quality labels, synthetic artifacts, incompatible licences or contaminated test sets can make the model worse.

## 7. No false 99.99% claim

There is no single universal AARI accuracy number. The resource predictor, vulnerability classifier, patch ranker and workload router have different failure costs and metrics.

A 99.99% claim requires a precisely defined metric, very large independent representative tests, confidence intervals, external review, diverse languages/devices/workloads and ongoing production monitoring. Until that exists, publish measured results and limitations, not a target as if it were achieved.

**Acceptance principle:** ambitious capability; measured performance; explicit unknowns; minimal authority; reversible changes; verification before action.
