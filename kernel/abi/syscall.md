# Alphex Native Syscall ABI — Version 1

**Status:** normative specification for ABI version 1 (`ABI_VERSION = 1`).
**Reference implementation:** `crates/alphex-abi` (pure safe Rust,
`#![forbid(unsafe_code)]`, builds as a `no_std` rlib for the kernel image and
as host lib/tests, 28 unit tests).
**Execution status:** the booted M9 kernel image links the `no_std` ABI
crate and routes ring-3 syscalls through `alphex_syscall_handler` (both the
DPL=3 `int 0x80` gate and the MSR-installed `syscall`/`sysret` fast entry),
which decodes/validates requests with this crate, enforces the boot Blood
kernel policy (default-deny), and dispatches the implemented subset
documented in §8 (including RAMFS fds 3..7, blocking `wait` with timeout
expiry/reap, frame reclaim, IPC/capability backends, eager anonymous
`mmap`/`munmap`, boot ACPI parsing, per-process kernel stacks, and timer
preemption between PID 2 and PID 3 on per-process page tables). The complete
syscall contract and unimplemented syscalls are not yet realized; see
`docs/IMPLEMENTATION-STATUS.md` and `kernel/alphex-boot/BOOT-TEST.md` for what
was actually boot-verified.

## 1. Calling convention (x86-64)

The `syscall` instruction transfers control from ring 3 to the kernel entry
point; the M9 bring-up kernel installs `EFER.SCE`, `STAR`, `LSTAR` and `FMASK`
and returns with `sysretq`, and also keeps a DPL=3 `int 0x80` gate with the
same register assignment for its traced self-test. `syscall` does not clear
the argument registers or switch stacks, so userland must set reserved
argument slots to zero and the kernel stub switches to the per-CPU ring-0
stack after `swapgs`. Registers are assigned as follows:

| Register | Role |
|---|---|
| `RAX` | syscall number on entry; signed result on return |
| `RDI` | argument 0 |
| `RSI` | argument 1 |
| `RDX` | argument 2 |
| `R10` | argument 3 (the kernel uses `R10` because `syscall` clobbers `RCX`) |
| `R8` | argument 4 |
| `R9` | argument 5 |
| `RCX` | clobbered by `syscall` (return `RIP`); never an argument |
| `R11` | clobbered by `syscall` (saved `RFLAGS`); never an argument |

All six argument slots are always present. Arguments beyond the documented
arity of a syscall are **reserved and must be zero**; the decoder rejects a
non-zero reserved slot with `EINVAL` to catch ABI drift early.

Return values are signed 64-bit integers (`RAX`):

- `>= 0`: success value.
- `< 0`: negative error code from section 3.

Success values outside `0..=i64::MAX` are rejected at encoding time
(`AbiError::ValueOutOfRange`) so they can never be mistaken for error codes.

## 2. Syscall numbers

Numbers are part of ABI version 1 and must never be reused or reordered.
Adding new syscalls or flag bits is backward compatible; changing the meaning
of existing numbers, argument positions, flag bits, or error codes requires a
new major ABI version.

