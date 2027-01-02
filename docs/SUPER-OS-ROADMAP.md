# Alphex OS — Honest High-End OS Assessment and Long-Term Roadmap

Status: **planning document, 2027-01-02.** It does not describe implemented
functionality. Verified implementation state lives in
[`IMPLEMENTATION-STATUS.md`](IMPLEMENTATION-STATUS.md) and
[`../kernel/alphex-boot/BOOT-TEST.md`](../kernel/alphex-boot/BOOT-TEST.md).

## 1. Direct answer: is Alphex a "Super OS" today?

**No. Not even close.** The current native kernel is an early bring-up
prototype (M9), not a usable desktop, developer, gaming, security-lab, LLM or
AGI operating system.

An honest description of the verified M9 artifact:

- A ~1.1 MiB `no_std` Rust Multiboot1/BIOS kernel booted in QEMU/TCG through
  GRUB2 on emulated `q35` and `pc` machines.
- Serial console only. No shell, terminal emulator, graphical session, login,
  users or permissions management.
- Three fixed tasks: the built-in PID 1 test, and two embedded static ELF
  programs (PID 2, PID 3). There is no general process creation (`fork`,
  `execve`, `spawn`), dynamic linker, `libc`, or POSIX environment.
- A fixed 96-frame 4 KiB physical page pool, a 512-page user window, and a
  16-page eager anonymous `mmap` region. No demand paging, copy-on-write,
  swap, `brk`, `mprotect`, or file-backed mappings.
- Cooperative round-robin scheduling plus timer preemption that is armed only
  after a specific built-in policy-denied call. It is not a general
  preemptive scheduler.
- A volatile in-kernel RAMFS with 16 files, 128-byte paths, and 4096-byte
  files. No persistent filesystem, block driver, or disk.
- No network stack, sockets, NIC driver, USB, input, audio, display, GPU, or
  power management. ACPI tables are parsed diagnostically only.
- A single CPU. No SMP, AP startup, IOAPIC/LAPIC programming, or APIC timer.
- No Linux/Windows/Android/macOS binary runtime. Linux-origin code is not
  used as the kernel; compatibility crates are host-tested models only.
- No LLM/AGI runtime, accelerator driver, tensor scheduler, model store, or
  sandboxed autonomous agent service.
- Verification is QEMU/TCG only. It has never booted on physical hardware,
  under UEFI, or with KVM acceleration. There has been no external security
  audit.

"The tests pass" means the small boot contract is internally consistent. It
does **not** mean the system is ready for daily work, gaming, coding,
security testing, LLM serving, or autonomous agents.

## 2. Capability reality matrix

Scores describe the native Alphex kernel today, not hope or host-side models.

| Goal | Native kernel today | What is missing for real use | Hard dependency / blocker |
|---|---|---|---|
| **Coding** | Not usable. Only two embedded test ELFs run. | Process creation, persistent FS, `libc`/ABI stability, dynamic linker, shell + coreutils, C/Rust toolchain, debugger, editor, package manager, docs, network. | First needs general processes + persistent storage + userland. |
| **Hacking / security work** (authorized labs and defensive testing only) | Not supported. No network, sockets, packet capture, containers, users, or audit subsystem. | Network stack, raw sockets with capability checks, namespaces/sandboxes, seccomp-like filters, audit logs, disk encryption, reproducible tools. | Security model and network stack; external audit. No malware or unauthorized-access features will be built. |
| **Gaming** | None. No display, GPU, audio, input, or 3D API. | Display/GPU drivers, compositor, input/audio stacks, Vulkan/OpenGL (Mesa-class), shader stacks, game compatibility layer (Wine/Proton-class or VM passthrough), performance tuning. | GPU vendor support is a multi-year effort; anti-cheat and DRM are separate ecosystem blockers. |
| **Daily work / productivity** | None. No GUI, browser, printing, suspend/resume, VPN, office apps, accounts, updates. | Desktop environment, browser engine, file manager, audio/video, printing, network security, reliable suspend/resume, backups, signed updates. | Needs a complete platform and hardware validation, not a kernel demo. |
| **Running an LLM locally** | None. No accelerator driver, model runtime, or large memory management. | GPU/NPU support, unified memory/large mappings, inference runtime (e.g. a ported open inference engine), quantized model formats, tokenizer, batching, model store, sandboxed serving, thermal/power control. | Current dev machine (~4 GB RAM, no dGPU) cannot verify meaningful local inference; real hardware is required. |
| **Running an AGI** | None, and no AGI exists to run. | An OS can provide agent scheduling, tool sandboxing, persistent memory, policy-gated capabilities, audit, checkpoint/recovery, and multi-node orchestration. It cannot itself create AGI. | AGI is an open research problem, not an OS feature. Any claim otherwise would be dishonest. |

