<div align="center">

<img src="assets/banner.png" alt="Alphex-OS" width="100%" />

<img src="https://content.nepsenx.us.ci/public/alphex-os-logo.png" alt="Alphex-OS Logo" width="112" />

# Alphex-OS

### Alphex OS 1.0 Foundation — one core, two editions, CPU-first design

**Desktop is visual. Server is headless. Both share the same Alphex core.**

[![Version](https://img.shields.io/badge/Version-1.0.0--foundation-2563EB?style=for-the-badge)](VERSION)
[![Renderer](https://img.shields.io/badge/Renderer-CPU%20Software-0F766E?style=for-the-badge)](desktop/README.md)
[![Architecture](https://img.shields.io/badge/Architecture-Two%20OS%20Editions-7C3AED?style=for-the-badge)](ARCHITECTURE.md)

</div>

---

> [!IMPORTANT]
> **Release honesty:** 1.0 Foundation is a buildable CPU-only 2D desktop-shell, Co-Model renderer and headless-profile prototype. It is not yet a complete bootable Linux distribution. The repository does not yet provide a production kernel, complete root filesystem, native installer, hardware driver matrix or a fully implemented Server OS. Docker tests the Desktop user space while sharing the host kernel; it does not boot Alphex as a separate operating system.

## 1. The two Alphex OS editions

Alphex has exactly two OS editions. Mobile and browser support are deployment targets, not extra editions.

| Edition | Experience | Main use |
|---|---|---|
| **Alphex Desktop OS** | Visual desktop, windows, software-rendered graphics and applications | PC / laptop |
| **Alphex Server OS** | Invisible / headless system services, task scheduling and administration | Physical server and supported browser runtime |

Both editions share AARI, DSA, security policy, task management, storage contracts and portable system logic.

### Deployment map

| Device / environment | Alphex edition | Execution |
|---|---|---|
| PC / laptop boot | Desktop OS | Native Linux kernel + visual desktop profile |
| Physical server boot | Server OS | Native Linux kernel + headless profile |
| PC browser | Server OS | Service Worker-hosted WebAssembly runtime |
| Android / iOS browser | Server OS | Same Service Worker-hosted runtime, within browser limits |

There is no separate Mobile OS edition. The browser deployment is a constrained runtime of the Server edition.

## 2. Alphex 1.0 resource and graphics contract

| Target | 1.0 design target | Meaning |
|---|---:|---|
| RAM | 128 MiB | Constrained system/runtime profile target; native image must be measured before claiming compliance |
| ROM / persistent system storage | 200 MiB | Target budget for native system image and required persistent system files |
| GPU | None | CPU software rendering only |
| Rendering | 1–160 FPS | 160 FPS is the upper frame-rate cap; at least 1 FPS is a device acceptance target, not a guarantee |
| Graphics path | 3D points → 2D projection | CPU calculates/receives 3D dots, projects them to 2D pixels and renders a 2D surface |

The 1/160-second frame budget is 6.25 ms. The renderer caps output at 160 FPS; it cannot promise 160 FPS on every CPU, resolution or browser. It measures actual performance. A target device passes the minimum rendering gate only when its measured workload sustains at least 1 FPS.

The initial Co-Model scene provider is a deterministic test source, not a trained 3D model. The point-projection interface is ready for a future Co-Model point stream. No GPU API is used by the Desktop preview.

**Important budget distinction:** the 128 MiB and 200 MiB figures are acceptance targets for the intended Alphex system profile and image. They are not yet demonstrated for a complete native OS. The Docker test image contains host-side runtime dependencies and is not the native ROM-size proof.

## 3. Current 1.0 Foundation implementation

| Component | Current implementation | Status |
|---|---|---|
| Shared resource contract | 128 MiB RAM, 200 MiB storage, 1–160 FPS, GPU disabled | Implemented as constants/tests |
| 3D-to-2D projection | CPU perspective point projector | Implemented |
| Co-Model scene input | Deterministic 192-point test provider | Demo only; not trained Co-Model |
| Desktop visual preview | SDL2 software renderer, no GPU required | Implemented |
| Headless Server profile | Version and budget self-test executable | Prototype only; not a native Server OS |
| Docker + noVNC preview | CPU-only SDL renderer; optional browser-based view through Xvfb, x11vnc and websockify | Build/test target; display stack is a separate test harness |
| Native Linux kernel | Upstream Linux configuration fragments and bounded build blueprint | Not a complete OS image |
| Browser SW runtime | Planned portable WASM host and offline state design | Not implemented yet |

## 4. Repository structure

### Existing foundation source paths

These are the code paths introduced or already present in the foundation branch:

~~~text
Alphex-OS/
├── core/
│   ├── include/alphex/
│   │   ├── limits.h
│   │   └── point_projector.h
│   └── src/point_projector.c
├── engine/
│   ├── co_model_scene.h
│   ├── co_model_scene.c
│   ├── alphex_ml_governor.c
│   ├── alphex_stream.c
│   └── alphex_stream.py
├── desktop/src/
│   ├── main.c
│   ├── shell.c
│   └── shell.h
├── server/src/main.c
├── tests/
│   ├── test_core.c
│   └── test_projection.c
├── packaging/docker/
│   ├── Dockerfile
│   ├── .dockerignore
│   ├── novnc-entrypoint.sh
│   └── README.md
├── kernel/
│   ├── configs/
│   ├── scripts/build-alphex-kernel.sh
│   └── README.md
├── research/aari-intelligence/
├── .github/workflows/alphex-os-1.0.yml
├── config/alphex-1.0-profile.json
├── Makefile
└── VERSION
~~~

### Target architecture as implementation grows

This is the intended complete layout. Entries not present in the existing source list above are planned, not existing code.

~~~text
Alphex-OS/
├── core/                         # Portable OS core shared by both editions
│   ├── include/alphex/
│   ├── src/
│   │   ├── aari/
│   │   ├── dsa/
│   │   ├── security/
│   │   ├── services/
│   │   └── common/
│   ├── contracts/
│   └── tests/
├── kernel/                       # Native Linux kernel
│   ├── configs/x86_64/
│   ├── configs/arm64/
│   ├── patches/
│   └── scripts/
├── boot/                         # Bootloader, UEFI, initramfs, recovery
├── rootfs/
│   ├── common/
│   ├── desktop/
│   └── server/
├── desktop/                      # Edition 1: visible desktop experience
│   ├── shell/
│   ├── window-manager/
│   ├── settings/
│   ├── display/
│   └── applications/
├── server/                       # Edition 2: invisible/headless services
│   ├── profile/
│   ├── init/
│   ├── service-manager/
│   ├── services/
│   ├── administration/
│   └── cli/
├── platform/
│   ├── native-linux/             # Native hardware and OS adapters
│   └── browser-sw/               # Browser deployment of Server OS
│       ├── register-sw.js        # Initial registration bootstrap
│       ├── sw.js                 # Service Worker execution host
│       ├── runtime/
│       │   ├── wasm-loader.js
│       │   ├── host-bridge.js
│       │   ├── request-router.js
│       │   └── lifecycle.js
│       ├── wasm/
│       ├── storage/
│       ├── offline/
│       └── config/
├── build/
│   ├── native/
│   ├── browser/
│   └── toolchains/
├── packaging/
│   ├── desktop/
│   ├── server/
│   ├── browser/
│   └── docker/
├── tests/
│   ├── core/
│   ├── native-desktop/
│   ├── native-server/
│   └── browser-sw/
├── docs/
│   ├── architecture/
│   ├── desktop-os/
│   ├── server-os/
│   ├── browser-runtime/
│   ├── security/
│   └── hardware-support/
└── .github/workflows/
~~~

### Browser-only Server Runtime

Mobile and PC browsers use the same Server edition runtime. The intended design executes compatible WebAssembly code directly from the Service Worker; it does not add a Dedicated Worker, Docker Engine or remote VPS.

A Service Worker is event-driven and can be terminated while idle. Therefore the browser runtime must persist state in IndexedDB/Cache Storage and recover after restart. It cannot boot the native Linux kernel, bind arbitrary TCP/UDP ports or guarantee 24/7 background execution.

## 5. Build and test the Desktop preview with Docker

Docker is the quickest way to test the current Desktop user-space preview on an existing Linux machine. It shares the host kernel; it is not an OS installer or bootable VM.

### Build

    docker build -f packaging/docker/Dockerfile -t alphex-desktop:1.0 .

### Run CPU-only self-tests

    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --self-test
    docker run --rm --memory=128m --memory-swap=128m alphex-desktop:1.0 --benchmark 2

Expected output contains:

- ALPHEX_DESKTOP_SELF_TEST=PASS
- renderer=SDL2_SOFTWARE_CPU
- gpu_required=0
- projected_points greater than zero
- version=1.0.0-foundation

### Open the visual preview in your browser with noVNC

    docker run --rm -d --name alphex-novnc ^
      --memory=512m --memory-swap=512m ^
      -p 127.0.0.1:6080:6080 ^
      -e VNC_PASSWORD=AlpxVNC1 ^
      alphex-desktop:1.0 --novnc

Replace the example password with your own eight-character password. The carets are Windows PowerShell line continuations; use backslashes on Linux/macOS.

Open:

    http://127.0.0.1:6080/vnc.html?autoconnect=true&host=127.0.0.1&port=6080&path=websockify

Enter the VNC password when prompted. Stop it with `docker stop alphex-novnc`.

The host port is bound to 127.0.0.1 for local testing only. Do not expose it publicly. The 512 MiB limit is for the Xvfb/noVNC display harness, not evidence that the whole OS fits the 128 MiB target.

More details: [Docker + noVNC preview guide](packaging/docker/README.md).

## 6. Build and test without Docker

Requirements: GCC/Clang, Make, pkg-config, SDL2, SDL2_ttf and DejaVu Sans fonts.

    make clean release

The build runs:
- Core resource-budget tests.
- 3D-to-2D projection tests, including invalid and clipped points.
- SDL in-memory CPU software-renderer smoke test.
- 2D desktop-shell render smoke test.
- Timed CPU renderer benchmark with a 160 FPS cap and measured throughput.
- Headless Server profile budget self-test.

Build outputs are placed under build/.

## 7. Kernel and native boot status

The kernel directory contains modular Linux configuration candidates and a controlled build script. It does not yet produce a complete bootable Alphex Desktop or Server image.

The kernel build blueprint defaults to two parallel jobs and supports an explicit bounded setting:

    ./kernel/scripts/build-alphex-kernel.sh --dry-run
    ./kernel/scripts/build-alphex-kernel.sh --source ./linux-lts --jobs 2

A complete native release still needs a pinned Linux revision, validated architecture-specific configuration, bootloader, initramfs, root filesystem, package/update mechanism, recovery image and real hardware testing.

## 8. Development roadmap

1. **Foundation:** shared contracts, CPU point projection, software renderer, headless profile smoke test and Docker preview.
2. **Native Desktop OS:** pinned kernel, bootloader, rootfs, desktop shell, input/display drivers and recovery.
3. **Native Server OS:** the same core with headless init, service manager, storage, networking and secure administration.
4. **AARI integration:** telemetry, DSA-1 analysis, DSA-2 scheduling, policy gate, audit and checkpoint recovery.
5. **Co-Model integration:** replace the deterministic scene provider with a validated Co-Model dot/scene stream; measure CPU and memory costs.
6. **Browser Server Runtime:** compile portable Server core to WebAssembly and execute from Service Worker; implement offline preparation and restart-safe storage.
7. **Hardware/browser validation:** benchmark memory, disk, FPS, latency, restart behavior and compatibility on actual PC, server and mobile devices.
8. **Release hardening:** signed native images, updates, security review, reproducible builds and rollback.

## 9. Performance and release honesty

- **160 FPS** is a renderer cap and 6.25 ms frame-time target, not a universal guarantee.
- **1 FPS** is the minimum measured acceptance target for a specific scene/device combination.
- Software rendering moves the 3D-to-2D projection and pixel work to the CPU; it does not make complex 3D workloads free.
- AARI's 128 MiB core target does not mean arbitrary AI models, compilers, games or every OS process fit inside 128 MiB.
- The current Co-Model scene source is deterministic demo geometry, not a trained model.
- Docker self-tests do not prove bootability, native driver compatibility, system-wide RAM compliance or that Alphex is better than Windows or every Linux distribution.
- Publish measured results per device and workload. Do not claim universal superiority without reproducible independent benchmarks.

## Maintainer

Created and maintained by [@NepsenX](https://github.com/NepsenX).

---

**Alphex OS 1.0 Foundation — two editions, one shared core, CPU-first rendering, measurable resource limits.**
