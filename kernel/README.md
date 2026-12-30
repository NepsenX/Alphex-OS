# Alphex Rust kernel foundation

The active kernel contract source is the no_std Rust crate at crates/alphex-kernel-core.

It currently provides allocation-free capability masks, resource-envelope comparisons, and deterministic task-state transition validation. It does not yet contain the UEFI boot path, page tables, physical memory allocator, interrupts, timer, actual scheduler, IPC transport, drivers, or a bootable kernel image.

AI and UPUP outputs remain advisory. Deterministic kernel policy must remain authoritative.