## 3. What "high-end OS" must mean here

A serious high-end OS is judged by evidence, not branding:

1. **Boots reliably** on named physical hardware through UEFI/BIOS, with
   recovery and rollback.
2. **Has a stable, documented ABI** and can build and run real programs from
   source without hidden host dependencies.
3. **Protects users:** least privilege, capability/namespace isolation,
   W^X, KASLR/SMEP/SMAP/CET-class hardening where available, IOMMU support,
   audited updates, secrets never stored in world-readable files.
4. **Persists data safely:** journaling/checksummed filesystem, crash
   consistency, encryption, backups, quotas.
5. **Talks to hardware and networks** through maintainable drivers with
   fault handling and DMA/IOMMU safety.
6. **Schedules fairly and predictably** under load: preemption, priorities,
   affinity, resource accounting and limits.
7. **Can be developed on:** compiler/toolchain, debugger, profiler, package
   manager, reproducible builds, CI, fuzzing, and clear contribution rules.
8. **Has a compatibility strategy** instead of pretending to be compatible:
   native ABI first, optional Linux ABI/container layer, optional
   Wine/Proton-class gaming layer or VM fallback, with an honest per-app
   matrix.
9. **Has independent security review and hardware qualification.** Internal
   tests are not a certification.

## 4. Strategic choice: two tracks, not one slogan

There are two legitimate paths, and they should not be confused:

### Track A — Native Alphex kernel (long-term research/product bet)

Own boot flow, Rust kernel, native ABI, capability/Blood policy, scheduler,
drivers and userland. This is the current M-series work (`kernel/alphex-boot`,
`alphex-kernel`, `alphex-abi`). It is the only path that can honestly claim an
own kernel. It is also the slowest path to a daily-driver machine: a usable
desktop/gaming/LLM OS from scratch is a multi-year, multi-engineer program,
far beyond a single 4 GB development host.

### Track B — Alphex Linux-based product (near-term usable system)

The repository's earlier Linux-distribution direction can produce a usable
Desktop/Server system much sooner by reusing the Linux kernel and existing
drivers, while keeping Alphex services, Blood policy, branding and app
routing as the differentiating layer. This does not provide an own kernel
and must not be described as one.

**Recommendation:** pursue both honestly and label artifacts clearly. If the
near-term goal is "a working high-end OS for coding/work/gaming/LLM", Track B
is the realistic route while Track A matures. If the goal is strictly "our
own kernel", Track A needs a staged program, real hardware, and years of
sustained engineering. Do not market Track A as already capable.

## 5. Native-kernel target architecture

The current bring-up kernel is intentionally monolithic. Scaling it requires
explicit module boundaries and a security model:

