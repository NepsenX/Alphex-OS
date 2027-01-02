# Alphex OS architecture — dual-track (Track A native kernel + Track B Alphex on Linux)

> **Dual-track scope ([ADR-0004](docs/adr/0004-dual-track-product-strategy.md)):** Alphex has two
> separately labeled tracks. This document describes both and must not be read as
> claiming that the native kernel is complete or that the Linux product owns a kernel.
>
> - **Track A — Native Rust kernel prototype (M9, QEMU-verified):** `kernel/alphex-boot`,
>   `kernel/alphex-kernel`, native syscall ABI `kernel/abi/syscall.md`, Blood kernel
>   policy (`alphex-kernel-core`) and the K10–K20 program in
>   [`docs/SUPER-OS-ROADMAP.md`](docs/SUPER-OS-ROADMAP.md). It is a tiny QEMU/GRUB
>   bring-up prototype (serial console, fixed tasks, volatile RAMFS, no drivers,
>   no UEFI, no physical-hardware testing) — **not** a daily driver. Only Track A
>   may claim an Alphex-owned kernel.
> - **Track B — Alphex on Linux product:** the Debian/Linux rootfs, systemd services,
>   Rust desktop/server programs, Blood updater and packaging under
>   `scripts/build-alphex-rootfs.sh`, `packaging/` and the existing desktop/server
>   apps. It reuses the Linux kernel under
>   [ADR-0005](docs/adr/0005-linux-kernel-customization-policy.md) and must label
>   artifacts "Alphex on Linux". Its rootfs build is currently blocked on this host
>   (`debootstrap` missing, no Cargo cache), it has **no bootable installer ISO or
>   disk image**, and optional profiles are not packaged yet. See
>   [`docs/TRACK-B-LINUX-HIGH-END.md`](docs/TRACK-B-LINUX-HIGH-END.md).
> - Verified state: [`docs/IMPLEMENTATION-STATUS.md`](docs/IMPLEMENTATION-STATUS.md);
>   sprint plan: [`docs/SPRINT-7DAY-A-B.md`](docs/SPRINT-7DAY-A-B.md).
>
> The rest of this file until the Track A section describes **Track B**.

## Track B — Alphex on Linux (product track)

### Product definition

Alphex on Linux is a customized Linux distribution, not an independent kernel and not a Linux userspace emulator. It ships two editions over one shared Linux base:

- **Desktop:** graphical Alphex workstation.
- **Server:** headless Alphex workload and service host.

Both editions use the same Linux kernel baseline, ABI, Rust system services, Blood policy language, update trust model, ADI provider interfaces and package/runtime registry. The distribution-supplied Linux kernel ships the kernel image, modules, firmware policy and security updates; Alphex publishes a configuration fragment (`kernel/configs/alphex-x86_64.fragment`) as feature intent, which must still be verified against the actual built kernel.

### Layers

1. **Linux kernel:** process scheduling, virtual memory, drivers, filesystems, networking, namespaces, cgroups, seccomp and device isolation. Alphex initially consumes the distribution-supplied kernel and does not maintain a fork.
2. **ADI providers:** narrow, explicit adapters for telemetry the Linux kernel already exposes through documented interfaces such as /proc, /sys and selected device APIs. The initial Rust provider reads CPU tick counters from /proc/stat and memory from /proc/meminfo. GPU and storage metrics remain Unknown until implemented.
3. **UPUP:** validates, timestamps and transports approved ADI observations. It does not inspect hidden registers, bypass permissions or act as a physical processor.
4. **AI services:** Rust user-space estimators and workload advisers. AI has no direct kernel authority; privileged operations are checked by normal OS policy and the kernel.
5. **Alphex system services:** Blood updater, app router, desktop/server services, system monitor and workload coordinator.
6. **Applications:** native Linux applications first, with optional compatibility runtimes for selected external formats.

### AI, UPUP and ADI relationship

~~~text
Linux drivers / kernel accounting
        | exposed telemetry only
        v
      ADI provider
        v
   UPUP validation
        v
 Rust AI / workload adviser
        | proposals only
        v
Alphex policy service
        | approved request
        v
