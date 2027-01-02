# alphex-boot (Milestone M9 bring-up)

Minimal `no_std`/`no_main` Multiboot1 x86_64 kernel image.

## Implemented

- Multiboot1 header at the start of `.text` (magic `0x1BADB002`, flags `0x3`,
  valid checksum), placed at file offset 4096 (within the required first
  8192 bytes) and covered by the R E `.text` PT_LOAD segment
- entry `_start` at `0x10000c` (linker script `linker.ld`, linked at 1 MiB)
- real 32-bit protected-mode bring-up stub (`.code32`):
  - saves the Multiboot1 `EAX` magic and `EBX` info pointer before explicitly
    zeroing `.bss` and `.ubss` (`rep stosb` over `__bss_start..__bss_end` and
    `__ubss_start..__ubss_end`; the standalone image has no loader-cleared
    NOBITS), then sets up the bootstrap stack
  - builds identity-mapping page tables in `.bss`: one 4 KiB PML4, one PDPT,
    one PD with 512 × 2 MiB pages covering the first 1 GiB
  - sets `CR3`, `CR4.PAE`, `CR4.OSFXSR` and `CR4.OSXMMEXCPT` (`CR4 = 0x620`
    bits), `EFER.LME`, `EFER.NXE` (`0x900`), `CR0.PG | CR0.PE`
  - loads a transitional GDT and far-returns into 64-bit code at
    `alphex_boot64_entry`, which loads data segments and calls
    `alphex_kmain(magic, info_ptr)`
- 16 KiB bootstrap stack in `.bss` (`kstack`..`kstack_top`, 16-byte aligned
  top)
- COM1 UART initialization (`0x3F8`, 8N1, FIFOs enabled) and polling output
- 7-entry x86_64 GDT: null `0x00`, kernel code `0x08`, kernel data `0x10`,
  **user data index 3 / selector `0x1B`**, **user code index 4 / selector
  `0x23`**, and a 16-byte available TSS descriptor at `0x28`. User data
  precedes user code so `sysretq` can derive both selectors from
  `STAR[63:48] = 0x10`: SS = `(0x10 + 8) | 3 = 0x1B`, CS = `(0x10 + 16) | 3 =
  0x23`; `STAR[47:32] = 0x08` gives `syscall` kernel CS `0x08`/SS `0x10`.
  Loaded with `lgdt`; CS reloaded via far return and DS/ES/SS reloaded with
  `0x10`; a 104-byte TSS is initialized with `rsp0` pointing at
  `SYSCALL_STACK` and loaded with `ltr` (I/O bitmap base set past the limit)
- three static ring-0 stacks in `.bss`: `SYSCALL_STACK` 32 KiB (PID 1,
  initial boot, and the `syscall` fast entry), `KSTACK_P2` 24 KiB (PID 2),
  and `KSTACK_P3` 24 KiB (PID 3). On every process switch (yield, exit, wait,
  timer preempt, wait timeout) `set_kernel_stack(top)` updates `TSS.rsp0` so
  each ring-3 entry starts at that process's distinct stack top; boot logs
  `ALPHEX_KSTACK_LOAD pid=2 sp0=0x<hex>` and `pid=3`. The boot stack keeps
  32 KiB because `scheduler_exit -> load_process -> parse_elf64` peaks near
  16.2 KiB of stack (the returned `Elf64Image` with its segment table
  dominates); a 16 KiB stack overflowed into adjacent `.bss` statics in early
  M8 testing. M9 reduced the per-PID stacks from 32 KiB to 24 KiB (still above
  the 16.2 KiB peak) so `.bss` ends below 2 MiB and `.utext` stays at
  `0x200000` in the user window.
- static 256-entry IDT loaded with `lidt`, with 64-bit interrupt gates for:
  - vectors 0, 3, 6, 8, 13, 14 (`#DE`, `#BP`, `#UD`, `#DF`, `#GP`, `#PF`)
  - IRQ vectors 32..47
  - DPL=3 `int 0x80` syscall gate
- assembly stubs for CPU exceptions calling a common Rust handler that logs the
  exception name and error code in hex to COM1, then halts (except the
  intentional breakpoint probe below)
