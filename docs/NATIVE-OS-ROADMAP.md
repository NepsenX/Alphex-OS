# Alphex OS roadmap — Linux distribution (Track B historical roadmap)

> **Track scope — Track B / Alphex on Linux historical roadmap.** Milestones
> M0–M9 in this file are **Linux-distribution milestones for Track B**
> (Alphex on Linux, reusing the Linux kernel under
> [ADR-0005](adr/0005-linux-kernel-customization-policy.md)). They are
> **separate** from the native-kernel milestones of the same names (M8/M9/etc.)
> in `docs/ALPHEX-MASTER-PLAN.md`, `docs/IMPLEMENTATION-STATUS.md` and
> `kernel/alphex-boot/BOOT-TEST.md`, which belong to **Track A — native Rust
> kernel prototype**. Do not conflate the two numbering schemes.
>
> Current strategy: [ADR-0004](adr/0004-dual-track-product-strategy.md)
> (dual-track). Honest high-end gap and staged program:
> [`SUPER-OS-ROADMAP.md`](SUPER-OS-ROADMAP.md). Track B plan/build state:
> [`TRACK-B-LINUX-HIGH-END.md`](TRACK-B-LINUX-HIGH-END.md). Verified current
> state: [`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md) and
> [`ALPHEX-RELEASE-STATUS.md`](ALPHEX-RELEASE-STATUS.md). This roadmap is
> historical/planning material: none of its milestones is certified complete;
> in particular no bootable image/installer exists yet.

## M0 — Linux base and source of truth
Use the distribution-supplied Linux kernel. Maintain two editions (Desktop and Server), one shared Rust service workspace, kernel configuration requirements, package manifest and reproducible build metadata.

## M1 — Build a real root filesystem
Build the Debian-based rootfs archive, include Linux kernel packages, systemd, networking, security defaults, Desktop or Server profiles, Blood CLI and Alphex system services. Verify package provenance and repeatable output.

## M2 — Kernel integration
Test the required cgroups, namespaces, seccomp, overlay filesystem and optional Binder kernel configuration on supported x86_64 and ARM64 hardware. Keep a small, reviewable kernel patch set only when upstream configuration cannot provide the required behavior.

## M3 — ADI and UPUP telemetry
Extend the existing Linux procfs CPU/memory provider. Add explicit, permission-aware providers for storage, GPU and accelerator telemetry. Use validation, timestamps, stale-data handling, record/replay tests and hardware qualification.

## M4 — AI advisory service
Connect measured ADI observations to the Rust AI runtime. Start with bounded workload forecasts and recommendations. Train only on licensed, target-labelled datasets; evaluate against simple baselines and grouped temporal holdouts. AI never receives privileged authority.

## M5 — Blood system language and secure updates
Version the language and CLI, publish signed manifests, keep release private keys offline, stage atomic updates, then implement A/B boot slots and prove rollback before activation is enabled.

## M6 — Application compatibility
Native Linux packages first; add Wine for selected Windows apps and Waydroid for Android only on qualified kernels/sessions. Build a per-app test matrix. macOS remains experimental and must not be marketed as universal.

## M7 — Blood Browser and Desktop
Harden the platform WebView, add tab/profile/download/permission management, and evolve the Alphex control surface into a complete desktop session. Keep the native engine and security updates attributable to their upstream maintainers.

## M8 — Server qualification
Add authenticated management, measured workload isolation, checkpointing, observability and recovery. Verify resource controls through Linux cgroups and namespaces.

## M9 — Release qualification
Produce signed bootable disk/installer images for supported hardware, secure boot policy, update rollback, SBOMs, reproducible build evidence, installer tests and hardware compatibility reports.

A rootfs archive, a graphical preview or a successful Rust test suite is not evidence of a complete bootable operating system. Each milestone requires a reproducible artifact and acceptance evidence.
