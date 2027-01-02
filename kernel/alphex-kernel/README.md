# alphex-kernel (Milestone M1–M4 scaffold)

Host-testable, `no_std`-compatible kernel core primitives:

- page-aligned physical/virtual address types
- fixed-size physical frame bitmap allocator
- bounded physical memory map with overlap rejection and frame-allocator population (`memory_map`)
- safe, allocation-free bump heap over a caller-provided byte buffer with stats and reset (`heap`)
- bounded, panic-free ELF64 validation with W^X and entry checks (`elf`)
- explicit capability rights, capability entries and capability table (grant/derive/revoke)
- bounded scheduler model (classes, priority, budgets)
- host-tested fixed-capacity preemptive time-slice scheduler model (`preemptive`, 5 deterministic tests: slice expiry, blocked-task exclusion/wakeup, normal-class starvation bound, realtime-class dominance, idle/invalid input)
- host-tested fixed-capacity process lifecycle model (`lifecycle`, 9 deterministic tests: 64-slot table, parallel PIDs starting at 1, spawn/run/preempt/block/unblock/exit/wait_child/wait_any, zombie retention until reap, lowest-PID deterministic wait, orphan reparenting, kernel-owned auto-reap, capacity/invalid-transition errors)
- bounded allocation-free IPC message queue
- page mapping flags with W^X validation
- bounded software x86_64 4-level page-table model with canonical checks, map/unmap/protect/translate and W^X enforcement (`vm`)
- draft native syscall numbers and structured errors
- bounded syscall dispatcher with per-task capabilities and IPC inboxes, shared page-table model, monotonic clock and telemetry (`dispatcher`)
- per-process user virtual-memory model over the bounded user window: anonymous demand-zero `mmap`, partial `munmap`, `brk` heap, fork-style COW sharing, frame reference counts, and R/W/X/NX validation (`user_mm`)

Status: **early scaffold only**. This is not a bootable kernel image. Missing
pieces: architecture entry, UEFI/Limine boot, real page-table construction,
interrupts, timer, scheduler runtime, IPC syscalls, drivers, userspace loader
and Blood kernel policy enforcement. The memory map, heap and ELF parser are
host-tested host primitives (M2/M3), not yet wired into a boot path. The
software page-table model (`vm`) is also host-tested only; real CR3/page-table
programming belongs to the architecture boot crate. The syscall dispatcher
(`dispatcher`) is a host-testable kernel-call model for M3/M4; it is not yet
wired into a trap entry or userspace loader. The `user_mm` address-space model
is likewise host-tested only: it tracks virtual mappings, frame reference
counts and COW/zero-fill metadata without storing page contents, and is not yet
wired into `kernel/alphex-boot` or hardware page tables.

The `preemptive` time-slice scheduler model (5 tests) and `lifecycle`
process-lifecycle model (9 tests) are **host-tested models only**; they are
**not wired into the boot kernel** (`kernel/alphex-boot` links only `elf` and
`uservm` from this crate). No serial markers, `BOOT-TEST.md` or `syscall.md`
changes depend on them.

Build/test on a normal host:

```bash
cargo test -p alphex-kernel
```

Direct `rustc` verification:

```bash
<toolchain>/bin/rustc --edition=2024 --test kernel/alphex-kernel/src/lib.rs -o /tmp/alphex-kernel-dispatch-test
/tmp/alphex-kernel-dispatch-test   # 143 tests (including 29 user_mm tests, 5 preemptive, 9 lifecycle)
<toolchain>/bin/rustc --edition=2024 --crate-type rlib kernel/alphex-kernel/src/lib.rs -o /tmp/libalphex_kernel_dispatch.rlib
```