- Multiboot1 info validation and memory-map parsing with bounds checks; the
  `ALPHEX_MEMORY_MAP regions=<n> usable_kib=<n>` marker reports available
  (type 1) regions, falling back to `mem_upper` when the mmap is absent or
  malformed
- 256 KiB static kernel heap in `.bss` implementing `GlobalAlloc`
  (`alloc`/`dealloc`/`realloc`, first-fit free list with splitting and
  coalescing, spin-locked) and a self-test that allocates, frees, and reuses
  memory, reported as `ALPHEX_HEAP_OK heap_kib=<n> reused=<n>`
- intentional `int3` breakpoint recovery test: the `#BP` handler recognises the
  probe, logs `ALPHEX_BREAKPOINT_RECOVERED`, and returns through `iretq`; any
  unexpected breakpoint logs `ALPHEX_EXCEPTION` and halts
- 8259 PIC remap (IRQ0-15 -> vectors 32-47) and PIT channel 0 at ~100 Hz;
  IRQ stubs preserve registers, pass the vector and 21-qword IRQ frame pointer
  to a Rust handler, send EOI, and return with `iretq`; spurious IRQ7/IRQ15
  are handled without EOI
- `alphex_kmain` prints the received magic/info pointer, runs the M3 checks,
  enables interrupts, waits (bounded) for at least 3 PIT ticks, then prints
  `ALPHEX_TIMER_OK ticks=<n>` and `ALPHEX_BOOT_OK`
- M5 native ABI v1 dispatcher: a tiny `.utext` ring-3 program and `.ubss`
  stack live at 2 MiB in separate RX/RW-NOLOAD ELF segments (W^X preserved in
  the ELF); a DPL=3 `int 0x80` gate (vector 0x80) enters a stub that saves GPRs
  and calls `alphex_syscall_handler`. The handler logs
  `ALPHEX_USER_SYSCALL seq=<n> nr=<raw> cpl=<n>`, rejects non-ring-3 callers
  with `ALPHEX_SYSCALL_DENIED`/`EACCES`, decodes the request through the
  `no_std`-built `alphex-abi` crate (including canonical-pointer checks that
  map to `EFAULT`), validates buffers against `KernelUserMemory`, applies the
  boot kernel policy, logs `ALPHEX_SYSCALL_RETURN seq=<n> nr=<raw> ret=<signed>`,
  and returns the signed result in `RAX`. The handler writes the saved RAX
  slot directly and the assembly stub restores all registers without
  overwriting RAX, so paths that switch processes (`exit`, `yield`, `wait`,
  timer preemption, wait timeout) can rewrite the live frame to resume
  another process with its exact saved registers. The ring-3 self-test
  (PID 1) checks `write` (fd 1/2 serial), `getpid` (through the M9 `syscall`
  fast path), `clock` (Monotonic/Boottime from PIT ticks; Realtime from the
  CMOS RTC decoded by the safe `no_std` `alphex-rtc` crate, 14 host tests),
  `debug_log`, and the `EFAULT`/`EINVAL`/`ENOSYS` error paths; any unexpected
  result exits with a nonzero status (exit codes 101..107). At boot the kernel
  also reads and decodes the CMOS RTC once (bounded UIP wait, retries,
  century fallback) and halts with `ALPHEX_KERNEL_PANIC` if no valid
  date-time is produced; boot success therefore exercised the CMOS
  read/decode path. `exit` logs `ALPHEX_PROCESS_EXIT pid=<n> code=<signed>`
  and `ALPHEX_USER_EXIT code=<signed>`.
- M6 embedded static ELF loading (retained): `build.sh` compiles
  `user/hello.rs` and `user/second.rs` with `user/user.ld` into two static
  x86-64 `ET_EXEC` ELFs (`build/user-hello.elf` for PID 2,
  `build/user-second.elf` for PID 3; each 2 `PT_LOAD` segments, entry
  `0x200000`) embedded via `include_bytes!`. `load_process` parses each image
  with `alphex_kernel::elf::parse_elf64` (allocation-free, `no_std`) and
  rejects dynamic images, empty/overlapping segments, out-of-window addresses,
  misalignment, file-bounds overflow, and W+X segment flags before allocating
  anything.
