# Alphex Independent OS Roadmap

Alphex has exactly two editions: Desktop and Server. Both use the same independently implemented Alphex Kernel and common system services.

## Phase 0 — Architecture and contracts

- [x] Decide that Alphex is not a Debian/Ubuntu distribution or Linux-kernel rebrand.
- [x] Define an independent kernel, boot flow and native ABI.
- [x] Define audited Linux source reuse and license provenance rules.
- [x] Define Linux/Windows/Android/macOS app-runtime strategy with honest compatibility boundaries.
- [x] Define human-controlled AI action policy.
- [ ] Freeze x86_64 boot protocol, kernel interfaces and initial test environment.

## Phase 1 — Bootable kernel bring-up (x86_64 / QEMU)

- [ ] Boot the independent kernel through a documented boot protocol.
- [ ] Initialize serial console, panic path and memory map.
- [ ] Implement physical/virtual memory management.
- [ ] Add interrupt handling, timer and a deterministic scheduler.
- [ ] Add process/thread isolation and capability-checked IPC.
- [ ] Start one user-mode system service.
- [ ] Run automated QEMU boot and kernel smoke tests.

## Phase 2 — Shared system services

- [ ] Init/service supervisor.
- [ ] VFS and storage service.
- [ ] Network stack and socket services.
- [ ] Device manager and Alphex Driver Interface.
- [ ] Security/capability service and audit log.
- [ ] Update, recovery and backup contracts.

## Phase 3 — Two native OS editions

### Desktop
- [ ] Native compositor/window manager and shell.
- [ ] Accessibility, input, audio, display and power services.
- [ ] App Hub, file manager, settings and native apps.
- [ ] User login/session and app sandbox.

### Server
- [ ] Headless boot profile.
- [ ] Remote administration with key-based identity.
- [ ] Storage, networking, firewall, monitoring, backup and recovery services.
- [ ] Service deployment and declarative configuration.

## Phase 4 — Application compatibility

- [ ] Native .alx package format and signed App Hub.
- [ ] POSIX library/ABI.
- [ ] Linux ELF loader and tested Linux syscall subset.
- [ ] Expanded Linux library and application compatibility.
- [ ] Windows API runtime or virtualization path.
- [ ] Android runtime and Binder-compatible services.
- [ ] macOS research runtime/virtualization boundaries.
- [ ] Per-application compatibility and security test database.

## Phase 5 — Human-first AI

- [ ] Permissioned local agent service.
- [ ] Sandboxed execution and resource budgets.
- [ ] Plan/preview/approval/execute/verify/rollback lifecycle.
- [ ] Offline and opt-in remote model support.
- [ ] Audit, revoke and recovery UI.
- [ ] Accessibility and human factors testing.

## Phase 6 — Hardware and release readiness

- [ ] x86_64 UEFI support with a published compatibility matrix.
- [ ] ARM64 bring-up after the first architecture is stable.
- [ ] Storage, USB, network, audio, graphics and power driver coverage.
- [ ] Secure boot, signed updates, recovery and reproducible builds.
- [ ] Independent security audit and vulnerability-response process.
- [ ] Physical-device tests and public benchmark methodology.

## Definition of "better"

Alphex will not claim to be better than Windows or Ubuntu by marketing language. Compare boot/recovery, hardware coverage, idle/peak resources, application compatibility, security update latency, stability, accessibility, privacy, server reliability and human task-completion time on named devices.

## Resource targets

The old 128 MiB RAM / 200 MiB image numbers are not the requirement for a full modern Desktop or Server OS. They may remain a future constrained-profile experiment. The first kernel milestones must report actual memory use, rather than treating the old targets as achieved.
