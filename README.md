<div align="center">

<img src="assets/banner.png" alt="Alphex-OS" width="100%" />

<img src="https://content.nepsenx.us.ci/public/alphex-os-logo.png" alt="Alphex-OS Logo" width="112" />

# Alphex OS

### An independent operating system. Two editions. Human-first intelligence.

**Desktop is visual. Server is headless. Both use the independently designed Alphex Kernel.**

[![Kernel](https://img.shields.io/badge/Kernel-Alphex%20Kernel-2563EB?style=for-the-badge)](kernel/README.md)
[![Editions](https://img.shields.io/badge/OS%20Editions-Desktop%20%2B%20Server-0F766E?style=for-the-badge)](ARCHITECTURE.md)
[![Stage](https://img.shields.io/badge/Stage-Independent%20Kernel%20Bring--up-8B5CF6?style=for-the-badge)](docs/NATIVE-OS-ROADMAP.md)

</div>

---

> [!IMPORTANT]
> **Development status:** Alphex is an independent-OS project. The current repository contains an SDL2 desktop-shell prototype, a headless profile smoke-test and the initial independent-kernel architecture. The independent kernel is not bootable yet. Do not treat the existing Docker/noVNC preview as a booted OS and do not install any experimental artifact on a machine containing important data.

## What Alphex is

Alphex is not intended to be a Debian/Ubuntu distribution or a Linux-kernel rebrand. Its goal is an independent operating system with its own kernel, boot flow, native system ABI, service model, application packaging and two distinct user experiences.

Linux source is a potential source of carefully selected reusable code, and Linux user-space compatibility is a target. The product kernel is not an upstream Linux kernel or a Linux fork. Each imported source file must pass license and portability review.

| Edition | Experience | Main purpose |
|---|---|---|
| **Alphex Desktop OS** | A graphical, adaptive environment with windows, app hub, creative tools, development tools and assistive services | PC and laptop |
| **Alphex Server OS** | A headless system with secure administration, storage, networking, observability, workloads and recovery | Servers and headless devices |

Both editions share one Alphex Kernel and common system services. Desktop starts the visual shell; Server starts the headless service profile. Browser support is a deployment/runtime target, not a third OS edition.

## The independent kernel

The planned Alphex Kernel uses a small, capability-based kernel core. It owns CPU scheduling, virtual memory, interrupts, timers, process isolation, IPC and capability enforcement. Filesystems, networking, drivers and higher-level services are moved to isolated user-mode services where practical.

The first target is x86_64 UEFI in QEMU. The first boot milestone is intentionally small: boot, serial output, memory-map validation, page allocator, interrupt/timer handling, task scheduling and capability-checked IPC.

Read [Alphex Kernel](kernel/README.md) and the [native architecture](ARCHITECTURE.md).

## Reusing Linux source without becoming a Linux distribution

Linux kernel code is not public-domain code. The kernel is GPL-2.0-only with an explicit syscall exception, and imported files must preserve their applicable licenses and notices. Linux's kernel-internal driver interfaces are not a stable external API, so Linux drivers cannot simply be dropped into a different kernel.

Alphex will define its own Alphex Driver Interface (ADI). Selected portable algorithms, libraries and components may be adapted after review. Linux user-space applications will be supported through a separate Linux ELF/syscall compatibility layer, expanded gradually with conformance tests.

See [Source Reuse and Licensing](docs/CODE-REUSE-POLICY.md).

## One app hub, multiple runtimes

The planned Alphex App Hub presents one install/manage experience while choosing the correct runtime for each application format:

- Native Alphex .alx applications.
- Linux ELF applications through the Linux compatibility subsystem.
- Windows applications through a Wine-like compatibility runtime or a guest VM.
- Android applications through an Android framework/runtime environment.
- macOS applications through limited research compatibility or a properly licensed guest environment on supported hardware.
- Portable WebAssembly/WASI applications.

This does not mean every app will work. Every runtime has platform, architecture, API, licensing and device limitations. The App Hub must disclose whether an app is native, translated or virtualized and which permissions it receives.

See [Universal Application Strategy](docs/APP-COMPATIBILITY.md).

## Human + AI direction

Alphex aims for powerful AI assistance without taking control away from people. A capable agent may prepare and explain a plan, but the operating system's deterministic permission model remains authoritative.

The action lifecycle is:

**Intent → Plan → Permission preview → Human approval → Sandboxed action → Verification → Audit → Rollback or completion.**

ASI is a long-term research aspiration, not a current product capability. No AI agent gets automatic administrator authority. Core OS usage must remain available without AI, an account, a subscription or an internet connection.

See [Human + AI Operating Principles](docs/AI-HUMAN-PRINCIPLES.md).

## Current repository status

| Component | Status |
|---|---|
| Independent Alphex Kernel | Architecture defined; implementation/boot validation pending |
| Native boot manager | Design stage |
| Native ABI | Contract design stage |
| Linux app compatibility | Design stage; not implemented |
| Windows/Android/macOS runtimes | Compatibility strategy only; not implemented |
| Desktop SDL2 shell | User-space prototype; not the final native compositor |
| Server executable | Profile smoke-test; not a full Server OS |
| App Hub | Specification; not implemented |
| AI permission broker | Policy specification; not implemented |
| Bootable Alphex Desktop/Server image | Not available yet |

The previous Debian/Linux-kernel build experiment has been moved under research/linux-kernel-reference/ so it cannot be mistaken for the Alphex product kernel.

## Build and test the current preview

The current SDL2 desktop shell is still useful for UI development. It is not the independent OS boot process.

    make clean release
    build/alphex-desktop --shell-self-test
    build/alphex-desktop --window

The Docker/noVNC harness displays that user-space shell inside a container which shares the host kernel. It is a UI test tool only. See [Docker preview guide](packaging/docker/README.md).

## Roadmap

- [Independent OS roadmap](docs/NATIVE-OS-ROADMAP.md)
- [Unified architecture](ARCHITECTURE.md)
- [Kernel architecture](kernel/README.md)
- [Linux code reuse policy](docs/CODE-REUSE-POLICY.md)
- [Universal application compatibility](docs/APP-COMPATIBILITY.md)
- [Human + AI principles](docs/AI-HUMAN-PRINCIPLES.md)

**Alphex OS — built around people, with intelligence under human control.**