| `RAX` | Name | Signature | Arguments |
|---:|---|---|---|
| 1 | `read` | `read(fd, ptr, len) -> n` | `fd: u32 < 2^20`; `ptr` user output buffer (`len <= 1 MiB`) |
| 2 | `write` | `write(fd, ptr, len) -> n` | `fd: u32 < 2^20`; `ptr` user input buffer (`len <= 1 MiB`) |
| 3 | `open` | `open(path_ptr, path_len, flags) -> fd` | path `1..=4095` bytes in user memory; flags per §4 |
| 4 | `close` | `close(fd) -> 0` | `fd: u32 < 2^20` |
| 5 | `stat` | `stat(fd, out_ptr) -> 0` | 8-byte-aligned output buffer, exactly 32 bytes |
| 6 | `getpid` | `getpid() -> pid` | no arguments |
| 7 | `exit` | `exit(code) -> !` | `code`: low 32 bits interpreted as `i32`; high bits must be zero |
| 8 | `yield` | `yield() -> 0` | no arguments |
| 9 | `wait` | `wait(pid, timeout_ms) -> status` | `pid: u32 < 2^20` (`0` = any child); `timeout_ms: u32` |
| 10 | `ipc_send` | `ipc_send(channel, ptr, len) -> 0` | `channel < 2^16`; user input buffer, `len <= 64 KiB` |
| 11 | `ipc_recv` | `ipc_recv(channel, ptr, len) -> n` | `channel < 2^16`; user output buffer, `len <= 64 KiB` |
| 12 | `cap_grant` | `cap_grant(task, capability, rights) -> handle` | `task != 0`, `< 2^20`; `capability < 2^16`; non-empty `rights` per §4 |
| 13 | `cap_revoke` | `cap_revoke(task, handle) -> 0` | `task != 0`, `< 2^20`; `handle < 2^16` |
| 14 | `cap_query` | `cap_query(handle) -> rights` | `handle < 2^16` |
| 15 | `mmap` | `mmap(addr_hint, len, prot, flags) -> addr` | `len` in `1..=1 GiB`; `addr_hint` is `0` or page-aligned; flags per §4 |
| 16 | `munmap` | `munmap(addr, len) -> 0` | page-aligned `addr`; `len` in `1..=1 GiB` |
| 17 | `clock` | `clock(kind, out_ptr) -> 0` | `kind` 0/1/2; 8-byte-aligned 16-byte output buffer |
| 18 | `debug_log` | `debug_log(ptr, len) -> 0` | user input buffer, `len <= 64 KiB` |

Unknown numbers return `ENOSYS` and preserve the raw number in diagnostics
(`AbiError::UnknownSyscall(number)`).

### 2.1 `wait` timeout

`timeout_ms = 0` polls and never blocks. Non-zero timeouts require a kernel
timer; a dispatcher without timer-backed waiting must fail the call with a
defined error code (for example `EAGAIN`) rather than hang. The ABI layer
itself only validates that the argument fits in `u32`. The M9 boot kernel
arms the PIT deadline on a blocking `wait` and resumes the waiter with
`ETIMEDOUT` (-110) when it expires (§8.2).

### 2.2 `stat` output record (32 bytes)

The M9 boot kernel writes: `version` u32 = 1, `kind` u32 (1=file, 2=directory),
`size_bytes` u64, followed by two zero u64 reserved fields (32 bytes total).
This is the native Alphex ABI record, not Linux `struct stat`.

### 2.3 `clock` output record (16 bytes)

Little-endian: `u64 seconds` at offset 0, `u64 nanoseconds` at offset 8.
`Monotonic` never jumps backwards; `Realtime` is UTC since the Unix epoch;
`Boottime` excludes suspend time.

## 3. Error codes

Error codes match Linux x86-64 `errno` values so that a future Linux ABI
compatibility layer can translate them directly.

| Code | Name | Meaning |
|---:|---|---|
| -1 | `EPERM` | caller lacks the required capability |
| -2 | `ENOENT` | target object does not exist |
| -5 | `EIO` | underlying I/O failure |
| -9 | `EBADF` | invalid file descriptor or capability handle |
| -11 | `EAGAIN` | operation would block |
| -12 | `ENOMEM` | allocation or quota exhausted |
| -13 | `EACCES` | access to the object is denied |
| -14 | `EFAULT` | user pointer is invalid or unmapped |
| -22 | `EINVAL` | argument is out of range or malformed |
| -38 | `ENOSYS` | syscall number is not implemented |
| -75 | `EOVERFLOW` | result or size does not fit the ABI type |
| -110 | `ETIMEDOUT` | timeout expired while waiting |

Unknown negative codes are preserved as `SyscallError::Unknown(code)` across
the boundary rather than being collapsed.

## 4. Flag and rights bitmasks

All bitmask arguments reject bits outside their defined mask with `EINVAL`.

### 4.1 `open` flags (mask `0x3f`)

| Bit | Name | Meaning |
|---:|---|---|
| 0 | `READ` | open for reading |
| 1 | `WRITE` | open for writing |
| 2 | `CREATE` | create the file if absent |
| 3 | `TRUNCATE` | truncate an existing file to zero length |
| 4 | `APPEND` | write at end of file |
| 5 | `DIRECTORY` | require target to be a directory |

