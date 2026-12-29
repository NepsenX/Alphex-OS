# Alphex OS 1.0 — Unified Architecture

**Status:** 1.0 Foundation implementation and native OS specification.  
**Product rule:** exactly two OS editions, one shared core, multiple deployment targets.  
**Edition distinction:** Desktop is visual; Server is headless/invisible.

---

## 1. Product definition

Alphex has exactly two operating-system editions:

1. **Alphex Desktop OS** — the visual edition, with a desktop shell, windows, applications and user interaction.
2. **Alphex Server OS** — the headless edition, with background services, administration, storage, networking and workload execution.

Both editions share the portable Alphex core: AARI, 2DSA, deterministic policy, task lifecycle, security, audit and common service contracts. The profiles differ in which system services and presentation components they start.

Mobile is not a third OS edition. A mobile browser runs the same constrained Server Edition browser runtime as a PC browser.

## 2. Deployment targets

| Target | Edition | Execution |
|---|---|---|
| PC / laptop boot | Desktop OS | Native Linux kernel + visual profile |
| Physical server boot | Server OS | Native Linux kernel + headless profile |
| PC browser | Server OS | Service Worker-hosted WebAssembly-compatible runtime |
| Android / iOS browser | Server OS | Same browser-hosted runtime, within browser limits |

A browser deployment is not an unrestricted native Server OS. A Service Worker cannot boot the Linux kernel, bind arbitrary TCP/UDP ports, access unrestricted hardware, or guarantee 24/7 execution. Its job is to host compatible portable system logic and recoverable tasks in the browser environment.

## 3. Shared core

- **AARI — Alphex Adaptive Resource Intelligence:** telemetry analysis, resource forecasting, diagnostics coordination and workload planning.
- **DSA-1 — Data Science & Algorithms:** validates data, analyses workload patterns and produces evidence-based estimates.
- **DSA-2 — Dynamic Segmentation Algorithm:** divides supported work into bounded segments, schedules tasks, verifies output and checkpoints recoverable progress.
- **Policy gate:** deterministic permissions and hard limits are authoritative; ML never grants privileges.
- **Co-Model:** provides model and scene data through portable interfaces. The 1.0 graphics test uses a deterministic point source, not a trained Co-Model.
- **Common services:** task lifecycle, health, audit, storage and portable networking contracts.

Native platform adapters use Linux APIs. Browser adapters use only APIs permitted by the Service Worker security and lifecycle model.

## 4. Alphex 1.0 constrained system profile

| Resource | System-wide target | Interpretation |
|---|---:|---|
| RAM | 128 MiB | Total minimum-profile budget, including kernel/user space/services; not an extra AARI allowance |
| Persistent system image | 200 MiB | Target total for native system image and required system files |
| GPU | None | CPU-only software rendering |
| Rendering cap | 160 FPS | 6.25 ms frame interval; upper cap, not guaranteed throughput |
| Minimum render acceptance | 1 FPS | Must be measured on the exact device and scene |

The AARI core, desktop shell, services, libraries, buffers and other processes all share the system RAM budget. AARI must receive a measured sub-budget; it does not get another 128 MiB on top. The AARI and model/state files also count inside the storage image limit when shipped in the system image.

These are 1.0 target limits, not yet certified whole-OS measurements. A Docker test with a 128 MiB cgroup limit validates only the preview process/container under that test, not a complete booted OS.

## 5. CPU-only 3D-point to 2D graphics

Alphex 1.0 does not require a GPU. Its initial graphics path is:

1. Co-Model or a scene provider supplies 3D point coordinates.
2. The CPU perspective-projector converts each valid point to 2D screen coordinates.
3. The software renderer draws those 2D pixels.
4. The loop is capped at 160 FPS (6.25 ms per frame).
5. Actual FPS, frame time, point count, resolution and CPU usage are measured.

The current foundation uses a deterministic 192-point scene provider to test the interface. It is not a trained Co-Model, a full 3D engine or a universal 160 FPS result. The 1 FPS floor is an acceptance criterion on named hardware, not a guarantee on every device.