- M7 per-process page tables and cooperative round-robin scheduler:
  - a static 96-frame 4 KiB-aligned frame pool in `.bss` below 2 MiB supplies
    each process's PML4/PDPT/PD/PT tree plus private physical backing frames;
    allocated frames are zeroed, and the M8 free list lets reclaimed frames be
    reused (double frees and out-of-pool addresses are rejected)
  - each address space maps `0..2 MiB` supervisor-only with 2 MiB pages,
    maps `2..4 MiB` through a 4 KiB PT using leaf permissions from the ELF
    segment flags (code RX, rodata R+NX, stack RW+NX; `alphex_kernel::uservm`
    validates and encodes PTEs and rejects W+X), and identity-maps the rest
    of the first 1 GiB supervisor-only
  - each ELF is validated to have an executable non-writable entry leaf before
    it runs; `ALPHEX_ELF_LOAD pid=<n> entry=0x<hex> segments=<n> bytes=<n>
    cr3=0x<hex>` is logged per process (`cr3=0x135000` for PID 2 and
    `0x14b000` for PID 3 in the M9 build)
  - `KernelUserMemory` walks the active CR3 (4 KiB leaves for ELF processes
    and the boot 2 MiB leaf for PID 1) requiring PRESENT+USER at every level
    and matching read/write/execute permissions, so syscall buffers in code or
    rodata are rejected with `EFAULT` and writes require a writable user leaf
  - the user ELF initial stack pointer is `USER_REGION_END - 8`
    (`0x3ffff8`), giving System V AMD64 `RSP % 16 == 8` at `_start` so aligned
    SSE spills (for example `movaps` while zeroing a stack buffer) do not
    `#GP`
  - after PID 1 exits 0, the kernel loads PID 2 and PID 3 (two distinct CR3s),
    logs `ALPHEX_KSTACK_LOAD` for both, `ALPHEX_WX_PAGING active=1`, and
    `ALPHEX_ELF_ENTER pid=2`, switches CR3, logs
    `ALPHEX_CR3_SWITCH pid=2 cr3=0x<hex>`, and restores PID 2's initial
    20-qword syscall frame context
  - `yield` (nr 8) sets the saved RAX to 0, logs its `ret=0` return line,
    saves the caller's frame context, round-robins to the next `Ready`
    process, switches CR3 and TSS stack, logs
    `ALPHEX_SCHED_SWITCH from=<a> to=<b> reason=yield` and
    `ALPHEX_CR3_SWITCH`, and resumes the other process's saved frame
  - `exit` (nr 7) logs the exit records without a return line, marks the
    process `Exited`, closes its RAMFS fds, switches to a blocked waiter or
    the next `Ready` process with `reason=exit`, reclaims its frames, or logs
    `ALPHEX_SCHED_IDLE` and halts when none remains
- M8 Blood kernel policy enforcement:
  - `alphex_kernel_core::policy::KernelPolicy::parse(BOOT_KERNEL_POLICY)` is
    run during boot; success logs
    `ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512`, parse failure logs
    `ALPHEX_POLICY_FAIL` and halts
  - the M9 boot policy allows PID 1 syscalls `2,6,7,8,17,18` (`write`,
    `getpid`, `exit`, `yield`, `clock`, `debug_log`), PID 2 syscalls `1..=14`
    (`mmap` nr 15 and `munmap` nr 16 denied), and PID 3 syscalls `1..=16`, with
    `max_user_pages 512` (the fixed 2..4 MiB window is 512 pages; the
    directive is parsed and logged, not yet used to resize mappings
    dynamically; the anonymous `mmap` region is capped at 16 pages)
  - authorization is default-deny and runs after request decode and user
    memory validation but before syscall dispatch; a denied call logs
    `ALPHEX_POLICY_DENY pid=<n> nr=<number>` and returns -1
    (`SyscallError::PermissionDenied`). Unknown syscall numbers fail decode
    first and still return `ENOSYS` (-38)