Flags must be non-empty and include at least one of `READ`/`WRITE`.

### 4.2 Capability rights (mask `0x3f`)

| Bit | Name | Meaning |
|---:|---|---|
| 0 | `READ` | read access |
| 1 | `WRITE` | write access |
| 2 | `EXECUTE` | execute access |
| 3 | `GRANT` | permission to grant derived rights to another task |
| 4 | `REVOKE` | permission to revoke the capability |
| 5 | `MAP` | permission to map memory through the capability |

`cap_grant` requires a non-empty rights mask. Deriving rights to another task
additionally requires `Rights::GRANT` on the source capability (kernel policy).

### 4.3 `mmap` protection bits (mask `0x7`)

| Bit | Name | Meaning |
|---:|---|---|
| 0 | `READ` | readable mapping |
| 1 | `WRITE` | writable mapping |
| 2 | `EXECUTE` | executable mapping |

`0` is valid and denotes no access (`PROT_NONE`).

### 4.4 `mmap` flags (mask `0x0f`)

| Bit | Name | Meaning |
|---:|---|---|
| 0 | `PRIVATE` | copy-on-write private mapping |
| 1 | `SHARED` | shared mapping |
| 2 | `FIXED` | map at exactly `addr_hint` (requires page alignment) |
| 3 | `ANONYMOUS` | anonymous mapping (no file descriptor backing) |

Version 1 requires exactly one of `PRIVATE`/`SHARED`, requires `ANONYMOUS`,
and accepts `FIXED` only with a non-null page-aligned `addr_hint`.

### 4.5 `clock` kinds

| Value | Name |
|---:|---|
| 0 | `Monotonic` |
| 1 | `Realtime` |
| 2 | `Boottime` |

### 4.6 `munmap` rules

`addr` must be page-aligned (`addr % 4096 == 0`), `len` must be in
`1..=1 GiB`, and `[addr, addr + len)` must lie within the canonical user
range.

## 5. User address space and memory validation

x86-64 canonical user addresses occupy the lower half of the address space:

- `USER_MIN_ADDR = 0x1000`: the null page `[0, 0x1000)` is always reserved.
- `USER_ADDRESS_LIMIT = 0x0000_8000_0000_0000`: exclusive upper bound.

For a buffer `[ptr, ptr + len)`:

- If `len == 0`, `ptr` must still be below `USER_ADDRESS_LIMIT` (`0` is
  accepted for empty buffers). No mapping check is performed.
- If `len > 0`, `ptr >= 0x1000`, `ptr < USER_ADDRESS_LIMIT`, and
  `ptr + len <= USER_ADDRESS_LIMIT` with overflow rejected (`EFAULT`).

Decoding performs the canonical-range check. Before copying any bytes the
kernel calls `Syscall::validate_memory(&dyn UserMemory)`, which checks that
each buffer is actually mapped with the required **kernel-perspective**
permission:

| Syscall | Buffer | Kernel access to user memory |
|---|---|---|
| `read` | `ptr` (output) | write |
| `write` | `ptr` (input) | read |
| `open` | path (input) | read |
| `stat` | `out_ptr` | write (32 bytes) |
| `ipc_send` | `ptr` (input) | read |
| `ipc_recv` | `ptr` (output) | write |
| `debug_log` | `ptr` (input) | read |
| `clock` | `out_ptr` | write (16 bytes) |

Any mapping or permission mismatch returns `EFAULT`. The kernel must use
checked, fault-tolerant copy routines (never a raw `memcpy`) so that a
concurrent unmap or a missing page cannot panic or corrupt the kernel.

## 6. Encoding

For transport, tracing, and host-side testing, requests and responses have a
fixed binary encoding (all integers little-endian):

- `SyscallRequest`: 56 bytes = `u64 number` followed by six `u64` arguments
  (`SYSCALL_REQUEST_LEN = 56`).