```text
Firmware (UEFI/BIOS)
  -> Kernel core (no_std Rust, capability kernel)
       - boot/ACPI/APIC/SMP/timers
       - physical memory, virtual memory, demand paging, COW, mmap
       - scheduler (preemptive, priorities, affinity, accounting)
       - processes/threads, signals, syscall ABI
       - IPC, capabilities, namespaces, audit hooks
       - Blood policy enforcement point (deterministic, no model authority)
  -> HAL (unsafe confined here, reviewed per driver)
       - PCIe, virtio, NVMe/AHCI, xHCI, NIC, display/GPU, audio
  -> Userland services (least privilege)
       - device/FS/network servers or in-kernel drivers chosen per risk
       - init/service manager, login, shell, package manager
       - window system, toolchain, browser, compatibility runtimes
       - LLM/agent runtime as unprivileged, policy-sandboxed services
  -> Compatibility layer (optional, documented limits)
       - Linux ABI/ELF loader and containers
       - Wine/Proton-class layer or VM fallback for games
```

Rules:

- Keep Rust safe outside HAL and port I/O; every `unsafe` block documents
  its invariant and gets review.
- Models and AI services never receive kernel authority. They propose; the
  deterministic policy layer and kernel enforce.
- Blood policy remains declarative and human-auditable; no dynamic
  self-modifying security policy by a model.
- Verify on one architecture and a small named hardware set before claiming
  broad support. x86_64 first; ARM64 later only with real hardware.
- Prefer one small, tested path over many half-ported subsystems.

## 6. Native-kernel stages (K10 onward)

Each stage is complete only when its acceptance evidence exists: automated
tests, QEMU logs, physical-hardware logs where applicable, docs updated, and
an honest list of limitations. Timeline/effort is relative because team size
and hardware access dominate; no fake completion dates.

### K10 — General execution foundation (size: M, prerequisite for everything)

- Replace the fixed-three-task prototype with a PID allocator and general
  process/thread lifecycle.
- General preemptive round-robin with time-slice accounting, priorities and
  affinity hooks; timer preemption independent of a special test syscall.
- `fork`/`clone`-equivalent, `execve`-equivalent, waitpid multiple children,
  signals, exit/zombie handling, kernel/user stack allocation.
- Full exception handling (not log-and-halt), page-fault entry path, kernel
  panic recovery policy and crash logs.
- **Exit gate:** at least 16 ring-3 processes created/destroyed in stress
  tests under QEMU; no starvation; no leaked frames; all syscalls/wait
  semantics tested; boot logs reproducible.

### K11 — Complete virtual memory (size: L)

- Demand paging, copy-on-write, zero-fill-on-demand, file-backed `mmap`,
  `mprotect`, `brk`, guard pages, stack growth, page-fault handling.
- Reverse mapping or equivalent accounting for COW and eviction; frame
  reclamation on process teardown verified by leak tests.
- Basic swap or compressed memory only after core VM is stable.
- **Exit gate:** VM test suite (COW correctness, OOM rollback, mmap/munmap/
  mprotect, fork+exec) and stress tests under memory pressure pass.

### K12 — Kernel robustness and security baseline (size: L)

- Syscall fuzzing, malformed ELF fuzzing, pointer-race tests, fault-injection
  tests for OOM and bad user memory.
- User/kernel copy hardening, SMEP/SMAP, NX/W^X everywhere, stack canaries,
  KASLR (where feasible), guard pages, canary/poison checks.
- Capability model generalized beyond two fixed mailboxes: objects, rights,
  revocation, delegation; namespaces/sandbox primitives.
- Threat model and external security audit before any multi-user claims.
- **Exit gate:** fuzz campaigns run with no known critical findings; audit
  report reviewed and issues fixed or documented.

### K13 — Firmware, SMP and real hardware (size: XL)

- UEFI boot path with fallback, ACPI table use beyond diagnostics, APIC/
  IOAPIC/MSI, AP startup, SMP locking and per-CPU data, high-resolution
  timers, power off/reboot/suspend groundwork.
- Boot on at least one named physical x86_64 laptop/desktop; serial or
  framebuffer console; KVM acceleration in CI where available.
