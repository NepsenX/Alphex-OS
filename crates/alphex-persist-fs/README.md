# alphex-persist-fs

A fixed-capacity, persistent, block-backed filesystem **model** for Alphex OS.

## Status and scope

- **Host-tested model crate only.** It is **not** wired into the boot kernel,
  `kernel/alphex-boot`, or any VFS layer. Nothing in the workspace depends on
  it yet.
- `#![forbid(unsafe_code)]` and `#![cfg_attr(not(test), no_std)]`.
- **No allocator:** all filesystem state lives inside one `PersistFs<D>` value
  and on the caller's block device. Test-only code uses `std` collections.
- **Single-threaded:** the filesystem takes `&mut self` for mutations and
  performs no locking. Callers must serialize access.
- **No permissions, timestamps, directories, or symlinks:** files are stored
  at flat absolute paths; directories are not modeled.
- **Not crash-safe or power-fail atomic.** CRC32 checks on the superblock and
  per-file contents detect corruption at mount and on read, and the allocator
  tries to leave metadata untouched when an operation fails validation or I/O,
  but there is no journal, double-buffered superblock, or write ordering
  guarantee. A device failure partway through rewriting a file's blocks can
  leave old metadata pointing at partially updated data (which the CRC will
  then reject on read/remount).
- **Write-back metadata:** mutating operations update in-memory file-table
  metadata and write data blocks immediately; the superblock is only written
  by `flush()` (or `format()`). Changes not followed by a successful `flush()`
  are not discoverable after remount.
- **Contiguous allocation:** each file occupies one contiguous run of data
  blocks. First-fit allocation is used; growth extends in place when possible
  and otherwise relocates the file to a free run of the new size. Fragmentation
  can therefore return `NoSpace` even when total free blocks would suffice.

## Fixed limits

| Constant | Value | Meaning |
|---|---:|---|
| `BLOCK_SIZE` | 4096 | Block size in bytes (device must report exactly this) |
| `MAX_FILES` | 8 | File-table slots |
| `MAX_PATH` | 48 | Maximum path bytes including leading `/` |
| `MAX_FILE_BLOCKS` | 16 | Maximum contiguous data blocks per file |
| `MAX_FILE_SIZE` | 65536 | `MAX_FILE_BLOCKS * BLOCK_SIZE` |
| `MIN_DEVICE_BLOCKS` | 2 | Superblock plus at least one data block |
| `MAX_DEVICE_BLOCKS` | 512 | Largest accepted device |
| `ENTRY_SIZE` | 96 | On-disk file-table entry size |

## On-disk format (little-endian, deterministic)

- **Block 0 — superblock:**
  - `0..8` magic `ALPXPFS1`
  - `8..12` version `u32` (1)
  - `12..16` block size `u32` (4096)
  - `16..20` total blocks `u32`
  - `20..24` max files `u32` (8)
  - `24..28` entry size `u32` (96)
  - `28..32` used file count `u32`
  - `32..36` free data blocks `u32`
  - `36..40` flags `u32` (0; reserved)
  - `40..808` file table: 8 entries of 96 bytes
  - `808..4092` zero padding
  - `4092..4096` CRC32 (IEEE) over bytes `0..4092`
- **Entry (96 bytes):** flags (`u32`, bit 0 = used), path length (`u32`),
  size (`u32`), block count (`u32`), first data block (`u32`), data CRC32
  (`u32`), reserved zero bytes `24..32`, path bytes `32..80` (NUL-padded),
  reserved zero bytes `80..96`. Unused entries are all zero.
- **Blocks 1..total_blocks:** file data. Each file uses a contiguous range
  starting at its recorded first block. Bytes past the logical size inside a
  block are zeroed on write/truncate and ignored by the CRC and read paths.

Mount validates device geometry, magic, version, superblock CRC, header
constants, zero padding, entry structure and reserved bytes, path grammar,
unique paths, size/block-count consistency, in-bounds non-overlapping data
ranges, file count/free-block accounting, and finally each file's data CRC.
`read()` also re-validates the file CRC before returning bytes from an already
mounted filesystem.

## Operations

`format`, `mount`, `create`, `write`, `read`, `truncate`, `remove`, `list`,
`stat`, and `flush` are provided on `PersistFs<D: BlockDevice>`. The
`BlockDevice` trait has fallible `read_block`/`write_block`/`flush` plus
explicit `block_size()` and `block_count()`; implementations are expected to
bounds-check indices and buffer lengths.

Write semantics: `offset` must be `<= size`; writing at `offset == size`
appends; existing bytes beyond the written range are preserved; new gaps are
zero-filled; `MAX_FILE_SIZE` and free-space limits are enforced before any
metadata change. `truncate` shrinks (freeing trailing blocks) or grows
(zero-filling) up to `MAX_FILE_SIZE`. Paths use the strict grammar from
`alphex-ramfs`: non-empty absolute path, at most `MAX_PATH` bytes, no NUL, no
empty/`.`/`..` components, no trailing slash; root `/` is rejected for file
operations.

## Verification

Verified with direct `rustc` (no cargo, no network):

```sh
R=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc
mkdir -p /tmp/persistfs-libs /tmp/persistfs-tests

"$R" --edition=2024 --crate-type=rlib --crate-name alphex_persist_fs \
  -D warnings -o /tmp/persistfs-libs/libalphex_persist_fs.rlib \
  crates/alphex-persist-fs/src/lib.rs

"$R" --edition=2024 --test -D warnings \
  -o /tmp/persistfs-tests/persistfs-tests \
  crates/alphex-persist-fs/src/lib.rs

/tmp/persistfs-tests/persistfs-tests
```

The host test suite contains 62 tests using an in-memory `BlockDevice` with
fault injection and shared backing storage for corruption tests.