- `SyscallResponse`: 8 bytes = signed `i64` result (`SYSCALL_RESPONSE_LEN = 8`).

Decoders reject buffers shorter than the fixed size (`Truncated`) and buffers
with trailing bytes (`InvalidArgument`).

## 7. Validation model

`crates/alphex-abi` exposes:

- `SyscallRequest { number, args }` with `encode`, `decode`,
  `decode_syscall`.
- `Syscall` enum: typed, validated syscalls with `decode`, `encode_request`,
  `number`, `validate_memory`.
- `SyscallResponse` with `from_result`, `from_error`, `to_result`, `encode`,
  `decode`.
- `OpenFlags`, `Rights`, `Prot`, `MapFlags`, `ClockKind`.
- `validate_user_range`, `validate_user_pointer`, `validate_user_buffer`,
  `UserMemory`, `Access`.
- `AbiError` (decoding/encoding errors) and `SyscallError` (errno codes).

The crate is pure safe Rust and does not execute syscalls, copy user memory,
or switch privilege rings. It is linked as a `no_std` rlib into the bootable
kernel, which supplies the `UserMemory` implementation and copies user bytes
with checked helpers. See `docs/adr/` and `docs/IMPLEMENTATION-STATUS.md` for
how this ABI is used across components.

## 8. Bring-up kernel implementation status (M9)

Two entry paths reach the same `alphex_syscall_handler`:

- **`int 0x80`** (vector `0x80`, DPL=3): the stub saves GPRs following the
  register convention in §1 and returns the signed result in `RAX`.
- **`syscall`** (`LSTAR = alphex_syscall_entry`, installed at boot with
  `EFER.SCE`; boot logs `ALPHEX_SYSCALL_MSR_OK lstar=0x...`): `FMASK` clears
  TF/IF, `swapgs` selects the per-CPU GS base holding the ring-0 stack top,
  the stub saves the user RSP in `gs:[8]`, switches to `SYSCALL_STACK`,
  synthesizes the same 20-qword frame as `int 0x80`, and returns via
  `sysretq` with RCX=RIP, R11=RFLAGS and RSP restored. `STAR` selects kernel
  CS `0x08`/SS `0x10` and user CS `0x23`/SS `0x1B` (GDT order: null, kernel
  code, kernel data, user data at index 3, user code at index 4, TSS at
  `0x28`). Because `syscall` does not clear argument registers, userland
  zeroes the reserved slots (`RDI/RSI/RDX/R10/R8/R9`) explicitly. In M9 the
  fast path is boot-verified for zero-argument `getpid` from PID 1, PID 2 and
  PID 3; the other traced calls use `int 0x80`.

The Rust handler writes the saved `RAX` slot directly and the stub restores
all registers without overwriting `RAX`; paths that switch processes (`exit`,
`yield`, `wait`, timer preemption, wait timeout) rewrite the live saved frame
so the next process resumes with its exact saved registers. The handler logs
`ALPHEX_USER_SYSCALL seq=<n> nr=<raw> cpl=<n>` and refuses any caller whose
`CPL != 3` with `ALPHEX_SYSCALL_DENIED` and `EACCES` (-13). Decode failures map
malformed arguments to `EINVAL` (-22), canonical-pointer violations to
`EFAULT` (-14), and unknown numbers to `ENOSYS` (-38). Decoding is followed by
`validate_memory(&KernelUserMemory)`, which walks the **active CR3**
(PML4 -> PDPT -> PD -> PT, or the boot 2 MiB leaf used by PID 1), requires
PRESENT+USER at every level, and enforces the leaf permissions: reads need
any user leaf, writes need `PTE_WRITABLE`, executes need a non-NX leaf. ELF
processes (PID 2/PID 3) have 4 KiB pages in `[0x20_0000, 0x40_0000)` with code
RX, rodata R+NX and stack RW+NX; a syscall buffer in code/rodata fails write
validation with `EFAULT`. Zero-length and non-zero buffers are copied with
checked byte loops, never a raw uncontrolled `memcpy`.

### 8.1 Boot kernel policy and dispatch order

Before dispatch, after successful decode and `validate_memory`, the handler
authorizes `(pid, syscall_number)` against the parsed boot policy:

1. `KernelPolicy::parse(BOOT_KERNEL_POLICY)` runs during boot; success logs
   `ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512`, failure logs
   `ALPHEX_POLICY_FAIL` and halts.
2. `BOOT_KERNEL_POLICY` (Blood kernel-domain declarative text) allows PID 1
   syscalls `2,6,7,8,17,18` (`write`, `getpid`, `exit`, `yield`, `clock`,
   `debug_log`), PID 2 syscalls `1..=14` (`read` through `cap_query`; `mmap`
   nr 15 and `munmap` nr 16 are denied), and PID 3 syscalls `1..=16` (all
   including `mmap`/`munmap`); `max_user_pages` is 512, matching the fixed
   512-page `2..4 MiB` user window (the directive is parsed/logged and not
   used to resize mappings dynamically; the anonymous `mmap` region is capped
   at 16 pages).
3. Authorization is default-deny: unknown PIDs and non-listed syscalls are
   denied. A denied call logs `ALPHEX_POLICY_DENY pid=<pid> nr=<number>` and
   returns -1 (`SyscallError::PermissionDenied`). Unknown syscall numbers fail
   decode first and return `ENOSYS` (-38) without a `POLICY_DENY` line.
4. `exit`, `yield`, and `wait`, and the dispatch-backed syscalls below run
   only after policy authorization succeeds. PID 2's denied
   `munmap(0x200000, 4096)` (seq 32) is what arms timer preemption.

### 8.2 Implemented syscall behavior