- M8 RAM filesystem syscall backend:
  - a static `alphex_ramfs::RamFs` (`KERNEL_RAMFS`, ~70 KiB in `.bss`) backs
    per-process file descriptors 3..=7 (per-process fd table has 8 slots;
    fds 0/1/2 are reserved for COM1 input and serial output); boot logs
    `ALPHEX_RAMFS_OK files=0 handles=0`
  - `open` (nr 3) validates/copies the UTF-8 path, maps ABI `OpenFlags` bits
    (READ=1, WRITE=2, CREATE=4, TRUNCATE=8, APPEND=16) to `RamFs` flags, opens
    the file, and installs the handle in the lowest free fd `>= 3`, returning
    that fd (or closes the handle and returns an error if the table is full)
  - `read` (nr 1): fd 0 is non-blocking COM1 polling (`EAGAIN` when empty);
    fds 3..=7 read up to `min(len, 4096)` bytes from the RAMFS handle cursor
    into a kernel buffer then copy to user; other fds return `EBADF`
  - `write` (nr 2): fds 1/2 copy validated user bytes to COM1 and return
    `len`; fds 3..=7 write to the RAMFS handle cursor and return the byte
    count; other fds return `EBADF`
  - `close` (nr 4): removes the fd entry and closes its RAMFS handle; invalid,
    closed, or reserved fds return `EBADF`
  - `stat` (nr 5): writes the 32-byte native ABI v1 record (`version=1`,
    `kind` 1=file / 2=directory, `size_bytes` u64, two zero u64 reserved
    fields) to user memory. This is an Alphex record, **not** a Linux
    `struct stat`
  - process exit closes all owned RAMFS fds; RAMFS limits are 16 files,
    128-byte paths, 4096-byte files, 16 open handles, and contents are
    volatile (reset on reboot)
- M8 `wait`/reap and frame reclamation:
  - process states are `Ready`, `Running`, `Waiting`, `Exited`, `Reaped`;
    each process records its allocated frames in `frames: [u64; 32]`
  - `wait(pid, timeout_ms)` (nr 9): `timeout_ms == 0` returns `ENOENT`;
    missing, zero, self, or already `Reaped` targets return `ENOENT`; a
    `Running`/`Waiting` target returns `EAGAIN`; an `Exited` target is
    reaped immediately (close fds, reclaim frames, clear CR3, log
    `ALPHEX_WAIT_OK waiter=<pid> child=<pid> status=<code>`, return code)
  - waiting on a `Ready` child saves the caller's 20-qword frame with
    `rax = 0`, marks the caller `Waiting`, switches to the child with
    `ALPHEX_SCHED_SWITCH ... reason=wait` + `ALPHEX_CR3_SWITCH`, and defers
    the caller's `ALPHEX_SYSCALL_RETURN`
  - when the child exits, the kernel switches to the waiting parent with
    `reason=exit`, reclaims the child's frames, marks it `Reaped`/CR3 0,
    logs `ALPHEX_WAIT_OK`, emits the deferred `ALPHEX_SYSCALL_RETURN`, and
    resumes the parent. In the M9 log PID 2 first takes a timeout on
    `wait(3, 1)` and then blocks in `wait(3, 10000)`: PID 3 exits,
    `ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22` is logged, then
    `ALPHEX_WAIT_OK waiter=2 child=3 status=0` and the deferred
    `ALPHEX_SYSCALL_RETURN seq=52 nr=9 ret=0`; PID 2 then exits and
    `ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=44` returns the remaining
    frames before `ALPHEX_SCHED_IDLE`
- M8 timer-driven preemption:
  - the PIT IRQ0 handler sends EOI, increments `TICKS`, and calls
    `scheduler_timer_preempt(frame)` with the live 21-qword IRQ frame
  - preemption is armed only when PID 2's `munmap` (nr 16) is policy-denied
    after decode and memory validation (`ALPHEX_POLICY_DENY pid=2 nr=16`);
    it requires a ring-3 interrupted CS (`cs & 3 == 3`), the current process
    in `Running`, and a `Ready` peer
  - on preemption it saves the interrupted ring-3 context, switches to the
    next ready process in round-robin order, updates `TSS.rsp0` and CR3,
    logs `ALPHEX_PREEMPT from=<a> to=<b>` then `ALPHEX_CR3_SWITCH`, and
    rewrites the 21-qword IRQ frame in place (leaving the vector slot intact)
    so `iretq` resumes the other process; kernel-mode and syscall contexts are
    never preempted
