# ADR-0004: Dual-track native kernel + Linux-based product strategy

**Status:** Accepted
**Date:** 2027-01-02

## Context

Alphex has two distinct goals that must not be conflated:

1. Own a Rust kernel, boot flow, native ABI, scheduler, capability model and
   Blood policy enforcement (Track A, "native kernel").
2. Deliver a usable high-end operating system for coding, authorized security
   work, gaming, daily work and local AI workloads as soon as practical
   (Track B, "Linux-based Alphex product").

The M9 native kernel is a small QEMU-verified bring-up prototype with fixed
tasks, a volatile RAMFS, no network/GPU/storage drivers, no general process
creation and no external audit. It cannot become a daily-driver OS in a short
sprint. The repository also contains a Linux-distribution track
(`scripts/build-alphex-rootfs.sh`, `packaging/`, desktop/server apps) that can
reuse the Linux kernel, drivers and package ecosystem.

## Decision

Pursue both tracks in parallel under separate labels and repositories paths:

- **Track A — Native Alphex kernel:** continue `kernel/alphex-boot`,
  `kernel/alphex-kernel`, `alphex-abi`, `alphex-kernel-core` and the K10–K20
  roadmap in `docs/SUPER-OS-ROADMAP.md`. It is the only track that may claim
  an Alphex-owned kernel.
- **Track B — Linux-based Alphex product:** continue the Debian/Linux rootfs,
  Rust desktop/server services, Blood tooling and packaging under the
  existing scripts and docs. It reuses the Linux kernel and must explicitly
  state that fact.
- Share components only where interfaces are stable and tested (for example
  `alphex-abi`/Blood/crypto crates), without pretending host-tested models are
  integrated kernel subsystems.
- No reachitecture shortcut may move AI/LLM services into kernel authority.
  Blood policy remains deterministic and human-auditable.

## Consequences

- Positive: Track B can reach real users sooner with proven drivers and
  applications; Track A can progress without blocking product delivery.
- Cost: two build/release/test pipelines and clear artifact labeling are
  required. Track B inherits Debian/Linux security update and licensing
  obligations; Track A still needs years of kernel, driver, hardware and
  security work.
- User-facing wording must always name the kernel: "Alphex on Linux" for
  Track B artifacts and "Alphex native kernel (prototype)" for Track A.
- A 7-day sprint can only produce groundwork and small verified increments,
  not a high-end OS. See `docs/SPRINT-7DAY-A-B.md`.

## Acceptance evidence

- Track A: reproducible kernel build and QEMU boot log (already M9), plus
  K10 execution-foundation evidence when completed.
- Track B: reproducible rootfs image, bootable installer/disk image and a
  smoke-tested desktop/server session on named hardware; none of these are
  claimed complete yet.
- No release or documentation may claim "own kernel" for Track B or
  "daily-driver/high-end OS" for Track A until its acceptance gates pass.
