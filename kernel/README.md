# Alphex independent kernel

Alphex is an ASI-native independent operating system, not a Debian/Ubuntu derivative and not an upstream Linux-kernel fork. The kernel is planned as a capability-based microkernel for two editions: Desktop (visual ASI workstation) and Server (headless execution fabric).

## Trusted core

- CPU privilege and exception/interrupt dispatch.
- Virtual address spaces and physical-page allocation.
- Thread/process lifecycle and deterministic scheduling.
- Capability enforcement and bounded IPC.
- Timers and safe hardware ownership boundaries.

## User-mode services

ADI device providers, UPUP hardware observation, AARI/DSA planning, storage, networking, accelerator runtimes, telemetry, checkpointing and higher-level services should run isolated outside the privileged core when practical.

## Boot target and first vertical slice

The first bring-up target is x86_64 UEFI in QEMU. Implement a reproducible boot path, serial diagnostics, memory-map validation, allocator, virtual memory, IDT/timer, isolated tasks, scheduler and capability-checked IPC before attempting the full Desktop or Server experience.

## Linux source policy

Linux-origin code may be reused only after a per-file license/SPDX and dependency audit, provenance record, and portability review. Kernel-internal Linux drivers are not assumed portable; adapt them to Alphex Driver Interface (ADI). Linux user-space ABI compatibility is a separate subsystem.

## Current status

This directory contains architecture documentation. There is no bootable independent Alphex kernel implementation yet. The SDL2 Desktop preview and Docker/noVNC harness use the host kernel and are not Alphex boot.
