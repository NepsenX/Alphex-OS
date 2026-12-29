# Alphex Kernel

Alphex uses an upstream Linux kernel for native Desktop OS and Server OS builds. It does not claim to have a new kernel implementation. The current repository contains candidate configuration fragments and a bounded reference build script, not a validated production kernel or bootable OS image.

## Configuration fragments

| Part | File | Intent | Validation required |
|---|---|---|---|
| 1 | 01-minimal-core.config | Modules, cgroups v2 and minimal core settings | Exact architecture and Kconfig support |
| 2 | 02-memory-efficiency.config | Memory management and reclaim options | Benchmark every option and combination |
| 3 | 03-scheduler-latency.config | Preemption, timers and CPU frequency | Measure latency, throughput and power |
| 4 | 04-storage-io.config | Block I/O schedulers and filesystems | Select for the actual storage controller |
| 5 | 05-security-trim.config | Kernel hardening and access control | Confirm dependencies and security profile |
| 6 | 06-drivers-hardware.config | Graphics, network, storage, USB and audio | Validate for each target device |
| 7 | 07-kspp-hardening.config | Additional KSPP-inspired options | Validate symbols and overhead |

Do not enable every optional feature by default. Memory compression, page deduplication, transparent huge pages and scheduler changes must be measured before becoming release defaults.

## Bounded build script

The build script requires a caller-supplied, reviewed Linux source tree. It defaults to two parallel jobs and does not use unrestricted nproc.

    ./kernel/scripts/build-alphex-kernel.sh --dry-run
    ./kernel/scripts/build-alphex-kernel.sh --source ./linux-lts --jobs 2

The script builds a kernel but does not create a root filesystem, bootloader, installer or recovery image. It does not install the kernel.

## Resource targets

The Alphex 1.0 Foundation target is 128 MiB RAM, 200 MiB native image/storage and no required GPU. These are design targets, not proof of a complete bootable OS. AARI has a separate process budget. Docker's memory limit is a user-space test, not native kernel certification.

## Safe workflow

Build on a development machine or CI runner. Pin the exact upstream Linux revision, validate Kconfig symbols, save the resolved configuration, build with an explicit job limit and test in a disposable VM or spare device. Preserve a known-good boot entry before installation.

## Upstream references

- Linux kernel: https://github.com/torvalds/linux
- Kernel documentation: https://docs.kernel.org/
- Kernel releases: https://www.kernel.org/category/releases.html
- Buildroot: https://buildroot.org/
- Yocto: https://www.yoctoproject.org/

## Status

No kernel configuration is production-supported until CI validates it against the pinned source and real target-device tests record the results.
