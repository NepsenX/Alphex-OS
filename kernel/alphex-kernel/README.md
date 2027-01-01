# alphex-kernel (Milestone M1–M4 scaffold)

Host-testable, `no_std`-compatible kernel core primitives:

- page-aligned physical/virtual address types
- fixed-size physical frame bitmap allocator
- bounded physical memory map with overlap rejection and frame-allocator population (`memory_map`)
- safe, allocation-free bump heap over a caller-provided byte buffer with stats and reset (`heap`)
- bounded, panic-free ELF64 validation with W^X and entry checks (`elf`)
- explicit capability rights, capability entries and capability table (grant/derive/revoke)
- bounded scheduler model (classes, priority, budgets)
- bounded allocation-free IPC message queue
- page mapping flags with W^X validation
- bounded software x86_64 4-level page-table model with canonical checks, map/unmap/protect/translate and W^X enforcement (`vm`)
- draft native syscall numbers and structured errors
- bounded syscall dispatcher with per-task capabilities and IPC inboxes, shared page-table model, monotonic clock and telemetry (`dispatcher`)

Status: **early scaffold only**. This is not a bootable kernel image. Missing
pieces: architecture entry, UEFI/Limine boot, real page-table construction,
interrupts, timer, scheduler runtime, IPC syscalls, drivers, userspace loader
and Blood kernel policy enforcement. The memory map, heap and ELF parser are
host-tested host primitives (M2/M3), not yet wired into a boot path. The
software page-table model (`vm`) is also host-tested only; real CR3/page-table
programming belongs to the architecture boot crate. The syscall dispatcher
(`dispatcher`) is a host-testable kernel-call model for M3/M4; it is not yet
wired into a trap entry or userspace loader.

Build/test on a normal host:

```bash
cargo test -p alphex-kernel
```

Direct `rustc` verification:

```bash
<toolchain>/bin/rustc --edition=2024 --test kernel/alphex-kernel/src/lib.rs -o /tmp/alphex-kernel-dispatch-test
/tmp/alphex-kernel-dispatch-test   # 76 tests: 53 existing + 23 dispatcher tests
<toolchain>/bin/rustc --edition=2024 --crate-type rlib kernel/alphex-kernel/src/lib.rs -o /tmp/libalphex_kernel_dispatch.rlib
```
