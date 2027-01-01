# alphex-linux-abi

Linux x86-64 syscall translation layer for Alphex OS.

This crate translates raw Linux x86-64 syscall invocations (`RAX` + register
arguments) into typed, validated native Alphex syscalls defined by
[`alphex-abi`](../alphex-abi). It is the syscall-number and argument bridge a
Linux binary compatibility runtime needs before it can route Linux programs
through the native ABI.

## Supported translations

| Linux x86-64 `RAX` | Name | Native Alphex syscall | Notes |
|---:|---|---|---|
| 0 | `read` | `read` | `fd` must be non-negative and `< 2^20`; `len <= 1 MiB` |
| 1 | `write` | `write` | same bounds as `read` |
| 2 | `open` | `open` | path scanned from user memory (NUL-terminated, `<= 4095` bytes); flags translated |
| 3 | `close` | `close` | `fd` non-negative |
| 9 | `mmap` | `mmap` | anonymous mappings only; `PROT_*`/`MAP_*` translated; non-fixed hints rounded down to page boundary; `fd` ignored per Linux; `offset` must be 0 |
| 11 | `munmap` | `munmap` | page-aligned address, `len` in `1..=1 GiB` |
| 24 | `sched_yield` | `yield` | no arguments |
| 39 | `getpid` | `getpid` | no arguments |
| 60 | `exit` | `exit` | low 32 bits of argument used as `i32` |
| 228 | `clock_gettime` | `clock` | `CLOCK_REALTIME` (0), `CLOCK_MONOTONIC` (1), `CLOCK_BOOTTIME` (7); 16-byte `timespec` matches native layout |
| 231 | `exit_group` | `exit` | low 32 bits of argument used as `i32` |
| 257 | `openat` | `open` | `dirfd` must be `AT_FDCWD` (`-100`, read from low 32 bits) |

Every other Linux syscall returns a typed
`TranslateError::Unsupported { number, name, reason }`, which a runtime maps
to `-ENOSYS` (`-38`). A known but unsupported Linux syscall is classified
with a typed `UnsupportedReason`; an unrecognized number uses
`UnsupportedReason::UnknownSyscall` and the name `"unknown"`.

### Evaluated but intentionally not translated

Native ABI version 1 was checked for additional faithful mappings; none of
these can be represented without changing observable semantics, so they fail
closed with a typed reason instead of approximating:

- `gettid` (186) is **not** mapped to native `GetPid`: Linux returns a
  thread id that differs from the process id for non-leader threads, while
  native ABI v1 exposes only one task identity (`GetPid`). It is classified
  as `ProcessControl`.
- `sched_yield` (24) is already mapped to `Yield`; `exit_group` (231) is
  already mapped to `Exit`; `clock_gettime` (228) is already mapped to
  `Clock`.
- `nanosleep` (35) and `clock_nanosleep` (230) cannot be represented because
  native ABI v1 has no sleep/nanosleep operation (`Clock` only reads a clock).
  They are classified as `TimeOperation`.
- `fstat` (5), `stat` (4), `lstat` (6), `newfstatat` (262), and `statx` (332)
  are rejected as `StructLayoutMismatch`: the Linux `struct stat`/`statx`
  layout differs from the native 32-byte `Stat` record.
- `wait4` (61) and `waitid` (247) are rejected as `WaitOperation`: native
  `Wait` takes only `(pid, timeout_ms)` and does not expose Linux wait
  status, options, or `rusage`.
- `openat` remains limited to `AT_FDCWD`; directory-relative handles are not
  resolvable at this layer.

### Unsupported classification categories

`UnsupportedReason` (exposed through `unsupported_reason(number)` and
returned inside `TranslateError::Unsupported`) partitions commonly
encountered Linux x86-64 syscalls into deterministic diagnostic categories:

