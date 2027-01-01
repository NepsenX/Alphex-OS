# alphex-ramfs

A small, deterministic, fixed-capacity in-memory filesystem model for Alphex OS.

## Status

- **Host-tested `no_std` model, wired into the M8 boot kernel.** The
  `kernel/alphex-boot` image links this crate as a static `RamFs` in `.bss` and
  backs its `open`/`close`/`stat`/`read`/`write` syscalls for per-process
  fds 3..=7 (see `kernel/alphex-boot/README.md` and `BOOT-TEST.md`). It is not
  wired into a VFS layer, persistent storage, or a multi-core safe lock.
- **No external dependencies.** `#![forbid(unsafe_code)]` and
  `#![cfg_attr(not(test), no_std)]`.
- **No allocator.** Every byte of file and handle state lives inside one
  `RamFs` value (`[FileSlot; MAX_FILES]`, `[HandleSlot; MAX_OPEN_HANDLES]`).
- **Verified with direct `rustc`**, not `cargo`:
  ```sh
  R=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc
  "$R" --edition=2024 --test crates/alphex-ramfs/src/lib.rs -D warnings -o /tmp/test-ramfs
  /tmp/test-ramfs
  "$R" --edition=2024 --crate-type rlib --crate-name alphex_ramfs -D warnings \
    -o /tmp/libalphex_ramfs.rlib crates/alphex-ramfs/src/lib.rs
  ```

## Limits

| Constant | Value | Meaning |
|---|---:|---|
| `MAX_FILES` | 16 | Maximum live files (directories are implicit, not slot-allocated) |
| `MAX_PATH` | 128 bytes | Maximum path length in bytes, including leading `/` |
| `MAX_FILE_SIZE` | 4096 bytes | Maximum size of one file |
| `MAX_OPEN_HANDLES` | 16 | Maximum live open handles |
| `ABI_STAT_LEN` | 32 bytes | Size of the self-defined stat encoding |

`RamFs` is roughly 70 KiB and should live in kernel BSS/static storage or a
carefully sized stack frame, not on a small interrupt stack.

## Namespace and path rules

- A path is a UTF-8 `&str` whose UTF-8 byte length is between 1 and `MAX_PATH`.
- It must start with `/`.
- `/` is the root directory. `stat("/")` and `exists("/")` succeed; operations
  that require a regular file (`create`, `write`, `read`, `truncate`, `remove`,
  `open`) reject root.
- Validation is **strict**: empty components (`//`), `.` and `..` components,
  trailing slashes on files (`/file/`), embedded NUL bytes, relative paths, and
  over-length paths are rejected with `FsError::InvalidPath`. Slashes are never
  normalized or deduplicated.
- Slashes after the leading `/` are treated as directory separators. Directories
  are implicit: a directory exists exactly when `/` or when at least one stored
  file has it as a strict path prefix. There is no `mkdir`, no empty directory,
  and no directory slot; removing the last file below `/a` removes `/a` from
  existence.
- A file and a directory cannot share a path, and no file may be an ancestor of
  another file (`/a` as a file conflicts with `/a/b`). Conflicts return
  `AlreadyExists` or `NotADirectory`.
- The model is a single flat set of file slots with path-derived directories.
  It has no symlinks, permission bits, ownership, timestamps, hard links, mount
  points, or persistence.
- `validate_path(path)` exposes the same strict parser for callers that need to
  reject paths before invoking an operation.

## Write, read, and handle semantics

- `create(path)` creates an empty regular file. It never creates parents
  explicitly and never overwrites an existing file or directory.
- `write(path, data, offset)` requires an existing file; it does **not** create
  on write (`NotFound` if missing). Writing beyond EOF zero-fills the gap, up to
  `MAX_FILE_SIZE`. Writing inside existing bytes overwrites them. A zero-length
  write is a no-op and does not extend the file. An `offset` above
  `MAX_FILE_SIZE` returns `InvalidOffset`; a non-empty range ending past
  `MAX_FILE_SIZE` returns `TooLarge`. Handle writes apply the same bounds to the
  handle cursor (or current EOF for `APPEND`).
- `read(path, offset, out)` returns up to `out.len()` bytes. `offset == size` is
  EOF and returns `Ok(0)`; `offset > size` is `InvalidOffset`. Reading a
  directory or root with file operations returns `NotAFile`.
