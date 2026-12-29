<div align="center">

<img src="assets/banner.png" alt="Alphex-OS" width="100%" />

<img src="https://content.nepsenx.us.ci/public/alphex-os-logo.png" alt="Alphex-OS Logo" width="112" />

# Alphex-OS

### One adaptive core. Three execution environments.

**A Linux-based operating-system family with a shared intelligence layer for Desktop, Mobile integration and browser-hosted peer nodes.**

[![Stage](https://img.shields.io/badge/Stage-Architecture%20%2B%20Prototype-0F766E?style=for-the-badge)](ARCHITECTURE.md)
[![Kernel](https://img.shields.io/badge/Kernel-Linux%20LTS%20candidate-2563EB?style=for-the-badge)](kernel/README.md)

</div>

---

> [!IMPORTANT]
> **Development status:** Alphex-OS is in architecture and early prototype development. This repository does not yet contain a bootable ISO, installer, complete root filesystem, Android port or production browser peer network. The diagrams describe the target design, not released functionality.

## What Alphex is building

Alphex is designed around one portable intelligence and workload layer, adapted to the lifecycle and capabilities of each platform.

| Target | Implementation | Role |
|---|---|---|
| **Alphex Desktop OS** | Native Linux kernel, minimal Linux user space and lightweight desktop | First bootable OS target; runs AARI, Oracus and native Co-Model |
| **Alphex Mobile** | Initial Android integration using supported platform APIs; device-specific native ports later | Mobile interface and peer node with shared AARI/Co-Model contracts |
| **Alphex Server OS** | Alphex Server OS runtime hosted inside the browser Service Worker (SW) | Runs its server-side OS logic within the SW execution environment. P2P is a separate networking capability; it does not create or define the Server OS. |

These are related targets, not one binary that can boot unchanged on a PC, every phone and inside a browser.

## Core architecture

- **Linux kernel:** hardware, memory, processes, scheduling, drivers and security boundaries for native Alphex OS builds.
- **AARI (Alphex Adaptive Resource Intelligence):** the ML-led intelligence layer for resource prediction, dual DSA control, diagnostics coordination, defensive code filtering, health monitoring and rollback coordination.
- **2DSA (Dual DSA):** two coordinated engines under AARI ML control: **DSA-1 — Data Science & Algorithms** analyses telemetry, discovers patterns, selects/evaluates models and produces resource estimates; **DSA-2 — Dynamic Segmentation Algorithm** uses those estimates to divide workloads into bounded segments, schedule them, checkpoint and recover.
- **Co-Model:** model/data runtime integrated directly through native or browser-specific adapters. No Blackhole SW layer is required.
- **Oracus:** user-facing agent/application managed by the platform.
- **VCloud:** browser Service Worker-based workspace/runtime component. It is not a VPS, physical server or conventional virtual machine.
- **P2P networking:** a separate optional communication layer between online Alphex instances. It may connect nodes that run Alphex Server OS, but the Server OS itself runs inside the SW and is not constructed or created by P2P.

See **[ARCHITECTURE.md](ARCHITECTURE.md)** for platform diagrams, runtime boundaries, AARI, the two DSA engines, security model, resource budget and roadmap.

For AARI's measured model/workload targets—including large model routing, a minimum 1 FPS benchmark gate, security and test-driven repair—see **[AARI-HIGH-END-ACCEPTANCE.md](AARI-HIGH-END-ACCEPTANCE.md)** and **[AARI-INTELLIGENCE-STACK.md](AARI-INTELLIGENCE-STACK.md)**.

## AARI resource target

The strict budget applies to the **AARI core process**, not the whole operating system:

| Resource | Target |
|---|---:|
| AARI peak resident memory | 128 MB maximum |
| AARI local package/state | 200 MB |
| CPU allocation | May use the maximum CPU capacity permitted by the host/device; no fixed 0.1-CPU ceiling or GPU |
| GPU | None |

A Linux kernel, complete desktop, Android framework or full browser cannot fit inside 128 MB. CPU use may scale up to the maximum available CPU capacity permitted by host/device policy. There is no fixed 0.1-CPU ceiling. No GPU is used. Helper tools such as compilers and test runners have separately measured budgets. All resource claims must be measured.

## Repository map

| Path | Purpose |
|---|---|
| `kernel/configs/` | Modular candidate Linux kernel configuration fragments |
| `kernel/scripts/build-alphex-kernel.sh` | Early kernel build blueprint; not yet a complete image builder |
| `engine/alphex_ml_governor.c` | Tiny C resource-pressure model demonstration |
| `engine/alphex_stream.c` | C disk-backed tiled-streaming demonstration |
| `engine/alphex_stream.py` | Python reference demonstration |
| `AARI-5H-AGENT-BRIEF.md` | One five-hour Arena Agent mission: build a verified AARI resource-telemetry dataset and train/evaluate one compact predictor |
| `ENGINE-AUDIT.md` | Initial source review, gaps and engineering priorities |

## Kernel direction

Alphex will use an upstream Linux Longterm Support baseline selected against the supported hardware matrix. Configuration fragments must be validated against the exact pinned kernel revision and measured on target devices. No experimental patch is accepted solely because it looks faster in another distribution.

- [Kernel configuration blueprint](kernel/README.md)
- [Linux kernel releases](https://www.kernel.org/category/releases.html)
- [Linux kernel documentation](https://docs.kernel.org/)

## Development roadmap

1. **Architecture lock:** choose the first desktop hardware target, kernel revision and rootfs strategy.
2. **Native prototype:** build a reproducible bootable x86_64 image with a minimal user space.
3. **AARI core:** telemetry, safe policy gate, DSA, audit log and measured resource limits.
4. **Co-Model + Oracus:** native integration and bounded workload management.
5. **Repair sandbox:** diagnosis, minimal patch, tests, approval and rollback.
6. **Browser peer runtime:** Service Worker lifecycle, restart-safe browser state and P2P connection bootstrap.
7. **Mobile integration:** Android application/node using the stable portable contracts.
8. **Hardening and release:** signed images, security updates, recovery path and supported-device matrix.

## Contributing

Architecture proposals, hardware reports, kernel configuration evidence, reproducible benchmarks and verified upstream bug-fix references are welcome.

Before proposing a kernel or system patch, include its upstream source, affected versions, licence, compatibility evidence, tests and rollback plan. Do not copy or automatically apply an upstream patch without checking its licence and validating it against the selected Alphex baseline.

## Maintainer

Created and maintained by [@NepsenX](https://github.com/NepsenX).

---

**Built for longevity. Engineered for constrained devices. Designed to work across platforms.**