## 6. Native Desktop OS

The native Desktop edition uses an upstream Linux kernel, a minimal root filesystem and the Desktop profile.

~~~mermaid
flowchart TB
  HW["PC / laptop hardware"]
  K["Linux kernel + drivers"]
  U["Minimal root filesystem"]
  CORE["Shared Alphex core"]
  GUI["Desktop shell + window manager"]
  R["CPU software renderer"]
  APP["Applications"]

  HW --> K --> U --> CORE
  CORE --> GUI --> R
  GUI --> APP
~~~

The current 1.0 Foundation implements a CPU software-rendered user-space preview. It does not yet provide the complete native boot chain, production desktop shell, login manager, input/display driver matrix, package manager or installer.

## 7. Native Server OS

The native Server edition uses the same kernel and shared core, but starts the headless profile instead of the desktop shell.

It still requires a native kernel, init system, root filesystem, service manager, storage/network adapters, update mechanism and recovery path. The current server executable is a profile smoke-test only; it is not yet a full server daemon or bootable Server OS.

## 8. Browser-hosted Server Runtime (Mobile + PC)

The browser runtime deploys the portable compatible Server core through WebAssembly hosted directly by the Service Worker. No Docker Engine, remote VPS or Dedicated Worker is part of the SW-only design.

~~~mermaid
flowchart TB
  PAGE["Initial same-origin page"]
  REG["Register Service Worker"]
  SW["sw.js — runtime host"]
  WASM["Portable Server core compiled to WASM"]
  STORE[("IndexedDB + Cache Storage")]
  TASK["Bounded, restart-safe tasks"]

  PAGE --> REG --> SW
  SW --> WASM
  SW <--> STORE
  WASM --> TASK
  TASK --> STORE
~~~

Rules:

- A small bootstrap page must register the Service Worker; Service Workers cannot register themselves without a page/browser registration.
- The Service Worker loads cached WASM code and executes it within its own event-driven lifetime.
- IndexedDB and Cache Storage preserve durable state and offline assets.
- Every task must tolerate Service Worker termination and restart; do not depend on a permanent in-memory process.
- The browser runtime cannot open arbitrary listening ports or continue as a guaranteed 24/7 server after the browser closes.
- Mobile and PC browsers share this deployment, subject to browser-specific API, storage and execution constraints.
- A full Linux guest kernel VM is a separate emulation problem and is not what the 1.0 SW runtime claims to run.

## 9. Docker's role

Docker is a development and test environment for the Desktop user-space preview. It shares the host Linux kernel and therefore does not boot Alphex as a separate operating system.

The 1.0 preview uses SDL2's explicit software renderer, and CI runs it inside a 128 MiB container limit. The Docker image size check is a packaging check for the preview image; it is not proof that the final native OS image fits within 200 MiB.

## 10. Security and authority

- ML may predict and recommend; deterministic policy enforces.
- Unknown or stale telemetry stays UNKNOWN.
- Privileged operations require explicit authorization.
- Test proposed changes in isolated environments.
- Preserve the original state and validated checkpoints.
- Never auto-rewrite the kernel, bootloader, identity, permissions or security policy.
- Record versions, evidence, approvals and rollback results.

## 11. Build and release gates

1. Build and test the shared C core and CPU software renderer.
2. Build the Docker Desktop preview and run the 128 MiB test.
3. Pin a Linux LTS source revision and validate architecture-specific kernel configuration.
4. Build the native kernel, initramfs, rootfs and bootable Desktop image.
5. Create the Server headless profile and native service manager.
6. Compile supported shared core modules to WebAssembly for the SW runtime.
7. Validate offline install, state persistence, SW restart recovery and mobile/PC compatibility.
8. Measure whole-system RAM, image size, FPS, frame time, CPU and recovery on target devices before calling a target achieved.

**Engineering principle:** two editions; one shared core; platform-specific adapters; software rendering without a required GPU; measured limits instead of marketing claims.