- **Exit gate:** physical boot log, SMP stress test, interrupt/timer test,
  ACPI shutdown, reproducible boot on named hardware.

### K14 — Persistent storage and filesystem (size: L)

- PCIe/virtio block, NVMe and/or AHCI; interrupts and DMA with IOMMU-safe
  mapping; block cache; partition tables.
- Persistent journaling/checksummed filesystem (ext4 or a documented
  Alphex-native FS; reuse only with license/provenance review), FAT32 for
  exchange, permissions, quotas, crash consistency, encryption-ready design.
- VFS layer; RAMFS kept only as initramfs/temp.
- **Exit gate:** write/fsync/crash/reboot persistence tests; corrupted-image
  handling; fsck/recovery path; QEMU and physical NVMe/SATA validation.

### K15 — Networking and isolation (size: L)

- NIC drivers (virtio-net first, then one real NIC), IP/ARP/ICMP/UDP/TCP,
  sockets, DHCP/DNS resolver, loopback, packet capture with capability
  checks, firewall hooks.
- User/group identity, login, permissions, namespaces/sandboxes, audit log.
- TLS and update transport live in userland, not kernel.
- **Exit gate:** two-node ping/TCP test, file transfer, unprivileged service
  confinement, negative security tests, packet-capture lab test.

### K16 — Developer userland and toolchain (size: XL)

- Stable syscall ABI v2 (versioned), `libc`/runtime, dynamic linker, ELF
  loader with proper ASLR/RELRO where applicable, threading/TLS/futex.
- Shell, coreutils, init/service manager, user/logging, package manager with
  signed packages, native compiler toolchain (or verified port), debugger and
  profiler, editor, build tools, offline docs.
- Linux ABI subset/container runtime only as an explicitly optional layer
  with a compatibility matrix; do not call it native support.
- **Exit gate:** boot to login on QEMU + physical hardware, build and run a
  real native program from source, install/update/rollback a signed package,
  persist files across reboot, run automated compile/test workload.

### K17 — Desktop, graphics, audio and input (size: XL)

- Framebuffer/display drivers, modesetting, compositor/window protocol,
  keyboard/mouse/touchpad (xHCI/HID first), audio output, fonts, clipboard.
- GPU strategy must be chosen explicitly: vendor-native drivers (very large),
  reused open components after license review, or initially software
  rendering with a documented resolution/performance ceiling.
- Port Vulkan/OpenGL stack only with real GPU support; Mesa-class work is a
  project of its own.
- **Exit gate:** daily usable graphical session on named hardware; video
  playback, browser rendering, suspend/resume and input/audio tests.

### K18 — Application compatibility and gaming (size: XL)

- Native apps first; optional Linux ABI runtime/containers for developer
  tools; evaluate Wine/Proton-class compatibility or GPU-passthrough VM for
  games; document anti-cheat/DRM limits honestly.
- **Exit gate:** a published matrix of named apps/games (version, hardware,
  FPS, known failures). No "runs all games/apps" claim.

### K19 — LLM and autonomous-agent runtime (size: XL, hardware-bound)

- Driver/scheduler support for accelerators actually available to the
  project; unified/large-memory mapping; power/thermal control.
- Port or integrate an open inference engine (tokenizer, quantized formats,
  batching, KV-cache memory management) as an unprivileged service.
- Model store with provenance/hashes; sandboxed tool execution; per-agent
  capabilities and quotas; full audit; deterministic Blood policy gates for
  every externally consequential action; checkpoint/restart; multi-node
  scheduling.
- **Exit gate:** measured tokens/sec and memory usage on named hardware for
  named open models; sandbox-escape and policy-bypass tests; no model holds
  kernel privilege. "AGI runtime" remains only a hosting platform; do not
  claim AGI capability.

### K20 — Installer, release and qualification (size: XL, continuous)

- Installer, partitioning/encryption, signed reproducible images, SBOM,
  atomic updates with rollback, recovery media, hardware compatibility list,
  crash reporting with privacy controls, documentation, support process.
