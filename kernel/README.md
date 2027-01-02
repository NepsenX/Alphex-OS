# Kernel direction (dual-track)

Per [ADR-0004](../docs/adr/0004-dual-track-product-strategy.md), the repository
has two explicitly separate tracks:

- **Track A — Native Rust kernel prototype (M9, QEMU-verified):**
  `kernel/alphex-kernel` (host-tested `no_std` primitives, 143 tests),
  `kernel/alphex-boot` (M9 Multiboot1/QEMU bring-up image, serial console
  only, fixed tasks, volatile RAMFS, no drivers/UEFI/physical hardware), the
  native syscall ABI in `kernel/abi/syscall.md`, and the long-term K10–K20
  plan in [`docs/SUPER-OS-ROADMAP.md`](../docs/SUPER-OS-ROADMAP.md) /
  [`docs/ALPHEX-MASTER-PLAN.md`](../docs/ALPHEX-MASTER-PLAN.md). Only Track A
  may claim an Alphex-owned kernel; it is not a daily driver.
- **Track B — Alphex on Linux (product track):** reuses the Linux kernel and
  Debian userspace under [ADR-0005](../docs/adr/0005-linux-kernel-customization-policy.md).
  The Linux kernel integration notes below describe Track B. Track B does not
  own a kernel, its rootfs build is currently blocked on this host, and it has
  no bootable installer/disk image yet; see
  [`docs/TRACK-B-LINUX-HIGH-END.md`](../docs/TRACK-B-LINUX-HIGH-END.md).

Verified state: [`docs/IMPLEMENTATION-STATUS.md`](../docs/IMPLEMENTATION-STATUS.md).
Sprint plan: [`docs/SPRINT-7DAY-A-B.md`](../docs/SPRINT-7DAY-A-B.md).

# Track B — Linux kernel integration (Alphex on Linux)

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
