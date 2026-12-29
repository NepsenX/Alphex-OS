<div align="center">

<img src="assets/banner.png" alt="Alphex-OS" width="100%" />

<img src="https://content.nepsenx.us.ci/public/alphex-os-logo.png" alt="Alphex-OS Logo" width="112" />

# Alphex-OS

### One shared core. Two operating-system editions. Multiple deployment targets.

**Alphex Desktop OS is visual. Alphex Server OS is headless. Both share the same portable system core and intelligence layer.**

[![Stage](https://img.shields.io/badge/Stage-Architecture%20%2B%20Prototype-0F766E?style=for-the-badge)](ARCHITECTURE.md)
[![Kernel](https://img.shields.io/badge/Kernel-Linux%20LTS%20candidate-2563EB?style=for-the-badge)](kernel/README.md)

</div>

---

> [!IMPORTANT]
> **Development status:** Alphex-OS is in architecture and early prototype development. This repository does not yet contain a bootable Desktop OS image, bootable native Server OS image, complete root filesystem, or working Service Worker/WASM Server Runtime. The target folder layout below is a planned architecture, not a claim that every listed file already exists.

## 1. Product definition

Alphex has **exactly two OS editions**:

| Edition | Operating style | Main purpose |
|---|---|---|
| **Alphex Desktop OS** | Visual | A full desktop operating system with a graphical shell, windows, applications and user interaction. |
| **Alphex Server OS** | Headless / invisible | A full native server operating system with background services, system management, networking and workload execution. |

Both editions use one shared Alphex core: AARI, DSA, security policy, task management, storage interfaces, networking contracts and common system services. The editions differ in their operating profile and presentation—not in being unrelated products.

### Deployment targets

The two editions can be deployed in different ways. A deployment target does **not** create another OS edition.

| Deployment target | Edition used | Execution method |
|---|---|---|
| PC / laptop | Desktop OS | Native boot with Linux kernel and graphical desktop |
| Physical server / server hardware | Server OS | Native boot with Linux kernel and headless user space |
| PC browser | Server OS | Browser-hosted Server Runtime executed by the Service Worker |
| Mobile browser (Android / iOS) | Server OS | The same browser-hosted Server Runtime executed by the Service Worker |

There is no separate Alphex Mobile OS edition. A mobile browser uses the Server OS browser runtime. A PC browser uses that same runtime.

> **Browser boundary:** The browser deployment reuses the portable Server OS core and compatible services through WebAssembly. A Service Worker cannot boot a conventional Linux kernel, access unrestricted hardware or behave like an always-on native server. The browser runtime is therefore a constrained deployment of the Server edition, not a claim that a full native kernel is running inside the browser.

## 2. Shared-core architecture

~~~mermaid
flowchart TB
  CORE["ALPHEX SHARED CORE"]
  CORE --> AARI["AARI intelligence and policy coordination"]
  CORE --> DSA["2DSA workload analysis and segmentation"]
  CORE --> SEC["Security, permissions and audit"]
  CORE --> TASK["Task, health and recovery services"]
  CORE --> STORAGE["Portable storage and data contracts"]
  CORE --> NET["Portable networking contracts"]

  AARI --> DESKTOP["DESKTOP OS PROFILE"]
  DSA --> DESKTOP
  SEC --> DESKTOP
  TASK --> DESKTOP

  AARI --> SERVER["SERVER OS PROFILE"]
  DSA --> SERVER
  SEC --> SERVER
  TASK --> SERVER

  DESKTOP --> NATIVE_D["Native Linux + graphical desktop"]
  SERVER --> NATIVE_S["Native Linux + headless services"]
  SERVER --> SW["Browser Service Worker + WASM runtime"]
~~~

- **AARI (Alphex Adaptive Resource Intelligence):** observes approved telemetry, estimates workload costs, coordinates diagnostics and recommends resource-aware actions.
- **2DSA (Dual DSA):**
  - **DSA-1 — Data Science & Algorithms:** validates telemetry, analyses patterns, selects/evaluates algorithms and produces resource estimates.
  - **DSA-2 — Dynamic Segmentation Algorithm:** plans bounded workload segments, schedules them, verifies output, checkpoints and resumes safely.
- **Security and policy:** deterministic OS policy remains authoritative. ML predictions cannot grant permissions or bypass approval.
- **Common services:** task lifecycle, health monitoring, audit, storage and networking contracts are shared where the platform permits.
- **Desktop profile:** enables the graphical shell and interactive applications.
- **Server profile:** enables headless services and server management.

## 3. Target repository folder and file layout

> [!NOTE]
> **Planned target structure:** The tree below describes where the complete architecture should live as it is implemented. Paths marked as planned may not exist in the current repository yet. Keep the two OS editions and their shared core; do not create a third Mobile OS.

~~~text
Alphex-OS/
│
├── README.md
├── ARCHITECTURE.md
├── CONTRIBUTING.md
├── LICENSE
│
├── core/                              # SHARED CORE — both OS editions
│   ├── include/alphex/
│   │   ├── core.h
│   │   ├── platform.h
│   │   ├── task.h
│   │   ├── storage.h
│   │   └── telemetry.h
│   │
│   ├── src/
│   │   ├── aari/
│   │   │   ├── telemetry.c
│   │   │   ├── resource_estimator.c
│   │   │   ├── policy_coordinator.c
│   │   │   └── health_monitor.c
│   │   │
│   │   ├── dsa/
│   │   │   ├── dsa1_data_analysis.c
│   │   │   ├── dsa2_segmentation.c
│   │   │   ├── scheduler.c
│   │   │   ├── checkpoint.c
│   │   │   └── recovery.c
│   │   │
│   │   ├── security/
│   │   │   ├── policy_gate.c
│   │   │   ├── permission.c
│   │   │   └── audit.c
│   │   │
│   │   ├── services/
│   │   │   ├── task_manager.c
│   │   │   ├── health.c
│   │   │   └── update_manager.c
│   │   │
│   │   └── common/
│   │       ├── config.c
│   │       ├── logging.c
│   │       └── errors.c
│   │
│   ├── contracts/
│   │   ├── task.schema.json
│   │   ├── telemetry.schema.json
│   │   ├── storage.schema.json
│   │   └── runtime.schema.json
│   │
│   └── tests/
│       ├── test_aari/
│       ├── test_dsa/
│       └── test_security/
│
├── kernel/                            # Native OS kernel build
│   ├── configs/
│   │   ├── x86_64/
│   │   └── arm64/
│   ├── patches/
│   ├── scripts/
│   │   ├── fetch-kernel.sh
│   │   ├── configure-kernel.sh
│   │   └── build-kernel.sh
│   └── README.md
│
├── boot/                              # Native boot process
│   ├── uefi/
│   ├── bootloader/
│   ├── initramfs/
│   └── recovery/
│
├── rootfs/                            # Native root filesystem profiles
│   ├── common/
│   │   ├── etc/
│   │   ├── usr/
│   │   └── var/
│   ├── desktop/
│   │   └── profile.conf
│   └── server/
│       └── profile.conf
│
├── desktop/                           # EDITION 1 — visual Desktop OS
│   ├── shell/
│   │   ├── launcher/
│   │   ├── panel/
│   │   └── desktop-session/
│   ├── window-manager/
│   ├── settings/
│   ├── display/
│   └── applications/
│
├── server/                            # EDITION 2 — invisible Server OS
│   ├── profile/
│   │   ├── server.target
│   │   └── services.conf
│   ├── init/
│   ├── service-manager/
│   ├── services/
│   │   ├── system-monitor/
│   │   ├── task-service/
│   │   ├── storage-service/
│   │   └── network-service/
│   ├── administration/
│   └── cli/
│
├── platform/
│   ├── native-linux/                  # Native Desktop + Server adapters
│   │   ├── process/
│   │   ├── memory/
│   │   ├── storage/
│   │   ├── network/
│   │   └── hardware/
│   │
│   └── browser-sw/                    # SERVER EDITION — browser deployment
│       ├── register-sw.js             # Initial page registers the Service Worker
│       ├── sw.js                      # Main Service Worker and execution host
│       ├── runtime/
│       │   ├── wasm-loader.js         # Loads the compiled shared Server runtime
│       │   ├── host-bridge.js         # Maps core calls to allowed browser APIs
│       │   ├── request-router.js     # Handles same-origin local requests
│       │   └── lifecycle.js          # Install, activate and restart recovery
│       ├── wasm/
│       │   ├── alphex-server-core.wasm
│       │   └── build-manifest.json
│       ├── storage/
│       │   ├── indexeddb.js
│       │   ├── cache-storage.js
│       │   └── checkpoint-store.js
│       ├── offline/
│       │   ├── precache-manifest.json
│       │   └── integrity-manifest.json
│       └── config/
│           ├── browser-capabilities.json
│           └── runtime-limits.json
│
├── build/
│   ├── native/
│   │   ├── build-desktop.sh
│   │   └── build-server.sh
│   ├── browser/
│   │   ├── build-server-wasm.sh
│   │   └── generate-precache-manifest.js
│   └── toolchains/
│
├── packaging/
│   ├── desktop/
│   │   ├── image/
│   │   └── installer/
│   ├── server/
│   │   ├── image/
│   │   └── installer/
│   └── browser/
│       └── offline-bundle/
│
├── tests/
│   ├── core/
│   ├── native-desktop/
│   ├── native-server/
│   └── browser-sw/
│       ├── install.test.js
│       ├── offline-boot.test.js
│       ├── restart-recovery.test.js
│       ├── storage.test.js
│       └── mobile-browser-compat.test.js
│
├── research/
│   └── aari-intelligence/
│
├── docs/
│   ├── architecture/
│   ├── desktop-os/
│   ├── server-os/
│   ├── browser-runtime/
│   ├── build-and-install/
│   ├── security/
│   └── hardware-support/
│
└── .github/
    └── workflows/
        ├── ci.yml
        ├── native-build.yml
        └── browser-sw-tests.yml
~~~

### Folder responsibilities

| Folder | Responsibility |
|---|---|
| **core/** | Platform-independent OS logic shared by Desktop and Server |
| **kernel/** | Linux kernel source configuration and native kernel build scripts |
| **boot/** | Bootloader, initramfs and recovery configuration |
| **rootfs/** | Common files plus Desktop and Server root filesystem profiles |
| **desktop/** | Visual desktop shell and user-facing system components |
| **server/** | Headless profile, service manager and background system services |
| **platform/native-linux/** | Hardware, process, memory, disk and network adapters for native Linux |
| **platform/browser-sw/** | Browser deployment of the Server Edition using only the Service Worker as its execution host |
| **build/** | Reproducible native and WebAssembly build entry points |
| **packaging/** | Desktop image, Server image and browser offline bundle |
| **tests/** | Shared-core, native OS and browser-runtime tests |
| **research/** | Experimental datasets, training scripts and model evaluations |
| **docs/** | Detailed engineering specifications |

### Browser Service Worker rules

The planned Browser Runtime deliberately does **not** include a Dedicated Worker or Docker Engine.

- **register-sw.js** is a small bootstrap script used by the initial page to register the Service Worker. It is not a third OS or a separate native app.
- **sw.js** is the Service Worker entry point.
- **wasm-loader.js** loads the compiled WebAssembly module. The **.wasm** file is a runtime binary, not a user-installed application.
- The Service Worker itself hosts the compatible WASM runtime; no Dedicated Worker is part of this design.
- IndexedDB and Cache Storage preserve state and offline assets. Every task must tolerate Service Worker termination and restart.
- Mobile and PC browsers use the same browser deployment, subject to each browser's API, storage and execution limits.
- This runtime cannot boot the native Linux kernel, bind arbitrary TCP/UDP ports or guarantee 24/7 background execution. It must not be advertised as equivalent to an unrestricted physical server.

## 4. What currently exists in this repository

The following paths were present in the inspected repository tree when this README was updated. They are existing prototypes and documents—not a complete OS implementation.

| Existing path | Current purpose |
|---|---|
| **kernel/configs/** | Candidate Linux kernel configuration fragments |
| **kernel/scripts/build-alphex-kernel.sh** | Early kernel build blueprint; not a complete image builder |
| **kernel/README.md** | Kernel direction and configuration notes |
| **engine/alphex_ml_governor.c** | Small C resource-pressure demonstration |
| **engine/alphex_stream.c** | C disk-backed tiled-streaming demonstration |
| **engine/alphex_stream.py** | Python reference demonstration |
| **research/aari-intelligence/** | AARI research scripts, model pipeline, policy and tests |
| **research/aari-rdp-01-results/** | Previous resource-prediction experiment results |
| **.github/workflows/** | CI and AARI research workflows |
| **AARI-INTELLIGENCE-STACK.md** | AARI system-intelligence specification |
| **AARI-HIGH-END-ACCEPTANCE.md** | High-end workload acceptance requirements |
| **ENGINE-AUDIT.md** | Initial source review and engineering priorities |

The planned **core/**, **desktop/**, **server/**, **platform/**, **boot/**, **rootfs/**, **build/**, **packaging/** and expanded **tests/** structure has **not** been implemented yet. Add these directories as their components are actually built; do not create empty folders just to make the tree look complete.

## 5. Native OS and Browser Runtime boundaries

### Native Desktop OS

The native Desktop edition boots a Linux kernel, starts the common system services and enables the visual desktop profile. It uses the hardware drivers, memory manager, process scheduler and storage stack available to its supported hardware.

### Native Server OS

The native Server edition boots a Linux kernel and the same common core, but starts the headless server profile instead of the desktop shell. It is intended for supported server hardware and can use resources allowed by the machine and its OS policy.

### Browser-hosted Server Runtime

On mobile and PC browsers, the Server edition uses its portable, browser-compatible core compiled to WebAssembly and executed directly by the Service Worker.

A Service Worker is event-driven and may be terminated when idle. Therefore:

- Persist important state in IndexedDB or Cache Storage.
- Keep event work bounded and use lifecycle-safe recovery.
- Check browser storage quotas and request persistent storage where supported.
- Prepare the offline bundle before the device goes offline.
- Do not assume a task continues running after the browser closes.
- Do not claim native-kernel, unrestricted hardware or 24/7 server capabilities in a browser.

The browser target shares the Server edition's logic and contracts, but browser-specific adapters are necessary because a Service Worker is not a Linux process.

## 6. AARI resource target

The strict budget applies to the **AARI core process**, not to the entire operating system.

| Resource | AARI target |
|---|---:|
| Peak resident memory | 128 MB maximum |
| Local package/state | 200 MB |
| CPU allocation | Up to the maximum capacity permitted by host/device policy |
| GPU | None |

A Linux kernel, desktop, complete browser or entire Server OS cannot fit within the AARI process budget. Native OS and browser runtime have their own separate resource constraints. All performance claims must be measured on target hardware and target browsers.

## 7. Development roadmap

1. **Architecture lock:** finalize the shared-core contracts, x86_64 baseline and two edition profiles.
2. **Native Desktop foundation:** boot a minimal x86_64 Linux image and start the visual desktop shell.
3. **Native Server foundation:** build the same core with the headless Server profile and verify service startup and recovery.
4. **AARI integration:** connect telemetry, DSA-1, DSA-2, policy gate, audit and checkpointing.
5. **Browser Server Runtime:** compile the portable Server core to WebAssembly; execute it directly inside **sw.js**; implement offline preparation, IndexedDB persistence and restart recovery.
6. **Mobile + PC browser validation:** test the same Service Worker runtime on supported Android, iOS and desktop browsers.
7. **Hardening and release:** signed native images, update process, browser integrity checks, recovery and supported-device/browser matrix.

## 8. Engineering rules

- Maintain exactly two OS editions: Desktop (visual) and Server (headless).
- Keep the shared core portable; isolate hardware and browser APIs behind platform adapters.
- Do not treat mobile browsers as a separate OS edition.
- Do not add a cloud backend as a requirement for the offline Browser Runtime.
- Do not put Docker inside the Service Worker.
- Do not add a Dedicated Worker to the SW-only execution design.
- Do not claim the browser runtime can boot a native Linux kernel or remain alive 24/7.
- AARI predicts and coordinates; DSA plans bounded work; deterministic OS policy enforces permissions; tests verify; recovery protects state.

## Maintainer

Created and maintained by [@NepsenX](https://github.com/NepsenX).

---

**Two editions. One shared core. Desktop is visual. Server is headless—native or browser-hosted within browser limits.**
