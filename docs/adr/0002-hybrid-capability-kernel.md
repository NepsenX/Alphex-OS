# ADR-0002: Capability-based hybrid kernel with user-space services

**Status:** Accepted for new development
**Date:** 2026-12-31

## Context

A pure microkernel-first approach increases early IPC/driver complexity. A traditional monolithic kernel makes least-privilege isolation and untrusted drivers harder. Alphex needs low footprint, strong isolation and measurable performance.

## Decision

Use a capability-based hybrid kernel:

- privileged core owns memory, scheduling, interrupts, IPC primitives, capability checks and audit;
- non-critical subsystems (network stack, filesystem, P2P, AARI, compatibility layers) run as user-space services with explicit capabilities;
- drivers start as trusted kernel components for QEMU bring-up and move to user-space services where practical;
- all cross-boundary interfaces are documented, versioned and tested.

## Consequences

- Fast boot path and deterministic core; services can fail without kernel panic.
- Capability tables, IPC and revocation need rigorous tests.
- Boundary contracts must be stable before parallel implementation.

## Acceptance evidence

- Capability grant/revoke tests.
- Syscall pointer validation tests.
- User-space service crash does not panic the kernel.