| Reason | Meaning | Examples (Linux `RAX`) |
|---|---|---|
| `UnknownSyscall` | Number is not in the translated or classified table | `451`, `9999` |
| `NoNativeEquivalent` | Valid Linux call with no native ABI v1 equivalent | `io_uring_setup` (425), `process_vm_readv` (310) |
| `StructLayoutMismatch` | Linux result struct layout differs from native ABI v1 | `stat` (4), `fstat` (5), `lstat` (6), `newfstatat` (262), `statx` (332) |
| `MemoryManagement` | No native memory-management equivalent | `mprotect` (10), `brk` (12), `madvise` (28), `mlock` (149) |
| `FilesystemOperation` | Path, metadata, directory, or vector-I/O operation | `lseek` (8), `getcwd` (79), `getdents64` (217), `readlinkat` (267), `openat2` (437) |
| `DescriptorControl` | File-descriptor table operation | `pipe` (22), `dup` (32), `dup2` (33), `fcntl` (72), `close_range` (436) |
| `ProcessControl` | Process/thread identity or execution control | `clone` (56), `fork` (57), `vfork` (58), `execve` (59), `gettid` (186), `prlimit64` (302), `clone3` (435) |
| `SignalHandling` | Signal setup or delivery | `rt_sigaction` (13), `rt_sigprocmask` (14), `kill` (62), `sigaltstack` (131) |
| `TimeOperation` | Clock/timer/sleep semantics not representable | `nanosleep` (35), `gettimeofday` (96), `clock_getres` (229), `clock_nanosleep` (230) |
| `WaitOperation` | Wait/event semantics not representable | `poll` (7), `select` (23), `wait4` (61), `epoll_wait` (232), `waitid` (247) |
| `Networking` | Networking operation | `socket` (41), `connect` (42), `bind` (49), `listen` (50) |
| `Synchronization` | Synchronization primitive | `futex` (202), `set_robust_list` (273), `rseq` (334) |
| `KernelControl` | Kernel/device/process introspection control | `ioctl` (16), `uname` (63), `prctl` (157), `arch_prctl` (158) |
| `Randomness` | Randomness source | `getrandom` (318) |

Argument validation for translated syscalls still uses
`TranslateError::InvalidArgument` and `TranslateError::Fault` as before;
classified unsupported syscalls are rejected before argument inspection so
their diagnostic is deterministic regardless of register contents.

### Open flags

Translated: access mode (`O_RDONLY`/`O_WRONLY`/`O_RDWR`), `O_CREAT`,
`O_TRUNC`, `O_APPEND`, `O_DIRECTORY`.

Accepted but inert at this boundary: `O_CLOEXEC` (a descriptor property owned
by the runtime) and `O_LARGEFILE` (inert on x86-64). The `mode` argument is
checked for range only when `O_CREAT` is present (`mode & !0o7777 == 0`) and
is otherwise ignored, because native ABI version 1 `open` has no mode
argument.

Rejected with `InvalidArgument`: `O_EXCL`, `O_NOCTTY`, `O_NONBLOCK`,
`O_DSYNC`, `O_DIRECT`, `O_NOFOLLOW`, `O_NOATIME`, `O_SYNC`, `O_PATH`,
`O_TMPFILE`, access mode `3`, and any undefined bit.

## Safety and fidelity model

- **Fail closed.** Unsupported syscalls, flags, clock ids, and malformed
  arguments produce typed errors instead of approximate behavior.
- **Re-validated by the native ABI.** Each candidate syscall is encoded and
  decoded through `alphex_abi::Syscall::decode`, so it satisfies native bounds,
  reserved-zero slots, flag validity, and canonical user-pointer checks.
- **Checked user-memory reads.** Path strings are scanned through the
  `UserMemoryReader` trait, which copies bytes with explicit bounds checks;
  the crate contains no `unsafe` code.
- **Linux errno compatible.** Native `SyscallError` codes are numerically
  identical to Linux x86-64 `errno` values; `to_linux_errno` exposes the
  conversion.
- **No memory validation for non-path buffers.** Buffer mapping/permission
  checks (`validate_memory`) remain the kernel's responsibility.

## Honest limitations

- This is a model/translation layer only. It is **not** wired into the booted
  kernel image, and no user-mode execution or Linux binary loader exists that
  calls it yet. It is a syscall-number/argument bridge, not an emulator, and
  **cannot execute Linux binaries**.
- Only 12 Linux x86-64 syscalls are translated (`read`, `write`, `open`,
  `close`, anonymous `mmap`, `munmap`, `sched_yield`, `getpid`, `exit`,
  `clock_gettime`, `exit_group`, `openat` with `AT_FDCWD`). Commonly
  encountered Linux syscalls outside that set are explicitly classified with
  `UnsupportedReason` rather than silently approximated; the table is not
  exhaustive and unlisted numbers return `UnknownSyscall`.
- `gettid` deliberately does not map to `GetPid`, and `wait4`/`nanosleep`/
  `fstat`/`stat` are rejected for the semantic and layout reasons described
  above.
- `openat` only supports `AT_FDCWD`; directory-relative handles are not
  resolvable at this layer.
- File creation modes are not forwarded to the native ABI.
- Proper support for running real Linux binaries requires a loader, TLS setup,
  signal delivery, vDSO, and many additional syscalls; this crate is one
  verified building block toward that goal.

## Verification

Built and tested offline with the project's direct `rustc` toolchain
(`--edition=2024 -D warnings`, dependency `alphex_abi` rlib built with the
same flags):

- `alphex-linux-abi`: **49 tests passed**, 0 failed (`--test`)
- The dependency `alphex-abi` rlib compiled cleanly; its own test suite was
  not re-run as part of this crate's verification.

See `docs/IMPLEMENTATION-STATUS.md` for overall project status (that file is
maintained separately and may lag this crate's test count).
