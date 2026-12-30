# Alphex Kernel Core — source tree contract

This directory is reserved for the independent Alphex kernel implementation. It must not contain an upstream Linux kernel copied wholesale or a Debian kernel build.

The initial kernel target is x86_64 UEFI in QEMU. The first vertical slice is deliberately small:

1. Boot using a documented, pinned boot protocol.
2. Enter a known CPU mode and establish a kernel stack.
3. Initialize serial diagnostics and panic reporting.
4. Read and validate the firmware/bootloader memory map.
5. Initialize a physical-page allocator.
6. Initialize virtual memory and a kernel address-space boundary.
7. Configure the interrupt descriptor table and APIC timer.
8. Start one kernel task and a deterministic scheduler test.
9. Add capability-checked IPC between two isolated tasks.
10. Start the first user-mode system service.

Every milestone requires a reproducible build, QEMU boot log, test output and a documented known limitation. No successful compile alone counts as a boot test.

The first implementation should prefer C and a small amount of architecture assembly until the project confirms its low-level language and toolchain policy. Do not introduce a language or dependency only because it is fashionable.
