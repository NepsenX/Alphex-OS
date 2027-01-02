# Alphex — ASI-Native OS Principles

Alphex is a long-term operating-system project for advanced autonomous intelligence. ASI is a long-term target, not a capability currently delivered by this repository.

## Track scope (ADR-0004)

Alphex runs two separately labeled tracks; these principles must be read per track and never conflated:

- **Track A — Native Rust kernel prototype (M9, QEMU-verified):** the long-term path that aims to own its boot flow, kernel core, native ABI, scheduler, IPC, capability enforcement and driver interface. Today it is a tiny QEMU/GRUB bring-up prototype (serial console, fixed tasks, volatile RAMFS, no drivers, no UEFI or physical-hardware testing), not a daily driver. Only Track A can claim an Alphex-owned kernel.
- **Track B — Alphex on Linux (product track):** the near-term product path that reuses the Linux kernel and Debian userspace under [ADR-0005](adr/0005-linux-kernel-customization-policy.md). It does **not** own a kernel and must be labeled "Alphex on Linux". Its rootfs build is currently blocked on this host and it has no bootable installer/disk image yet. See [`TRACK-B-LINUX-HIGH-END.md`](TRACK-B-LINUX-HIGH-END.md).

Verified state: [`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md). High-end OS gap analysis: [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md). Sprint plan: [`SPRINT-7DAY-A-B.md`](SPRINT-7DAY-A-B.md).

## Exactly two editions (both tracks)

- **Alphex Desktop:** visual workstation for runtime observation, experiments, simulation, diagnostics and operator inspection.
- **Alphex Server:** headless execution host for workloads, telemetry, shared runtimes and recovery.

They share one kernel baseline within each track (Track A native kernel; Track B Linux kernel), plus ADI, UPUP, policy model and system services. There is no Mobile edition.

## Architecture rule

For **Track A**, the target is that Alphex owns its boot flow, kernel core, native ABI, scheduler, IPC, capability enforcement and driver interface. Linux-origin code may be reused selectively after source-file licensing, provenance and portability review. Track A is not a Linux-kernel distribution; Linux applications would be handled by a separate compatibility subsystem.

For **Track B**, Alphex intentionally does not own the kernel: it uses a security-maintained Linux kernel with a small, reviewable configuration/patch policy and differentiates through integration, Blood policy, profiles, hardening, reproducibility and honest qualification. Track B must not be described as an Alphex-owned kernel or a "super kernel". Track B may reuse Alphex crates and Linux/Debian components under their own licenses as described in [`CODE-REUSE-POLICY.md`](CODE-REUSE-POLICY.md).

## Intelligence rule

Specialist ML estimates demand and proposes options. Deterministic algorithms plan and verify. Kernel policy alone enforces permissions and hard resource limits. Every autonomous action is bounded, observable, auditable and recoverable. Models cannot grant capabilities or self-promote into privileged code. This applies to both tracks; Track B never moves AI/LLM authority into the Linux kernel.

## Engineering rule

Measure named workloads on named hardware. Unknown inputs remain unknown. Never equate an architecture document, a host-tested model, a container UI preview or a QEMU serial boot with a usable/bootable high-end OS. Never claim that 1B training occurred without verified data provenance, run logs, hardware/compute details and held-out evaluation.