Linux kernel enforcement
~~~

AI does not run in privileged kernel context. A model cannot directly set capabilities, load drivers, change kernel parameters or turn off isolation. The policy service requests bounded operations; Linux enforces the resulting controls.

### Blood update chain

Blood 1.0.0 policy -> HTTPS manifest -> Ed25519 verification -> bounded package download -> SHA-256 verification -> staged package. Activation is blocked until signed A/B boot slots, anti-rollback state and recovery are tested. The repository's example key is intentionally unset.

### App runtimes

- Linux ELF, .deb, Flatpak and AppImage use native Linux facilities.
- Windows PE installers/executables use Wine when installed; support is per-application.
- Android APKs use Waydroid when a supported Binder-enabled Linux kernel and graphics/session configuration are present.
- macOS bundles have no general compatibility promise on Linux. Darling is experimental and does not provide universal macOS GUI support. macOS virtualization has separate hardware and licensing constraints.

### Browser

Blood Browser is a Rust host for the native platform WebView (WebKitGTK on Linux). It is not a browser engine written from scratch. Browser security depends on the platform engine's sandboxing, updates and configuration.

### Security boundaries

The Linux kernel remains the authority for process isolation and resource enforcement in Track B. The App Router never silently elevates an installer. Blood rejects unsigned or non-HTTPS updates. UPUP rejects impossible telemetry and keeps missing values explicitly Unknown.

Known Track B packaging gaps: the canonical update service unit is `packaging/linux/alphex-bloodd.service` (installed by the rootfs builder), while `packaging/systemd/alphex-bloodd.service` is a stale duplicate awaiting cleanup; the `alphex` service user is a member of `sudo` in the generated rootfs (least-privilege work remains), and `alphex-bloodd.service` currently runs as `User=root` while the rootfs builder disables it by default.

## Track A — Native Rust kernel prototype (M9, QEMU-verified)

Track A aims for an Alphex-owned boot flow, kernel core, native ABI, scheduler, capability model, IPC and Blood kernel policy enforcement. Its current verified artifact is:

- `kernel/alphex-boot`: an M9 Multiboot1/BIOS ELF booted in QEMU/GRUB (`q35` and `pc`, TCG) with a static `no_std` core, serial console, GDT/TSS, IDT/PIC/PIT, ring-3 user mode, native syscall ABI (`int 0x80` plus a `syscall` fast path for zero-argument `getpid`), two embedded static ELF programs (three fixed tasks total), per-process W^X page tables, a bounded RAMFS, fixed IPC/capability tables, anonymous `mmap`/`munmap` and wait-timeout/reap, plus diagnostic ACPI table parsing. There is no general process creation, persistent filesystem, network, display/GPU, SMP, UEFI handoff or physical-hardware verification, and no external security audit.
- `kernel/alphex-kernel`: host-tested `no_std` primitives (143 tests), including page-frame allocator, heap, ELF64 validation, capability table, scheduler and preemptive-scheduler models, process-lifecycle model, IPC, software page tables, syscall dispatcher and user virtual-memory model. The preemptive scheduler and lifecycle models are host-tested only and are **not** wired into the boot kernel; only `elf` and `uservm` are linked into it.
- Shared contracts/crates: `alphex-abi` (native syscall ABI, linked into the boot kernel), `alphex-kernel-core` (Blood kernel policy, linked into M9), `alphex-ramfs` (linked into M8/M9) and `alphex-platform::acpi` (diagnostic parse in M9). Other Rust crates are host-testable models or Track B user-space services, not integrated kernel subsystems.

Track A's limits and staged K10–K20 roadmap are in [`docs/SUPER-OS-ROADMAP.md`](docs/SUPER-OS-ROADMAP.md); boot evidence is in `kernel/alphex-boot/BOOT-TEST.md`. Systematic Linux-source reuse for Track A is governed by [`docs/CODE-REUSE-POLICY.md`](docs/CODE-REUSE-POLICY.md); Track B reuses the Linux kernel and Debian/GPL components under their own licenses. No claim of a "super OS" or "super kernel" is permitted without measured acceptance evidence on named hardware.