| Syscall | Behavior in the M9 kernel |
|---|---|
| `read` (1) | `fd == 0`: non-blocking COM1 polling into validated user memory; returns bytes read, or `EAGAIN` if no UART byte is available (0 if `len == 0`). `fd` 3..=7: reads up to `min(len, 4096)` bytes from a RAMFS handle into a kernel buffer then copies to user, returning bytes read. Other fds (`1`, `2`, closed, out of range) return `EBADF` |
| `write` (2) | `fd == 1` or `2`: copies validated user bytes to COM1 serial and returns `len`. `fd` 3..=7: writes validated user bytes at the RAMFS handle cursor and returns the byte count. Other fds return `EBADF` |
| `open` (3) | validates/copies the UTF-8 path, maps ABI `OpenFlags` bits `READ=1, WRITE=2, CREATE=4, TRUNCATE=8, APPEND=16` to `RamFs::open`, installs the handle in the lowest free per-process fd `>= 3` (table size 8), and returns the fd; a full table closes the handle and returns `ENOMEM`. RAMFS rejects invalid paths/unknown flags with `EINVAL`, existing files without `CREATE` with `ENOENT`, or already-existing paths with `-17` |
| `close` (4) | removes an fd `3..=7` and closes its RAMFS handle, returning 0; reserved, invalid, or already-closed fds return `EBADF` |
| `stat` (5) | writes the 32-byte native ABI v1 `FileStat` record to validated user memory and returns 0: `version` u32 = 1, `kind` u32 (1=file, 2=directory), `size_bytes` u64, two zero u64 reserved fields. This is **not** a Linux `struct stat` layout |
| `getpid` (6) | returns the current PID: 1 for the built-in PID 1 self-test, 2 and 3 for the embedded ELF processes. PID 1/2/3 each call it once through the `syscall` fast path |
| `exit` (7) | logs `ALPHEX_PROCESS_EXIT pid=<n> code=<n>` and `ALPHEX_USER_EXIT code=<n>` with no return line. PID 1 exit 0 loads PID 2 and PID 3, logs both `KSTACK_LOAD` records, `WX_PAGING active=1`, `ELF_ENTER pid=2`, and enters PID 2; PID 1 nonzero exit halts. Embedded process exit closes its RAMFS fds, marks it `Exited`, records the exit code, and either wakes a blocked waiter (`SCHED_SWITCH reason=exit`, reclaims frames, marks `Reaped`, logs `WAIT_OK` and the deferred wait return) or switches to the next `Ready` process (`reason=exit`, reclaims frames, marks `Reaped`), or reclaims, marks `Reaped`, logs `ALPHEX_SCHED_IDLE`, and halts if none remains |
| `yield` (8) | sets saved `rax = 0`, logs `ALPHEX_SYSCALL_RETURN ... ret=0`, saves the caller's 20-qword frame, round-robins to the next `Ready` process (updates `TSS.rsp0` and CR3), logs `SCHED_SWITCH ... reason=yield` + `CR3_SWITCH`, and resumes it; if no peer is ready it returns 0 to the caller |
| `wait` (9) | `timeout_ms == 0` -> `ENOENT`; missing, zero, self, or already `Reaped` target -> `ENOENT`; target `Running`/`Waiting` -> `EAGAIN`; target `Exited` -> close fds, reclaim frames, mark `Reaped`, clear CR3, log `WAIT_OK waiter=<pid> child=<pid> status=<code>`, return status. Target `Ready`: save caller frame with `rax=0`, mark caller `Waiting`, switch to child (`reason=wait`, updates stack/CR3) with return line deferred. If a timeout was supplied, the IRQ0 tick path checks the deadline; on expiry it resumes the waiter with `-110` (`ETIMEDOUT`), logs `SCHED_SWITCH ... reason=timeout`, `ALPHEX_WAIT_TIMEOUT waiter=<pid> child=<pid>` and the deferred `SYSCALL_RETURN`, and clears the wait state. If the child exits first, the waiter resumes with the status and deferred return as before. One waiter/child is tracked at a time |
| `ipc_send` (10) | `channel` is the target PID; self, non-mailbox PIDs (only PID 2/3 own mailboxes), `len == 0` or `len > 64` -> `EINVAL`; caller must hold the IPC capability with `WRITE` (else `EPERM`); copies the validated user bytes into the oldest free of 4 bounded mailbox slots (full -> `EAGAIN`) and logs `ALPHEX_IPC_SEND from=<pid> to=<pid> len=<len>`, returning 0 |
| `ipc_recv` (11) | `channel` filters by sender PID (`0` = any); caller must hold the IPC capability with `READ`; picks the oldest matching message (`EAGAIN` if none), rejects `len < message_len` with `EINVAL`, copies to validated user memory, logs `ALPHEX_IPC_RECV by=<pid> from=<pid> len=<len>`, frees the slot and returns the message length |
| `cap_grant` (12) | `task` must be the other mailbox PID (self -> `EINVAL`, unknown -> `ENOENT`); caller needs a valid capability handle with `GRANT` (`EPERM` otherwise) and `rights` must be a subset of its own rights (escalation -> `EPERM`); installs a new entry in the target's 8-slot table and returns the 1-based handle (`ENOMEM` if full) |
| `cap_revoke` (13) | `task` is the target PID, `handle` is a 1-based handle (`0`/out of range/invalid -> `EBADF`); caller must hold the entry's capability with `REVOKE`; clears the entry and returns 0 |
| `cap_query` (14) | returns the rights bits of the caller's own 1-based handle (`0`/out of range/invalid -> `EBADF`) |
| `mmap` (15) | eager anonymous mapping on the caller's 4 KiB user page table in `[0x300000, 0x310000)` (16-page cap): `len` 1..=64 KiB, non-empty `prot` bits, `READ\|WRITE\|EXECUTE` W^X enforced (RWX -> `EINVAL`; `PROT_NONE` -> `EINVAL`), optional `FIXED` must be page-aligned inside the region; without `FIXED` picks the first free contiguous run. Allocates every backing frame from the 96-frame pool (rolls back on OOM), zero-fills each page, installs leaf PTEs and `invlpg`s; returns the virtual address. No demand paging/COW/`brk` |
| `munmap` (16) | `len` 1..=64 KiB, page-aligned address inside `[0x300000, 0x310000)`; validates every PTE is present before modifying anything, then clears the PTEs, `invlpg`s, returns frames to the pool and returns 0. Ranges outside the anonymous region (e.g. ELF text/stack) return `EINVAL` |
| `clock` (17) | `Monotonic`/`Boottime` return PIT-tick-derived (100 Hz) `(seconds, nanoseconds)` in the 16-byte user record; `Realtime` reads the CMOS RTC (bounded update-in-progress wait, retry if SET/UIP observed), decodes it with the safe `no_std` `alphex-rtc` model (BCD/binary, 12/24h, optional century register with 2000-based fallback, calendar validation), writes UTC Unix seconds + 0 nanoseconds in the 16-byte record, and returns 0 (or `EIO` if no valid snapshot/date-time can be decoded) |
| `debug_log` (18) | copies validated user bytes, logs `ALPHEX_USER_LOG <bytes>` (newline added if absent), returns 0 |