- `truncate(path, len)` changes an existing file to exactly `len` bytes,
  zero-filling growth and zeroing discarded bytes. `len > MAX_FILE_SIZE` is
  `TooLarge`.
- `remove(path)` removes a regular file and invalidates every open handle that
  refers to it. Removing a directory, including `/`, returns `NotAFile`.
- `exists(path)` returns `false` for invalid paths instead of panicking.
- `stat(path)` returns `FileStat { size, kind }`; `size` is always 0 for
  directories. `FileKind` is `File` or `Directory`.
- `stat_handle(handle)` returns the same `FileStat` for the open file referenced
  by a live handle, for use by a kernel `stat(fd)` syscall. It validates the
  handle with the same generation and used-slot checks as the other handle
  operations, does not move the cursor, and requires neither `READ` nor `WRITE`
  permission. Closed, stale, or forged handles return `BadHandle` without
  mutating state. Since only regular files can be opened, the result is always
  `FileKind::File`.
- `iter()` / `list()` yield `FileEntry { path, stat }` for live files in slot
  order (creation order, with reused slots appearing at their slot position).
  This is not a recursive directory listing or a stable sorted readdir order.
- `open(path, flags)` supports:
  - `READ`, `WRITE` (must request at least one; `InvalidFlags` otherwise);
  - `CREATE` creates the file if missing, otherwise opens the existing file;
  - `TRUNCATE` requires `WRITE`, clears an existing file (or newly created file)
    to zero bytes before opening;
  - `APPEND` requires `WRITE`; every `write_handle` writes at current EOF and
    moves the handle cursor to the new end, regardless of the cursor.
- Handles have independent cursors starting at 0. File contents and sizes are
  shared with all other handles and path operations. `read_handle` returns
  `Ok(0)` at or beyond EOF; `write_handle` writes at the cursor (or EOF for
  `APPEND`) and advances the cursor. `seek_handle(handle, offset)` sets the
  cursor and rejects offsets above `MAX_FILE_SIZE` with `InvalidOffset`.
- `close_handle` invalidates the token; double close, use after close, use
  after `remove`, and forged/stale tokens return `BadHandle`. Closing does not
  delete the file.
- Handles and files are bounded: file-table or handle-table exhaustion returns
  `NoSpace`. An `open` failure performs no partial mutation (for example, a full
  handle table does not create a file).

## Error model

All public fallible operations return `Result<_, FsError>` and fail closed
with no partial mutation on error. `FsError` is:

`InvalidPath`, `NotFound`, `AlreadyExists`, `NoSpace`, `TooLarge`,
`InvalidOffset`, `BadHandle`, `NotAFile`, `NotADirectory`,
`PermissionDenied`, `InvalidFlags`.

## Native ABI v1 stat record

`FileStat::encode_abi(&self) -> [u8; ABI_STAT_LEN]` emits this self-defined
32-byte record, formatted little-endian with natural 8-byte field alignment:

| Offset | Size | Field | Value |
|---:|---:|---|---|
| `0x00` | 4 | `version` | `u32`, always `ABI_STAT_VERSION` = `1` |
| `0x04` | 4 | `kind` | `u32`: `1` = file, `2` = directory |
| `0x08` | 8 | `size_bytes` | `u64` zero-extended from `FileStat::size` |
| `0x10` | 8 | `reserved0` | `u64`, always `0` |
| `0x18` | 8 | `reserved1` | `u64`, always `0` |

The 32-byte total is a multiple of 8 and every 8-byte field starts at an
8-byte-aligned offset. Callers that require an aligned record (`#[repr(C,
align(8))]`) must place the returned bytes into an 8-byte-aligned 32-byte
buffer; `[u8; 32]` itself only has byte alignment. Readers must check
`version == 1` and ignore reserved bytes.

**This is not the Linux `struct stat` layout and is not layout-compatible with
any Linux architecture's `stat`, `statx`, or `newfstatat` record.** It is a
private Alphex native v1 encoding that only this crate and future Alphex
syscall glue define.

## Concurrency and safety

- Single-threaded, single-process model; no locks, atomics, interrupts, or
  concurrent access. Callers must serialize access externally.
- No `unsafe`; all indexing is bounds-checked by Rust and all arithmetic that
  could overflow is checked.
- No data is persisted and contents disappear when `RamFs` is dropped.