- M9 `syscall`/`sysret` fast entry:
  - boot installs `EFER.SCE`, `STAR`, `LSTAR = alphex_syscall_entry`
    (`0x100146` in this build), `FMASK = TF|IF`, `GS_BASE = 0`, and
    `KERNEL_GS_BASE` pointing at the per-CPU kstack-top cell; it logs
    `ALPHEX_SYSCALL_MSR_OK lstar=0x<hex>`
  - the assembly stub `swapgs`es, stores the user RSP in `gs:[8]`, loads the
    ring-0 stack top from `gs:[0]`, pushes the same 20-qword frame as
    `int 0x80` (with CS `0x23`, SS `0x1B`), calls the same handler, and
    returns via `sysretq` with RCX=RIP, R11=RFLAGS, RSP=user RSP. `PF`
    handling is not exercised on this path
  - ring-3 `getpid` (nr 6) from PID 1, PID 2 and PID 3 uses `syscall` with
    `RDI/RSI/RDX/R10/R8/R9` explicitly zeroed (the instruction does not clear
    argument registers); all other traced syscalls still use `int 0x80`
- M9 ACPI boot parsing:
  - `alphex-platform::acpi` (safe `no_std` rlib, 80 host tests) is linked
    into the kernel and used by `acpi_boot_init()` after the RTC check: find
    the RSDP in the EBDA (from the `0x40E` segment pointer) or
    `0xE0000..0x100000`, parse RSDT/XSDT, walk table headers, require a valid
    MADT, and count enabled processors
  - success logs `ALPHEX_ACPI_OK rev=<n> tables=<n> lapic=0x<hex> cpus=<n>`
    (QEMU q35: `rev=0 tables=5 lapic=0xfee00000 cpus=1`; QEMU pc:
    `rev=0 tables=4 lapic=0xfee00000 cpus=1`). Missing/malformed tables log
    `ALPHEX_ACPI_FAIL <tag>` plus `ALPHEX_KERNEL_PANIC` and halt
  - the parsed values are diagnostic only: no IOAPIC/LAPIC programming and no
    AP startup; the kernel still uses the 8259 PIC/PIT
- M9 IPC/capability backends:
  - a static `KERNEL_IPC` holds per-PID capability tables (8 slots, ABI
    `Rights` bits) and two bounded mailboxes (4 slots x 64-byte payloads with
    an ordering counter) for PID 2 and PID 3
  - boot installs the IPC capability: PID 2 gets `READ|WRITE|GRANT|REVOKE`
    (rights bits 27), PID 3 gets `READ` (rights bits 1)
  - `ipc_send` (nr 10) takes the target PID as its channel (self/unknown,
    `len == 0` or `> 64` -> `EINVAL`), requires `WRITE` on the caller's IPC
    handle (`EPERM`), copies validated user bytes into the oldest free mailbox
    slot (full -> `EAGAIN`), logs
    `ALPHEX_IPC_SEND from=<pid> to=<pid> len=<n>` and returns 0
  - `ipc_recv` (nr 11) filters by sender PID (`0` = any), requires `READ`,
    picks the oldest matching message (`EAGAIN` when empty), rejects a
    short buffer with `EINVAL`, copies to validated user memory, logs
    `ALPHEX_IPC_RECV by=<pid> from=<pid> len=<n>`, frees the slot and
    returns the message length
  - `cap_grant` (nr 12) requires `GRANT` on a valid handle and a rights subset
    of the caller's own rights (`EPERM` on escalation), rejects self/unknown
    targets, installs an entry in the target's table and returns its 1-based
    handle (`ENOMEM` if full); `cap_revoke` (nr 13) requires `REVOKE` and a
    valid 1-based handle and clears the entry; `cap_query` (nr 14) returns the
    caller's handle rights bits (`EBADF` for invalid handles)