### 8.3 Boot ACPI, per-process stacks, waits, frame reclamation, and preemption

- **ACPI boot parse:** after the RTC boot check, `acpi_boot_init()` scans
  the EBDA (from the `0x40E` segment pointer) and `0xE0000..0x100000` for a
  valid RSDP, parses RSDT/XSDT through `alphex-platform::acpi`, walks the
  table headers, and requires a valid MADT. Success logs
  `ALPHEX_ACPI_OK rev=<n> tables=<n> lapic=0x<hex> cpus=<n>` (q35: `tables=5`;
  pc: `tables=4`; both `rev=0`, `lapic=0xfee00000`, `cpus=1` in the captured
  QEMU logs). Any missing/malformed table logs
  `ALPHEX_ACPI_FAIL <tag>` (`rsdp`, `sdt-slice`, `sdt-parse`, `hdr-*`,
  `madt-*`, `no-madt`) and `ALPHEX_KERNEL_PANIC`, then halts. The parsed
  values are diagnostic only: no IOAPIC/LAPIC programming, no AP startup.
- **Kernel/TSS stacks:** `SYSCALL_STACK` (initial/PID 1 and the `syscall`
  fast entry), `KSTACK_P2`, and `KSTACK_P3` are static 16-byte-aligned `.bss`
  stacks: 32 KiB for `SYSCALL_STACK` and 24 KiB each for `KSTACK_P2`/`KSTACK_P3`
  (reduced from 32 KiB to keep `.bss` below the 2 MiB boundary so `.utext`
  stays at `0x200000` inside the user window). `TSS.rsp0` is updated with
  `set_kernel_stack(top)` on every yield/wait/exit/preempt/timeout switch;
  boot logs `ALPHEX_KSTACK_LOAD pid=2 sp0=0x<hex>` and `pid=3` with distinct
  aligned non-zero tops (`0x1b5120`/`0x1bb120` in the M9 logs). 32 KiB is
  needed for the boot stack because `scheduler_exit -> load_process ->
  parse_elf64` peaks near 16.2 KiB of stack; the 24 KiB per-process stacks
  still exceed that peak.
- **RAMFS backend:** a static `alphex_ramfs::RamFs` in `.bss` (`KERNEL_RAMFS`)
  backs per-process fd tables (`[Option<RamHandle>; 8]` per process; fds 0..2
  are COM1/serial, 3..7 RAMFS). Boot logs
  `ALPHEX_RAMFS_OK files=0 handles=0`. The store is volatile, fixed at 16
  files, 128-byte paths, 4096-byte files, and 16 open handles, with no
  permissions/timestamps/symlinks/persistence.
- **IPC/capability tables:** a static `KERNEL_IPC` in `.bss` holds two
  8-slot capability tables and two 4-slot mailboxes (64-byte payloads,
  ordering counter). Boot installs PID 2's IPC capability with
  `READ|WRITE|GRANT|REVOKE` and PID 3's with `READ` only; PID 3's
  `cap_grant` therefore fails with `EPERM` in ring 3. This is a fixed,
  single-core, per-PID table with no general object manager.
- **Frame reclamation:** each process records allocated frames in
  `frames: [u64; 32]`; exit/wait frees them into the 96-frame pool free list
  (reused frames are zeroed; double frees/out-of-pool addresses are rejected)
  and logs `ALPHEX_FRAME_RECLAIM pid=<n> frames=<n> free=<cumulative>`. The M9
  log shows `pid=3 frames=22 free=22` and `pid=2 frames=22 free=44` (the same
  22 frames each after PID 3's `mmap`/`munmap` round-trip reused a pool
  frame).
