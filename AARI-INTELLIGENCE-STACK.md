# Alphex ASI Intelligence Stack — AARI, DSA and UPUP

## Role in Alphex
Alphex is the operating-system foundation; it does not itself create ASI. AARI coordinates specialist intelligence services for workload analysis and planning. UPUP (Ultimate Processor Unit Program) supplies the hardware “glass”: validated, timestamped and device-attributed observations from ADI providers.

## Stack
1. **ADI providers:** read-only device telemetry from supported CPU, GPU, NPU, memory, storage, network and interconnect hardware.
2. **UPUP / Co-Model:** validates and normalizes observations; runs user-mode specialist estimators; emits short-lived, model-attributed advisory hints.
3. **DSA-1:** audits telemetry freshness, consistency, workload context, prediction confidence and out-of-distribution conditions.
4. **AARI:** coordinates CPU, memory, accelerator, storage and network estimates into a workload-level resource view.
5. **DSA-2:** forms dependency-aware, bounded workload segments and proposes placement/checkpoint plans; verifies returned results.
6. **Kernel:** authoritative policy, capability, isolation, quota and scheduling enforcement. It may reject every hint.

## Specialist model tracks
Keep separate targets and model cards for CPU demand, scheduling latency, memory working set/bandwidth, accelerator utilization/queue, storage/network throughput and thermal/power health. Each needs explicit horizon and units, true target labels, grouped temporal splits, baseline, calibration and drift monitoring.

## 1B+ training rule
The research target is at least 1B unique, valid, deduplicated and target-labelled observations for each specialist corpus being claimed. A raw count, token count, synthetic replay or unlabelled time series cannot substitute for usable labels. Evidence and data rights must pass research/upup-1b/verify_manifest.py before training. The included trainer is a bounded-memory single-host reference, not a cluster training fabric.

## Safe execution lifecycle
Observation -> Validation -> Specialist estimate -> DSA-1 audit -> AARI coordination -> DSA-2 bounded plan -> Kernel policy check -> Execution -> Verification -> Audit/checkpoint.

ML does not grant privileges, modify firmware, write hardware control registers, load drivers or change kernel policy. Missing or stale observations fall back to conservative deterministic policy.

## Current status
AARI/DSA documents and research prototypes exist. UPUP v1 C contract/validators exist. Live ADI providers, observation transport, specialist production models, kernel integration and actual 1B+ training are not complete. The former tiny governor remains a synthetic smoke-test only.