- M9 eager anonymous `mmap`/`munmap`:
  - `mmap` (nr 15) maps eagerly on the caller's 4 KiB user page table
    (walked from the active CR3) in `[0x300000, 0x310000)` (16-page cap):
    `len` 1..=64 KiB, non-empty `prot`, W^X enforced (RWX -> `EINVAL`,
    `PROT_NONE` -> `EINVAL`), optional `FIXED` page-aligned inside the
    region; without `FIXED` it picks the first free contiguous run
  - every backing frame is allocated from the 96-frame pool (rolled back on
    OOM), zero-filled, mapped with leaf PTEs and `invlpg`ed; returns the
    virtual address. No demand paging/COW/`brk`
  - `munmap` (nr 16) accepts only page-aligned ranges inside the anonymous
    region (`len` 1..=64 KiB), validates every PTE present before modifying
    anything, clears the PTEs, `invlpg`s, returns frames to the pool and
    returns 0; ELF text/stack ranges return `EINVAL`
- M9 `wait` timeout expiry:
  - blocking `wait` stores the waiter/child slots, deadline tick and wait
    syscall sequence number; the IRQ0 handler checks the deadline and, when
    it expires and the interrupted context is the running ring-3 child,
    resumes the waiter with `-110` (`ETIMEDOUT`), logs
    `ALPHEX_SCHED_SWITCH ... reason=timeout`, `ALPHEX_WAIT_TIMEOUT waiter=<n>
    child=<n>`, and the deferred `SYSCALL_RETURN`, and clears the wait state
- the embedded M9 programs (`user/hello.rs`, `user/second.rs`) exercise the
  full contract: writes/yields, `getpid` 2/3 through `syscall`, RAMFS
  create/write/open/stat/read/close checks, IPC send/receive, capability
  query/grant/revoke/regrant plus PID 3's `EPERM` escalation denial, PID 2's
  policy-denied `munmap(0x200000, 4096)` (which arms timer preemption), busy
  spins (`pause` loops with `P2_SPIN_ITERS`/`P3_SPIN_ITERS`) that accept timer
  preemption, PID 3's `mmap`/RWX-rejection/`munmap`, PID 2 `wait(3, 1)`
  timeout then `wait(3, 10000)` completion, and exit 0. Their expected trace is
  syscalls `seq=1..56`; see `BOOT-TEST.md`
- panic handler prints `ALPHEX_KERNEL_PANIC`; the marker is retained in the
  image via a `#[used]` static
- 49 boot log markers are kept in the image as data (through
  `core::hint::black_box`/`#[used]` statics) so `crates/alphex-boot-check` can
  verify them; the legacy `ALPHEX_ELF_PROCESS` marker string is retained as a
  static image marker only (runtime payloads are `ALPHEX_P2_*`/`P3_*` and the
  M8/M9 RAMFS/IPC/SPIN/TIMEOUT/WAIT messages)
- `unsafe` is required for port I/O, descriptor-table loads, MSR/CR3/page-table
  manipulation, raw physical memory reads/writes validated against the 1 GiB
  identity map, the static heap/frame pools, the task switch/iret/`sysret`
  return path, the saved IRQ/syscall frame switches, and the static IDT; every
  `unsafe` block is documented with a `SAFETY`/comment rationale

## Not implemented / M9 limits

- general-purpose preemptive scheduling: timer preemption is armed only by the
  built-in PID 2 policy-denied `munmap`, only switches PID 2/PID 3, and gives
  each tick a round-robin switch with no time-slice accounting or priorities;
  PID 1 and kernel/syscall contexts are not preemptible
- physical memory discovery/management beyond the fixed 96-frame 4 KiB pool;
  each process records at most 32 frames; only two embedded static ELFs (plus
  the built-in PID 1 `.utext` program) exist - no `fork`/`exec`, argv/envp, or
  dynamic process creation; PID 1 still runs on the coarse boot 2 MiB writable
  user page and uses the initial `SYSCALL_STACK` before per-process W^X tables
  and stacks activate for PID 2/PID 3
- demand paging, copy-on-write, page-fault-driven growth, and `brk`; `mmap` is
  eager anonymous memory only, capped at 16 pages in `[0x300000, 0x310000)`,
  with no file-backed/shared mappings or `mprotect`; no page-fault handler
  beyond logging `#PF` and halting
