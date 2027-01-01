# Kernel direction

> **Direction update (2026-12-31):** New development targets the Alphex-owned
> Rust kernel in `kernel/alphex-kernel` and the plan in
> `docs/ALPHEX-MASTER-PLAN.md` (see ADR-0001/0002). The Linux integration notes
> below describe the legacy Linux-distribution prototype only.

# Linux kernel integration (legacy prototype)

Alphex uses the **Linux kernel** as its real kernel. The distribution package supplies kernel image, modules, firmware policy and security updates. Alphex does not maintain a second independent kernel and does not describe Rust user-space crates as a bootable kernel.

## Kernel responsibilities

Linux remains responsible for:
- CPU scheduling, process/thread lifecycle and memory management.
- Hardware drivers, interrupt handling and device discovery.
- Filesystems, block/network I/O and networking.
- User/kernel isolation, namespaces, cgroups, seccomp and LSM policy.

## Alphex additions

- Kernel configuration requirements live in kernel/configs/alphex-x86_64.fragment.
- ADI providers consume only documented and permission-checked Linux interfaces.
- UPUP validates observations and preserves missing data as Unknown.
- The Rust AI service is unprivileged and advisory. It does not execute in kernel context.

The configuration fragment is a desired-feature list, not proof that a kernel was built with those options. The build and release process must inspect the final kernel config and test each feature on hardware.

## Kernel update policy

Track the selected distribution's supported Linux kernel series and security advisories. Avoid long-lived private patches. Any custom patch must include upstream provenance, license review, a minimal diff, CI and hardware qualification.

## Compatibility

The Linux ABI is native. Wine and Waydroid are optional user-space runtimes with additional kernel/session requirements. A Linux kernel does not make Windows or Android APIs natively compatible by itself.
