# ADR-0005: Linux kernel customization policy for Track B

**Status:** Accepted
**Date:** 2027-01-02

## Context

Track B uses the Linux kernel as the production kernel for a usable Alphex
desktop/server OS. We need a clear boundary between legitimate configuration/
integration work and unsafe or dishonest "super kernel" claims.

## Decision

1. Use a security-maintained Linux kernel (distribution kernel or pinned
   upstream LTS/stable) with a small, reviewable configuration fragment and
   patch set. Record exact source, version, config and build provenance in
   the SBOM.
2. Keep required feature intent in `kernel/configs/alphex-x86_64.fragment`.
   Verify the options in the actual built kernel (`CONFIG_*` in
   `/proc/config.gz` or `/boot/config-*`); a fragment file alone is not
   evidence.
3. Any out-of-tree patch must document requirement, provenance/license,
   tests, rollback and (if performance-related) paired benchmarks. No
   unmeasured "optimization" or disabled security mitigation.
4. Do not call Track B an Alphex-owned kernel. Release labels must say
   "Alphex on Linux" (or equivalent) and name the Linux kernel version.
5. Do not move AI/LLM/agent authority into the kernel. Blood policy and
   kernel controls enforce permissions deterministically; models propose only.
6. Prefer upstream/open drivers; proprietary GPU drivers are optional,
   clearly labeled profiles with license/secure-boot trade-offs.

## Consequences

- Lower maintenance burden and faster hardware/security coverage than a new
  kernel; upstream security updates remain essential.
- Alphex differentiates through integration, policy, profiles, hardening,
  reproducibility and honest qualification — not by renaming Linux.
- The native kernel (Track A) stays a separate labeled R&D track.

## Acceptance evidence

- `scripts/check-linux-build.sh` preflight report.
- Rootfs/disk image build able to show the actual embedded kernel config.
- Benchmarks comparing any kernel customization against stock baseline on
  named hardware; security review before release.