- `syscall`/`sysret` is only boot-verified for zero-argument `getpid` from
  PID 1/2/3; buffer-carrying syscalls remain on `int 0x80`, and fault handling
  under `syscall` (e.g. page faults with kernel GS active) is not tested
- the IPC/capability model is fixed to PID 2/PID 3, one boot IPC capability,
  8 handles per process, non-blocking 4-slot x 64-byte mailboxes, and a single
  core; no general capability object table, blocking IPC, signals, or
  multi-waiter/restartable waits (a timed-out wait returns `ETIMEDOUT` and the
  child keeps running)
- RAM filesystem is volatile, single-core-unsynchronized, fixed-capacity
  (16 files, 128-byte paths, 4096-byte files, 16 open handles), with no
  permissions, timestamps, symlinks, directories as slot entries, or
  persistence; per-process fd tables hold 8 entries (fd 0..2 reserved, 3..7
  for RAMFS). `alphex-persist-fs` is a host-tested model not wired into the
  kernel
- ACPI tables are parsed at boot for diagnostics only (RSDP/RSDT/XSDT/MADT
  validation and CPU count); no UEFI handoff, no IOAPIC/LAPIC/APIC-timer
  programming, no AP startup/SMP, and no AML evaluation. Device drivers (disk,
  network, input, timers beyond PIT) are absent
- exception handlers other than the breakpoint probe still log and halt; only
  vectors 0, 3, 6, 8, 13, 14, 0x80 and IRQs 32..47 have dedicated gates
- the CMOS RTC realtime clock is read synchronously with a bounded UIP wait
  and no NMI/RTC interrupt handling, timezone/NTP sync, or cross-core
  locking; ring-3 `clock(Realtime, ...)` shares the boot-tested decoder path
  (the built-in PID 1 self-test still calls only Monotonic, so the ring-3
  Realtime return path is not separately traced by boot-check)
- SMP, >1 GiB paging, KVM/physical-hardware verification, malformed-syscall/ELF
  fuzzing, bad-pointer race testing, formal side-channel/kernel security
  audits, and Linux/Windows/Android/macOS binary execution are absent (the
  foreign-execution crates are host-tested models only)

## Build

```bash
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  bash kernel/alphex-boot/build.sh
```

`build.sh` uses the direct toolchain `rustc` binary (not the rustup wrapper)
and builds, in order:

1. `build/user-hello.elf` from `user/hello.rs` and `build/user-second.elf`
   from `user/second.rs` (edition 2024, `-O`, target
   `x86_64-unknown-linux-gnu`, `-C panic=abort -C relocation-model=static
   -C code-model=small`, linked by `ld` with `-T user/user.ld -nostdlib -no-pie
   --build-id=none`)
2. `build/libalphex_abi.rlib` from `crates/alphex-abi/src/lib.rs` as a
   `no_std` rlib
3. `build/libalphex_kernel.rlib` from `kernel/alphex-kernel/src/lib.rs` (the
   `elf` parser and `uservm` page-table helpers)
4. `build/libalphex_kernel_core.rlib` from
   `crates/alphex-kernel-core/src/lib.rs` (the `policy` module parsed by the
   boot kernel)
5. `build/libalphex_ramfs.rlib` from `crates/alphex-ramfs/src/lib.rs` (the
   static RAMFS backend)
6. `build/libalphex_rtc.rlib` from `crates/alphex-rtc/src/lib.rs` (safe
   `no_std` CMOS RTC decoder)
7. `build/libalphex_platform.rlib` from `crates/alphex-platform/src/lib.rs`
   (safe `no_std` ACPI parser used for the M9 boot parse)
8. `build/alphex-kernel.elf` with the same flags as before
   (`-C panic=abort -C relocation-model=static -C code-model=kernel`, `ld -T
   linker.ld -nostdlib -no-pie --build-id=none`) plus
   `--extern alphex_abi=... --extern alphex_kernel=...
   --extern alphex_kernel_core=... --extern alphex_ramfs=...
   --extern alphex_rtc=... --extern alphex_platform=...`