- **Timer preemption:** the PIT IRQ0 handler passes the 21-qword IRQ frame to
  `scheduler_timer_preempt(frame)`. Preemption is armed only when PID 2's
  `munmap` (nr 16) is policy-denied after decode/memory validation; it requires
  interrupted `CS & 3 == 3`, current state `Running`, and a `Ready` peer. It
  saves the ring-3 context into the 20-qword slot, switches to the next Ready
  process (updates `TSS.rsp0`/CR3), logs `ALPHEX_PREEMPT from=<a> to=<b>` then
  `ALPHEX_CR3_SWITCH`, and rewrites the IRQ frame in place (vector slot kept)
  so `iretq` resumes the other process. Kernel/syscall contexts (CPL 0) are
  never preempted. In the M9 logs this yields timing-dependent pairs between
  PID 2 and PID 3 only after the `seq=32` return and before the `seq=52`
  entry (q35: 225 pairs = 112×2→3 + 113×3→2; pc: 213 pairs =
  106×2→3 + 107×3→2 in the captured re-run; both directions); preemption
  stops once PID 2 blocks in `wait` and PID 3 has no Ready peer.
- **Boot/runtime fixes:** `_start` explicitly zeroes `.bss` and `.ubss`; the
  ELF initial stack pointer is `USER_REGION_END - 8` (`0x3ffff8`) so `_start`
  enters with System V `RSP % 16 == 8` alignment.

A self-checking ring-3 program (PID 1) exercises `write`, fast-path `getpid`,
`clock`, `debug_log`, `EFAULT`, `EINVAL`, `ENOSYS`, and `exit` (seq 1..8).
Two embedded static ELF processes (PID 2, PID 3) run seq 9..56 on separate
CR3s and 24 KiB kernel stacks: IPC send/receive and capability
query/grant/revoke/regrant, interleaved `A`/`B`/`C` writes and yields,
`getpid` 2/3 via `syscall`, RAMFS `open`/`write`/`read`/`stat`/`close` checks,
policy-denied `munmap(0x200000, 4096)` for PID 2 (seq 32, arms preemption),
`cap_grant` denial for PID 3, `mmap` of a zero-filled RW page at `0x300000`,
RWX `mmap` rejection (`EINVAL`), `munmap` returning 0, busy spins with timer
preemption, PID 2 `wait(3, 1)` timing out (`-110`) then `wait(3, 10000)`
blocked/deferred, PID 3 exit/reclaim/wake, and PID 2 exit with final frame
reclaim and `ALPHEX_SCHED_IDLE`. Real QEMU serial logs and hashes are recorded
in `kernel/alphex-boot/BOOT-TEST.md`.

Not implemented: general always-on preemptive scheduling of arbitrary tasks or
priorities (preemption is armed only by the built-in PID 2 `munmap` denial
and round-robins PID 2/PID 3), demand paging/COW/`brk`, user page-fault
handling, persistent multi-process filesystem, process creation beyond the
two embedded ELFs, multi-waiter or restartable waits (a timed-out waiter is
resumed with `ETIMEDOUT`; there is no `EINTR`/restart semantic), general
capability objects beyond the single boot IPC capability, UEFI handoff,
IOAPIC/LAPIC/APIC timer use, SMP safety, Linux/Windows/Android/macOS binary
execution, and formal kernel security audit. The RTC path has no NMI/RTC
interrupts, timezone/NTP handling, or cross-core locking; PID 1's built-in
trace still calls only `Monotonic` (the CMOS read/decode path is exercised
once at boot, fail-closed; the ring-3 `Realtime` return path is not separately
traced by boot-check). The `syscall` fast path is only boot-verified for
zero-argument `getpid` from PID 1/2/3; buffer-carrying syscalls are exercised
through `int 0x80`. PID 1 still runs on the coarse boot 2 MiB writable user
page with the initial `SYSCALL_STACK` before per-process W^X tables and stacks
activate for PID 2/PID 3.
