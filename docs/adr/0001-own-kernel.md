# ADR-0001: Build an Alphex-owned kernel instead of a Linux distribution

**Status:** Accepted for new development
**Date:** 2026-12-31

## Context

The earlier Alphex prototype used the distribution-supplied Linux kernel and focused on user-space tooling. The product direction now requires Alphex to own its boot flow, kernel core, ABI, scheduler, IPC, capability model and driver interface.

## Decision

Alphex will develop its own Rust kernel (`alphex-kernel`) with a native ABI and Blood policy enforcement. Existing Linux-based prototype files stay for reference/compatibility work until native milestones replace them. Linux application compatibility is a separate optional subsystem, not the kernel identity.

## Consequences

- Positive: full control over security model, footprint, scheduling and policy integration.
- Cost: boot, drivers, filesystem and ABI must be built and qualified incrementally.
- No superiority claim is permitted until measured evidence exists.
- x86_64/QEMU is the first target; aarch64 follows.

## Acceptance evidence

- Bootable QEMU image using Alphex kernel.
- Syscall/capability ABI tests.
- Signed boot chain and Blood policy validation.