No external registry crates are used. The final M9 image has `.bss`
`0x12e000..0x1fc270` (size `0xce270`; boot PML4/PDPT/PD at
`0x12e000..0x131000`, 256 KiB heap at `0x1bc000..0x1fc000`), entirely below
the 2 MiB supervisor boundary so `.utext` remains at `0x200000` inside the
2..4 MiB user window.

## Verification

- Static + serial-log verification: `crates/alphex-boot-check` (42 tests,
  `-D warnings` clean). Running `alphex-boot-check` on the built M9 image
  reports 12/12 image checks passed (including the `.bss` heap region and all
  49 embedded markers) and accepts the captured M9 serial logs: M9 boot prefix
  (`ALPHEX_SYSCALL_MSR_OK`, `ALPHEX_ACPI_OK`, `ALPHEX_POLICY_OK tasks=3
  rules=36 max_user_pages=512`, `ALPHEX_RAMFS_OK files=0 handles=0`), exact
  56-syscall trace (`seq=1..=56`; seq 8/54/56 have no return line, seq 52's
  return is deferred after `WAIT_OK`), two ELF loads (`pid=2` bytes=2140 CR3
  `0x135000`; `pid=3` bytes=1807 CR3 `0x14b000`), two `KSTACK_LOAD` records
  (`sp0` `0x1b5120`/`0x1bb120`), three process/user exits all 0, nine scheduler
  switches plus nine non-preempt CR3 switches, one policy deny `(2,16)` at
  seq 32, IPC send/receive and capability records, mmap/munmap results,
  `ALPHEX_WAIT_TIMEOUT waiter=2 child=3` and deferred `-110`, `WAIT_OK` before
  the deferred seq 52 return, frame reclaims `(3,22,22)` and `(2,22,44)`,
  timer preemption pairs only between the seq 32 return and seq 52 entry in
  both directions, and `ALPHEX_SCHED_IDLE` with no trailing lines.
- **M9 runtime boot verified in emulation on QEMU 8.2.2 + GRUB2 Multiboot1**
  (`q35` and `pc`, TCG): real serial logs show the prefix above, ACPI table
  counts (5 on q35, 4 on pc; both rev 0, LAPIC `0xfee00000`, 1 CPU), fast-path
  `getpid` for PID 1/2/3, IPC/capability operations, PID 3 `mmap` -> `0x300000`
  / RWX `-22` / `munmap` 0, `wait` timeout `-110` then long wait success 0,
  frame reclamation, and `ALPHEX_SCHED_IDLE`. Preemption pair counts are
  timing-dependent: q35 225 pairs (112 x 2->3, 113 x 3->2); pc 213 pairs
  (106 x 2->3, 107 x 3->2). `alphex-boot-check` reported 12/12 image checks
  and accepted both logs. Earlier M8/M7/M6/M5/M4/M3/M2 boot records are
  retained in [`BOOT-TEST.md`](BOOT-TEST.md) for history.
- Not tested: physical hardware, UEFI/ACPI handoff on real firmware, KVM
  acceleration, SMP/AP startup, exception handlers other than the `#BP` probe,
  buffer-carrying syscalls via `syscall`, interrupts/heap under stress, ring-3
  I/O permission tests, malformed-ELF/syscall fuzzing, bad-pointer races,
  demand paging/page-fault handling, or adversarial cross-process isolation
  (e.g. attempts to read another process's physical frames).

## Current image hashes

- `build/alphex-kernel.elf` SHA-256:
  `a1f75eba6385b66d9fd83548f59bddfb0e24e572bf01cdb7db14222e427a866f`
  (1106744 bytes, ELF64 x86-64 EXEC, entry `0x10000c`)
- `build/user-hello.elf` SHA-256:
  `c8d136b530e98528fdf4ea6da087d5597712d12fc007a5088795dc316745c56a`
  (9040 bytes, embedded static x86-64 `ET_EXEC`, entry `0x200000`, PID 2)
- `build/user-second.elf` SHA-256:
  `0024463ba8cc4232afb6481c69127adefb7b1cf914b2a39a225ca1fe43935211`
  (8944 bytes, embedded static x86-64 `ET_EXEC`, entry `0x200000`, PID 3)
