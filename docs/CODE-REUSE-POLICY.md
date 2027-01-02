# Alphex Source Reuse and Licensing Policy

## Purpose

Alphex can learn from and reuse appropriate open-source components without pretending that every component is portable or license-free.

## Track scope (ADR-0004 / ADR-0005)

- **Track A — Native Rust kernel prototype:** the long-term target kernel is an independently designed and implemented kernel. Linux-origin source may only be reused selectively after the review below; Track A is not a Linux distribution. See [`adr/0001-own-kernel.md`](adr/0001-own-kernel.md) and [`adr/0002-hybrid-capability-kernel.md`](adr/0002-hybrid-capability-kernel.md).
- **Track B — Alphex on Linux (product track):** intentionally reuses the Linux kernel, Debian userspace and GPL-licensed ecosystem components under their own licenses. Track B must preserve upstream licensing/attribution, ship license notices and source where required, and record exact kernel/package provenance in the SBOM per [`adr/0005-linux-kernel-customization-policy.md`](adr/0005-linux-kernel-customization-policy.md). Track B does not claim an Alphex-owned kernel.

## Linux source

The Linux kernel is licensed GPL-2.0-only as a whole, with an explicit syscall exception. Individual files must be checked for their own SPDX identifier and dependencies. Any Linux-origin source copied or adapted into Alphex-owned code (including Track A kernel code) must have its origin, copyright notices, license, modifications and distribution obligations recorded. Track B's use of the unmodified or configured Linux kernel package and Debian userspace is distribution reuse and must still ship license/source compliance material.

Official references:
- Linux kernel licensing rules: https://docs.kernel.org/process/license-rules.html
- Linux kernel ABI documentation: https://docs.kernel.org/admin-guide/abi.html
- Linux driver interface stability explanation: https://docs.kernel.org/process/stable-api-nonsense.html

## Import checklist

No file is imported into Alphex-owned source trees until the maintainer records:

- Component name and original repository.
- Exact upstream commit or release.
- Source file paths and SPDX identifiers.
- Copyright and attribution notices.
- Dependency/license compatibility review.
- Modifications made for Alphex.
- Build and test instructions.
- Security owner and update strategy.

For Track B distribution packages and pinned kernels, the equivalent record is the package manifest/SBOM, pinned version, mirror/suite snapshot and license review.

## Reuse categories

1. **Portable libraries and algorithms:** preferred where license and dependencies permit.
2. **User-space utilities and libraries:** may be ported where their system-call and libc assumptions can be met.
3. **Kernel algorithms:** may be adapted after license review and interface redesign (Track A); Track B keeps Linux kernel changes minimal and follows ADR-0005.
4. **Linux drivers:** not directly portable into Track A; require ADI ports or compatibility adapters. Track B uses the Linux kernel's drivers and hardware support directly.
5. **Linux user-space ABI definitions:** may inform the Track A Linux compatibility implementation. ABI compatibility is not the same as linking Linux kernel internals.

## No false attribution

Alphex must not claim it invented reused upstream code. The project must preserve required notices, publish source where the license requires it and identify upstream components in its software bill of materials. Track B release labels must say "Alphex on Linux" and name the Linux kernel version; only Track A artifacts may be labeled with the native Alphex kernel.
