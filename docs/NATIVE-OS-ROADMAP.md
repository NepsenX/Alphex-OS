# Alphex Native OS Roadmap — ASI Edition

## M0 — Source-of-truth and contracts
Keep one main branch, one independent kernel plan, two editions, documented Linux-source provenance and testable UPUP contracts. **Current focus.**

## M1 — Real boot proof
x86_64 UEFI boot in QEMU; serial log, panic path, validated memory map and reproducible image build.

## M2 — Kernel foundations
Physical page allocator, virtual memory, interrupt/exception dispatch, timer, task/thread lifecycle, scheduler, capability handles and bounded IPC.

## M3 — Minimal isolated service graph
Enter user mode, load one trusted service, add driver-provider boundary and service restart/failure containment. Build a simple native ABI.

## M4 — UPUP / Co-Model data plane
Implement QEMU telemetry provider first; sequence-safe observation ring buffer; stale-data handling; CPU/memory providers; record/replay tests; then real hardware ADI providers. UPUP stays user-mode and advisory.

## M5 — ASI execution primitives
Workload envelopes, checkpoint/restart, model/runtime process isolation, accelerator discovery and bounded orchestration. Add AARI/DSA only after deterministic policy and test harnesses exist.

## M6 — Server edition
Multi-node identity, authenticated control plane, telemetry aggregation, job placement, storage/checkpoint services and recovery.

## M7 — Desktop edition
Native compositor/window manager, observation workbench, simulation/diagnostic panels and operator governance interface.

## M8 — Specialist ML qualification
Build target-specific, licensed and deduplicated corpora; grouped temporal holdouts; 1B+ target-labelled observations where available; compare against persistence and heuristics; calibrate uncertainty; measure drift. No model is promoted without reproducible held-out gains.

## M9 — Hardware expansion and hardening
Broaden CPU/GPU/NPU/accelerator and architecture support, formal threat modelling, fuzzing, recovery, update signing and measured performance.

Milestones are not claims of completion. Each requires a boot log, test evidence, supported-hardware list and measured acceptance report.
