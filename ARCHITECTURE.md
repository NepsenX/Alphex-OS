# Alphex OS — Independent Architecture

**Product rule:** exactly two editions, one independently designed kernel and shared core services.  
**Edition distinction:** Desktop is visual; Server is headless.  
**Kernel rule:** Linux is a source of selectively reusable code and an application-compatibility target, not the product kernel.

## 1. Product definition

Alphex is intended to be an independent operating system, not a Debian/Ubuntu distribution and not an upstream Linux kernel with a new logo.

The project will implement its own:

- Kernel core and boot flow.
- Native syscall/application ABI.
- Process, memory, scheduling and IPC policy.
- Driver model and device service contracts.
- System services, security model and service manager.
- Desktop shell/compositor and headless Server profile.
- Application package manager and compatibility manager.

Selected Linux-origin code may be reused only after a source and license audit. A separate Linux compatibility subsystem will allow a growing set of Linux applications to run without making the Alphex kernel a Linux kernel.

## 2. Exactly two editions

| Edition | Boot target | Primary user experience |
|---|---|---|
| **Alphex Desktop OS** | graphical session | Human-first desktop, apps, settings, creative/development tools and optional AI assistance |
| **Alphex Server OS** | headless services | Remote administration, networking, storage, workloads, monitoring, backup and recovery |

Both editions use the same kernel, native ABI, process isolation, capability service, storage/network contracts, package metadata, audit trail and update/recovery foundation.

There is no separate Mobile OS. Browser-hosted runtime remains a deployment target for compatible portable services.

## 3. Kernel architecture

The planned first kernel is a capability-based microkernel:

~~~mermaid
flowchart TB
  FW["UEFI / firmware"]
  BOOT["Alphex boot manager"]
  K["Alphex Kernel"]
  CORE["Kernel core: CPU, memory, interrupts, timers"]
  IPC["Capability-checked IPC"]
  DM["Device manager + user-mode drivers"]
  VFS["Filesystem + storage services"]
  NET["Network services"]
  SEC["Security + audit service"]
  ABI["Native ABI + Linux compatibility"]
  DESK["Alphex Desktop profile"]
  SERV["Alphex Server profile"]

  FW --> BOOT --> K --> CORE
  CORE <--> IPC
  IPC <--> DM
  IPC <--> VFS
  IPC <--> NET
  IPC <--> SEC
  K --> ABI
  ABI --> DESK
  ABI --> SERV
~~~

### Kernel responsibilities

The trusted kernel core initially owns:

- CPU privilege levels, exception/interrupt dispatch and timers.
- Physical and virtual memory management.
- Thread/process lifecycle and scheduling.
- Capability-protected resources and message-based IPC.
- Kernel object lifetime and isolation boundaries.
- Architecture-specific boot and context switching.

### User-mode system services

Where practical, these run outside the privileged kernel:

- Device management and hardware drivers.
- Filesystem and storage services.
- Network stack and network policy service.
- Display compositor/window system.
- Audio, input and accessibility services.
- Service supervisor, update and recovery manager.
- Application runtimes and compatibility layers.

The boundary is deliberately explicit: a driver or AI process must not receive unrestricted kernel authority by default.

## 4. Platform and boot strategy

The first engineering target is x86_64 UEFI in QEMU. It is a controlled bring-up target, not a claim of broad PC hardware support.

First boot milestones:

1. A documented and pinned boot protocol passes control to the kernel.
2. Serial diagnostics and panic reporting work.
3. Kernel validates the firmware/bootloader memory map.
4. Physical page allocator and virtual memory are initialized.
5. Interrupts, timer and scheduler work.
6. Isolated tasks exchange capability-checked IPC.
7. First user-mode service starts.
8. QEMU CI can repeat the boot and collect machine-readable logs.

ARM64 and broader PC support follow only after the first target is stable.

## 5. Linux source reuse: not a Linux distribution

Linux kernel licensing and interfaces impose real technical and legal constraints:

- The Linux kernel is distributed under GPL-2.0-only with an explicit syscall exception.
- Each imported source file needs an SPDX/license review and provenance record.
- Linux kernel-internal APIs are not a stable external driver API.
- Linux driver source is usually coupled to Linux-specific device, power, memory, bus and subsystem interfaces.
- Linux user-space ABI compatibility is a different target from reuse of Linux kernel internals.

Therefore Alphex defines its own Alphex Driver Interface (ADI). A selected Linux driver may be ported or wrapped with an adapter after review, but cannot be assumed to compile unchanged.

The initial product kernel is not built from upstream Linux source. The previous Linux-kernel config/build experiment is retained only under research/linux-kernel-reference/.

## 6. Native ABI and Linux compatibility

Alphex will publish its own native ABI with versioned process, memory, files, IPC, signals, sockets, events and synchronization interfaces.

A separate Linux compatibility environment targets Linux user-space programs using:

- ELF executable and shared-library loading.
- Linux syscall translation to Alphex kernel services.
- Thread, signal, virtual-memory and synchronization behavior.
- File descriptor, filesystem and socket semantics.
- Required proc-style/device interfaces and selected ioctl behavior.
- Per-application test evidence and explicit unsupported-call reporting.

An ELF file alone does not guarantee compatibility. The Linux compatibility layer grows by test coverage and real program behavior; it is not a promise that all Linux programs will work on day one.

## 7. Universal application experience

The App Hub is one user-facing install and management surface. It selects a runtime according to app format and compatibility:

| Platform | Runtime direction | Status target |
|---|---|---|
| Alphex native | .alx + native ABI | First-class |
| Linux | ELF + Linux syscall compatibility | Gradual compatibility |
| Windows | Wine-like API translation or guest VM | Application-dependent |
| Android | ART/framework environment and required OS services | Framework/device-dependent |
| macOS | Research compatibility or properly licensed guest environment | Limited; no broad promise |
| Portable | WebAssembly/WASI sandbox | Supported API subset |

Each app declares publisher, signature, architecture, runtime, required ABI, dependencies and capabilities. The App Hub shows whether the app is native, translated or virtualized; it also lists permissions, compatibility warnings, source and uninstall/recovery behavior.

## 8. Two edition profiles

### Desktop boot

Firmware → Alphex boot manager → Alphex Kernel → shared system services → login/session manager → Alphex compositor/window manager → App Hub and native applications.

The current SDL2 shell is a temporary UI prototype, not the final compositor or window manager.

### Server boot

Firmware → Alphex boot manager → Alphex Kernel → shared system services → headless Server profile → network/SSH administration → storage, observability, backup and workloads.

Server does not launch the graphical Desktop shell by default.

## 9. Human + AI architecture

ASI is an ambition, not a current capability. AI services are ordinary unprivileged processes that use scoped capabilities. They cannot bypass kernel policy.

The required action flow is:

Intent → Plan → Permission preview → Human approval → Sandboxed action → Verification → Audit → Rollback or completion.

System-wide, destructive, identity, boot, encryption, update and security operations require explicit human approval. The user can stop an agent, revoke its permissions, inspect its audit log and restore a known-good state. External model services are opt-in, and the OS remains useful without AI or a network connection.

## 10. Development and validation phases

1. Bootable x86_64 kernel and QEMU tests.
2. Memory, interrupts, scheduler, IPC and capability system.
3. User-mode services, driver interface, VFS and network.
4. Native ABI and system runtime.
5. Desktop and Server profiles.
6. App Hub and Linux compatibility subset.
7. Windows/Android/macOS runtime research.
8. Human-first AI service and permission broker.
9. Hardware compatibility, recovery, signed updates and security review.

## 11. Performance and comparison

The old 128 MiB RAM / 200 MiB image values are not the requirement for a full modern Desktop or Server OS. They remain a possible constrained-profile experiment. All future limits must be based on measured whole-system data.

Alphex will not claim to be better than Windows or Ubuntu before independent evidence. The comparison program must measure boot/recovery, hardware coverage, idle/peak RAM, CPU/power, storage, app compatibility, update reliability, security maintenance, accessibility, human task completion and server reliability on named devices.

**Engineering principle:** independent kernel, selectively reused open source, explicit compatibility layers, two OS editions, and human authority over intelligent automation.
