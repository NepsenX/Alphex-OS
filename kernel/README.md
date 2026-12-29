# Alphex-Kernel

> A modular Linux LTS configuration and validation project for supported Alphex hardware.

Alphex-Kernel is based on upstream Linux. It does not attempt to invent a new kernel. The repository contains configuration fragments and a reference build script; they are **not yet a validated production kernel or downloadable image**.

## Configuration fragments

| Part | File | Intent | Validation required |
|---|---|---|---|
| 1 | `01-minimal-core.config` | Modules, cgroups v2 and minimal core settings | Check exact target architecture and Kconfig support |
| 2 | `02-memory-efficiency.config` | MGLRU, zram/zswap, PSI and reclaim-related options | Benchmark combinations; do not assume every feature improves every device |
| 3 | `03-scheduler-latency.config` | Preemption, timer and CPU-frequency options | Compare latency, throughput and power on target hardware |
| 4 | `04-storage-io.config` | Block I/O schedulers and filesystems | Select per storage controller and filesystem |
| 5 | `05-security-trim.config` | Kernel hardening and access-control frameworks | Confirm dependencies and security profile |
| 6 | `06-drivers-hardware.config` | Graphics, network, storage, USB and audio drivers | Split into x86_64 / ARM64 and device-specific profiles |
| 7 | `07-kspp-hardening.config` | Additional KSPP-inspired hardening options | Validate symbol availability and overhead on the pinned kernel |

Do not enable all experimental or optional features by default. In particular, memory compression, page deduplication, transparent huge pages and hardening options must be benchmarked as individual profile changes and as combinations.

## Build requirements

The current script is an early reference blueprint. Before production use it needs:

- a pinned upstream Linux commit/tag;
- explicit `ARCH` and optional `CROSS_COMPILE` support;
- a validated `--jobs N` build limit instead of unrestricted `nproc`;
- Kconfig-fragment validation and a saved resolved `.config`;
- recorded compiler/tool versions and source revision;
- reproducible output, package/signing steps and recovery image;
- CI tests for the supported architectures.

Build on a development or CI machine. AARI's 0.1-CPU runtime quota is not a kernel-build target.

## Safe workflow

```bash
# Inspect the current blueprint only
./kernel/scripts/build-alphex-kernel.sh --dry-run

# Build only after selecting and reviewing an exact upstream Linux source tree
./kernel/scripts/build-alphex-kernel.sh --source ./linux-lts
```

Do not install an unverified kernel on a primary device. Test first in a disposable VM or spare supported device, preserve a known-good boot entry and confirm recovery.

## Upstream references

- Linux kernel: https://github.com/torvalds/linux
- Kernel docs: https://docs.kernel.org/
- Kernel releases / LTS status: https://www.kernel.org/category/releases.html
- Buildroot: https://github.com/buildroot/buildroot
- Yocto / OpenEmbedded: https://www.yoctoproject.org/

## Status

The fragments and build script are under active evaluation. A config is not considered supported until CI confirms it against the pinned source and hardware testing records the actual result.