- External security audit and published limitations.
- **Exit gate:** clean install on bare metal from release media, update and
  rollback without data loss, signed provenance verified, known-issues list.

## 7. Nearer-term M10 kernel increment (concrete first coding task)

Before K10–K20, the next code milestone on the current prototype should stay
small and testable:

**M10a — Scheduler honesty:** implement general time-slice preemption that
does not depend on a special denied syscall, with per-process slice counters
and deterministic test hooks, while keeping the existing syscall trace
verifiable. Add a dedicated stress ELF or test mode rather than scrambling
the existing deterministic trace.
**M10b — Process lifecycle:** add a general spawn/create path for more than
two embedded tasks, a PID allocator, and multi-child wait/reap.
**M10c — Persistent storage bring-up:** virtio-blk + a minimal on-disk
filesystem read/write path with reboot persistence test.

These are development proposals, not implemented features. They require the
architecture decisions in §4 and real tests; do not report them complete
until evidence exists.

## 8. Non-negotiable honesty rules for this program

- Do not call the project a super OS, AGI OS, or gaming OS until the matching
  acceptance gates pass on named hardware with reproducible evidence.
- "Host-tested model" is not "integrated subsystem". "Boots in QEMU" is not
  "works on hardware". "Has an API" is not "supports apps".
- Do not claim LLM/AGI capability without measured runs, model hashes,
  hardware details and sandbox evidence.
- Do not promise universal Windows/macOS/Android compatibility. Compatibility
  layers are per-app, versioned and limited.
- Do not add offensive security features for unauthorized access. Security
  work is for authorized testing, defense and isolation only.
- Never put credentials in Git remotes, docs, logs or tests. Rotate exposed
  tokens immediately and use a credential helper or short-lived auth.

## 9. What is needed outside code

- **Hardware:** a physical x86_64 test machine (ideally two), storage,
  network, display and eventually a GPU/accelerator for gaming and LLM work.
  The current 4 GB RAM / i7 / no-GPU machine cannot verify those goals.
- **Build infrastructure:** KVM-capable CI or dedicated builders, cached
  dependency mirrors, reproducible image pipeline, secret scanning.
- **People/time:** kernel, driver, filesystem, network, graphics, security
  and userland work are distinct disciplines. A realistic long-term program
  needs sustained contributors or a funded team; a solo hobby effort will
  advance slowly and should scope milestones accordingly.
- **Legal/licensing:** review every reused component (Linux drivers, Mesa,
  Wine, firmware blobs, model licenses) before integration.

## 10. Execution pilot

A realistic 7-session (about 1–2 hours per session) pilot sprint is described
in [`SPRINT-7DAY-A-B.md`](SPRINT-7DAY-A-B.md), with the dual-track decision
recorded in [`adr/0004-dual-track-product-strategy.md`](adr/0004-dual-track-product-strategy.md).
The Linux-based Track B profile and build plan is in
[`TRACK-B-LINUX-HIGH-END.md`](TRACK-B-LINUX-HIGH-END.md) with kernel
customization rules in
[`adr/0005-linux-kernel-customization-policy.md`](adr/0005-linux-kernel-customization-policy.md).
It produces groundwork and small verified increments, not a finished
high-end OS.

## 11. Decision requested

Choose the goal order explicitly:

1. **Usable product soonest:** prioritize Track B (Linux-based Alphex) while
   keeping Track A as a labeled native-kernel research path.
2. **Own kernel first, accepting years:** commit to Track A and K10→K20 with
   hardware and security gates; keep the current prototype honest.
3. **Both:** ship Track B for near-term users and fund Track A milestones in
   parallel, with separate release labels and no cross-claiming.

Until that choice is made and evidence exists, the correct answer to "is it a
Super OS?" is: **no — it is a promising small Rust kernel prototype with a
clear roadmap, not a high-end operating system yet.**
