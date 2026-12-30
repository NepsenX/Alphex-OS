# Alphex Boot Chain

Target boot flow:

UEFI firmware → Alphex Boot Manager → Alphex Kernel → early system services → selected edition profile.

The first development milestone may use a pinned, well-documented third-party bootloader protocol to reach the kernel in QEMU. The bootloader is a temporary bring-up tool; it is not the Alphex kernel and does not determine the user-facing OS identity.

Boot requirements:

- x86_64 UEFI in the first milestone.
- Verified kernel image format and memory map.
- Serial console diagnostics for headless testing.
- Framebuffer handoff as a later Desktop milestone.
- Explicit kernel command line and edition selection.
- Failure-safe boot entries and recovery path before physical installation.

A native Alphex Boot Manager, secure boot chain, signed updates and rollback are later milestones. No installer should overwrite a user's existing boot entry or disk without explicit confirmation.
