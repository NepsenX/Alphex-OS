# Alphex Kernel

## Product rule

Alphex is **not intended to be a Debian/Ubuntu-based distribution or a Linux-kernel rebrand**. Its target is an independent operating system with its own kernel, native system ABI, boot flow, service model and Desktop/Server experiences.

Linux is a source of reusable engineering work and a compatibility target. It is not the kernel that the planned Alphex OS boots.

## Kernel architecture

The initial kernel design is a capability-based microkernel:

- The trusted kernel core owns CPU scheduling, virtual memory, interrupt dispatch, timers, inter-process communication, capability checks and process/thread lifecycle.
- Filesystems, networking, device management, display, audio and higher-level system services run outside the privileged kernel where practical.
- Drivers use the Alphex Driver Interface (ADI), with explicit device ownership, memory mapping and message-based request queues.
- The first target is x86_64 UEFI in QEMU. Additional PC hardware and ARM64 follow only after a repeatable boot/test path exists.
- A native Alphex desktop compositor/window system and a separate headless Server profile sit above the same kernel and core services.

This is an engineering direction, not an implementation claim. The kernel is not yet bootable.

## Linux source reuse

Linux code may be reused only after source-level review:

1. Identify the exact source file, copyright holders and SPDX license.
2. Confirm the file's license and all included dependencies.
3. Record the upstream URL, commit, local modifications and required notices.
4. Confirm the resulting component can be distributed under compatible terms.
5. Add tests that prove the port behaves correctly with Alphex's own interfaces.

The Linux kernel as a whole is GPL-2.0-only with an explicit syscall exception. Reusing kernel code does not make that code license-free. Imported GPL code must retain its licensing and attribution obligations.

Linux kernel-internal driver APIs are not stable external interfaces. Most in-tree drivers are coupled to Linux-specific device, power, memory, bus and subsystem APIs. They cannot simply be copied into a different kernel and expected to work. Each driver needs an Alphex port or a tested compatibility adapter.

See:
- docs/CODE-REUSE-POLICY.md
- kernel/compat/README.md
- kernel/abi/README.md

## Linux application compatibility

Alphex will have its own native application ABI and package format. A separate Linux compatibility environment will target selected Linux user-space binaries through:

- ELF executable loading.
- Linux syscall translation.
- Required process, thread, signal, memory, file and socket semantics.
- Compatibility filesystems such as proc-style and device interfaces where required.
- Compatibility tests for real applications and libraries.

The native ABI and Linux ABI must remain separate interfaces. A Linux application is not automatically compatible merely because its file is an ELF executable.

## Exactly two editions

### Alphex Desktop OS
A graphical, human-first environment with the Alphex compositor, window manager, application hub, accessibility system, settings, file and application services, and optional AI assistance.

### Alphex Server OS
A headless environment using the same kernel and core service contracts, but with server service profiles, remote administration, storage, networking, observability, backup and recovery. The Server edition does not start a desktop session by default.

## Build status

Current status:

- Existing SDL2 desktop-shell prototype: user-space visual prototype only.
- Existing Server executable: profile smoke-test only.
- Existing Linux kernel config fragments and Linux build script: moved to research/linux-kernel-reference/; they are not the Alphex product kernel.
- Independent Alphex kernel: architecture defined; implementation and boot validation not yet complete.
- Native ABI and Linux compatibility ABI: specifications are planned; not implemented.
- Bootable Alphex ISO: not available yet.

The next engineering milestone is a minimal, independently written x86_64 kernel that boots in QEMU, reports its boot protocol and memory map, initializes a serial console, and passes deterministic kernel smoke tests. Do not call the OS bootable until that evidence exists.
