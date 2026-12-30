# Alphex — ASI-Native OS Principles

Alphex is an independent operating system designed as a compute, memory, communication, orchestration and execution foundation for advanced autonomous intelligence. ASI is a long-term target, not a capability currently delivered by this repository.

## Exactly two editions

- **Alphex Desktop:** visual ASI workstation for runtime observation, experiments, simulation, diagnostics and operator inspection.
- **Alphex Server:** headless execution fabric for multi-node compute, accelerator scheduling, telemetry, shared runtimes, checkpointing and recovery.

They share one kernel, native ABI, ADI, UPUP, policy model and system services. There is no Mobile edition.

## Architecture rule

Alphex owns its boot flow, kernel core, native ABI, scheduler, IPC, capability enforcement and driver interface. Linux-origin code may be reused selectively after source-file licensing, provenance and portability review. Alphex is not a Linux-kernel distribution. Linux applications are handled by a separate compatibility subsystem.

## Intelligence rule

Specialist ML estimates demand and proposes options. Deterministic algorithms plan and verify. Kernel policy alone enforces permissions and hard resource limits. Every autonomous action is bounded, observable, auditable and recoverable. Models cannot grant capabilities or self-promote into privileged code.

## Engineering rule

Measure named workloads on named hardware. Unknown inputs remain unknown. Never equate an architecture document or container UI preview with a bootable OS. Never claim that 1B training occurred without verified data provenance, run logs, hardware/compute details and held-out evaluation.
