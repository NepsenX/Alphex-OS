#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

//! Fixed-capacity persistent block-backed filesystem model.
//!
//! This crate implements a small, deterministic, allocation-free filesystem
//! that stores its metadata and file data on a caller-supplied block device.
//! It is a host-tested model only: it is not wired into the boot kernel, has
//! no permissions or timestamps, is single-threaded, and its integrity checks
//! do not make it crash-safe or power-fail atomic.
//!
//! See `README.md` for the full on-disk format and scope statement.

use core::fmt;

/// Size of one block in bytes. The superblock and all data blocks use this size.
pub const BLOCK_SIZE: usize = 4096;
/// Magic bytes at offset 0 of the superblock.
pub const MAGIC: [u8; 8] = *b"ALPXPFS1";
/// On-disk format version written into the superblock.
pub const VERSION: u32 = 1;
/// Maximum number of live files (the file table is fixed at this size).
pub const MAX_FILES: usize = 8;
/// Maximum path length in bytes, including the leading `/`.
pub const MAX_PATH: usize = 48;
/// Maximum number of data blocks one file may occupy.
pub const MAX_FILE_BLOCKS: usize = 16;
/// Maximum size of one file in bytes.
pub const MAX_FILE_SIZE: usize = MAX_FILE_BLOCKS * BLOCK_SIZE;
/// Minimum device size accepted by `format`/`mount` (superblock + 1 data block).
pub const MIN_DEVICE_BLOCKS: usize = 2;
/// Maximum device size accepted by `format`/`mount`.
pub const MAX_DEVICE_BLOCKS: usize = 512;

/// Size of one file-table entry in bytes.
pub const ENTRY_SIZE: usize = 96;
/// Offset of the file table inside the superblock block.
const TABLE_OFFSET: usize = 40;
/// End offset of the file table inside the superblock block.
const TABLE_END: usize = TABLE_OFFSET + MAX_FILES * ENTRY_SIZE;
/// Offset of the superblock CRC32 value (over bytes `0..CRC_OFFSET`).
const CRC_OFFSET: usize = BLOCK_SIZE - 4;

const _: () = assert!(MAX_PATH <= u8::MAX as usize);
const _: () = assert!(MAX_FILE_SIZE <= u32::MAX as usize);
const _: () = assert!(TABLE_END <= CRC_OFFSET);
const _: () = assert!(ENTRY_SIZE == 32 + MAX_PATH + 16);

/// Errors reported by a [`BlockDevice`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceError {
    /// Block index was outside `0..block_count()`.
    OutOfBounds,
    /// Buffer length did not match the device block size, or the device
    /// reported an unsupported block size for a fixed-size operation.
    InvalidBuffer,
    /// The backing device reported an I/O failure.
    Io,
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OutOfBounds => "block index out of bounds",
            Self::InvalidBuffer => "invalid block buffer",
            Self::Io => "device I/O error",
        })
    }
}

impl core::error::Error for DeviceError {}

/// Errors returned by filesystem operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsError {
    /// The block device has an unsupported block size or block count.
    InvalidDevice,
    /// The superblock magic did not match [`MAGIC`].
    InvalidMagic,
    /// The superblock version did not match [`VERSION`].
    UnsupportedVersion,
    /// The superblock CRC32 did not match its contents.
    BadChecksum,
    /// A superblock header field was invalid or inconsistent.
    CorruptSuperblock,
    /// The file table failed structural or accounting validation.
    CorruptFileTable,
    /// A file's stored data CRC32 did not match its contents.
    CorruptData,
    /// The underlying block device returned an error.
    Device(DeviceError),
    /// Path is empty, relative, too long, root for a file operation, or
    /// violates the strict path grammar.
    InvalidPath,
    /// No file exists at the path.
    NotFound,
    /// A file already exists at the path.
    AlreadyExists,
    /// The file table or the data block area is full.
    NoSpace,
    /// The operation would exceed [`MAX_FILE_SIZE`] or overflow.
    TooLarge,
    /// Offset is outside the permitted range for the operation.
    InvalidOffset,
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDevice => f.write_str("invalid block device"),
            Self::InvalidMagic => f.write_str("invalid filesystem magic"),
            Self::UnsupportedVersion => f.write_str("unsupported filesystem version"),
            Self::BadChecksum => f.write_str("bad superblock checksum"),
            Self::CorruptSuperblock => f.write_str("corrupt superblock"),
            Self::CorruptFileTable => f.write_str("corrupt file table"),
            Self::CorruptData => f.write_str("corrupt file data"),
            Self::Device(e) => write!(f, "device error: {e}"),
            Self::InvalidPath => f.write_str("invalid path"),
            Self::NotFound => f.write_str("not found"),
            Self::AlreadyExists => f.write_str("already exists"),
            Self::NoSpace => f.write_str("no space left"),
            Self::TooLarge => f.write_str("file too large"),
            Self::InvalidOffset => f.write_str("invalid offset"),
        }
    }
}

impl core::error::Error for FsError {}

/// Fixed-size block device interface.
///
/// Implementations must report a constant `block_size()` and `block_count()`.
/// `read_block` must reject `index >= block_count()` with
/// [`DeviceError::OutOfBounds`] and any `buf` whose length differs from
/// `block_size()` with [`DeviceError::InvalidBuffer`]. `write_block` must do
/// the same for `buf`. `flush` must make previously written blocks durable
/// before returning `Ok(())`.
pub trait BlockDevice {
    /// Explicit block size in bytes.
    fn block_size(&self) -> usize;
    /// Total number of blocks on the device.
    fn block_count(&self) -> usize;
    /// Read block `index` into `buf` (`buf.len()` must equal `block_size()`).
    fn read_block(&mut self, index: u32, buf: &mut [u8]) -> Result<(), DeviceError>;
    /// Write `buf` to block `index` (`buf.len()` must equal `block_size()`).
    fn write_block(&mut self, index: u32, buf: &[u8]) -> Result<(), DeviceError>;
    /// Flush previously written blocks to persistent storage.
    fn flush(&mut self) -> Result<(), DeviceError>;
}

/// Metadata for a stored file, borrowed from a [`PersistFs`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileStat<'a> {
    /// Validated absolute file path.
    pub path: &'a str,
    /// Logical size in bytes.
    pub size: u32,
    /// Number of contiguous data blocks allocated.
    pub blocks: u32,
    /// Index of the first data block, or `None` for an empty file.
    pub first_block: Option<u32>,
    /// CRC32 (IEEE) of the logical file contents.
    pub checksum: u32,
}

/// Iterator over live files in file-table slot order.
pub struct FileIter<'a> {
    entries: &'a [FileEntry; MAX_FILES],
    next: usize,
}

impl<'a> Iterator for FileIter<'a> {
    type Item = FileStat<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        while self.next < MAX_FILES {
            let entry = &self.entries[self.next];
            self.next += 1;
            if entry.used {
                let path = core::str::from_utf8(&entry.path[..entry.path_len as usize]).ok()?;
                return Some(FileStat {
                    path,
                    size: entry.size,
                    blocks: entry.block_count,
                    first_block: if entry.block_count == 0 {
                        None
                    } else {
                        Some(entry.data_start)
                    },
                    checksum: entry.data_crc,
                });
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
struct FileEntry {
    used: bool,
    path: [u8; MAX_PATH],
    path_len: u8,
    size: u32,
    data_start: u32,
    block_count: u32,
    data_crc: u32,
}

impl FileEntry {
    const EMPTY: Self = Self {
        used: false,
        path: [0u8; MAX_PATH],
        path_len: 0,
        size: 0,
        data_start: 0,
        block_count: 0,
        data_crc: 0,
    };
}

#[derive(Clone, Copy)]
enum Placement {
    Keep,
    Move(u32),
}

/// A mounted fixed-capacity filesystem backed by `D`.
pub struct PersistFs<D: BlockDevice> {
    device: D,
    total_blocks: u32,
    free_blocks: u32,
    entries: [FileEntry; MAX_FILES],
    dirty: bool,
}

impl<D: BlockDevice> fmt::Debug for PersistFs<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistFs")
            .field("total_blocks", &self.total_blocks)
            .field("free_blocks", &self.free_blocks)
            .field("file_count", &self.file_count())
            .field("dirty", &self.dirty)
            .finish()
    }
}

impl<D: BlockDevice> PersistFs<D> {
    /// Format `device`, writing a fresh empty superblock.
    ///
    /// Fails with [`FsError::InvalidDevice`] unless the device reports
    /// [`BLOCK_SIZE`] and between [`MIN_DEVICE_BLOCKS`] and
    /// [`MAX_DEVICE_BLOCKS`] blocks (inclusive).
    pub fn format(device: D) -> Result<Self, FsError> {
        let block_size = device.block_size();
        let total = device.block_count();
        if block_size != BLOCK_SIZE || total < MIN_DEVICE_BLOCKS || total > MAX_DEVICE_BLOCKS {
            return Err(FsError::InvalidDevice);
        }
        let mut fs = Self {
            device,
            total_blocks: total as u32,
            free_blocks: (total - 1) as u32,
            entries: [FileEntry::EMPTY; MAX_FILES],
            dirty: false,
        };
        let superblock = fs.encode_superblock();
        fs.device
            .write_block(0, &superblock)
            .map_err(FsError::Device)?;
        fs.device.flush().map_err(FsError::Device)?;
        Ok(fs)
    }

    /// Validate and mount an existing filesystem from `device`.
    ///
    /// Rejects invalid device geometry, bad magic/version/checksum, corrupt
    /// superblock fields, structurally invalid file tables, invalid free-block
    /// accounting, and file data whose CRC32 does not match.
    pub fn mount(mut device: D) -> Result<Self, FsError> {
        let block_size = device.block_size();
        let count = device.block_count();
        if block_size != BLOCK_SIZE || count < MIN_DEVICE_BLOCKS || count > MAX_DEVICE_BLOCKS {
            return Err(FsError::InvalidDevice);
        }
        let mut block = [0u8; BLOCK_SIZE];
        device.read_block(0, &mut block).map_err(FsError::Device)?;

        if block[0..8] != MAGIC {
            return Err(FsError::InvalidMagic);
        }
        let version = get_u32(&block, 8);
        if version != VERSION {
            return Err(FsError::UnsupportedVersion);
        }
        let stored_crc = get_u32(&block, CRC_OFFSET);
        if stored_crc != crc32(&block[..CRC_OFFSET]) {
            return Err(FsError::BadChecksum);
        }

        let stored_block_size = get_u32(&block, 12);
        let total_blocks = get_u32(&block, 16);
        let max_files = get_u32(&block, 20);
        let entry_size = get_u32(&block, 24);
        let file_count = get_u32(&block, 28);
        let free_blocks = get_u32(&block, 32);
        let flags = get_u32(&block, 36);
        if stored_block_size != BLOCK_SIZE as u32
            || total_blocks != count as u32
            || max_files != MAX_FILES as u32
            || entry_size != ENTRY_SIZE as u32
            || flags != 0
        {
            return Err(FsError::CorruptSuperblock);
        }
        if block[TABLE_END..CRC_OFFSET].iter().any(|&b| b != 0) {
            return Err(FsError::CorruptSuperblock);
        }

        let mut entries = [FileEntry::EMPTY; MAX_FILES];
        let mut used_count = 0u32;
        let mut used_blocks = 0u32;

        for i in 0..MAX_FILES {
            let base = TABLE_OFFSET + i * ENTRY_SIZE;
            let raw = &block[base..base + ENTRY_SIZE];
            let slot_flags = get_u32(raw, 0);
            if slot_flags == 0 {
                if raw.iter().any(|&b| b != 0) {
                    return Err(FsError::CorruptFileTable);
                }
                continue;
            }
            if slot_flags != 1 {
                return Err(FsError::CorruptFileTable);
            }
            if get_u32(raw, 24) != 0
                || get_u32(raw, 28) != 0
                || raw[80..ENTRY_SIZE].iter().any(|&b| b != 0)
            {
                return Err(FsError::CorruptFileTable);
            }
            let path_len_u32 = get_u32(raw, 4);
            if path_len_u32 == 0 || path_len_u32 as usize > MAX_PATH {
                return Err(FsError::CorruptFileTable);
            }
            let path_len = path_len_u32 as usize;
            let path_field = &raw[32..32 + MAX_PATH];
            if path_field[path_len..].iter().any(|&b| b != 0) {
                return Err(FsError::CorruptFileTable);
            }
            let path_str = core::str::from_utf8(&path_field[..path_len])
                .map_err(|_| FsError::CorruptFileTable)?;
            validate_file_path(path_str).map_err(|_| FsError::CorruptFileTable)?;

            for prev in entries.iter().take(i) {
                if prev.used && &prev.path[..prev.path_len as usize] == &path_field[..path_len] {
                    return Err(FsError::CorruptFileTable);
                }
            }

            let size = get_u32(raw, 8);
            let block_count = get_u32(raw, 12);
            let data_start = get_u32(raw, 16);
            let data_crc = get_u32(raw, 20);
            if size > MAX_FILE_SIZE as u32 {
                return Err(FsError::CorruptFileTable);
            }
            if block_count != blocks_for(size) {
                return Err(FsError::CorruptFileTable);
            }
            if block_count == 0 {
                if size != 0 || data_start != 0 || data_crc != 0 {
                    return Err(FsError::CorruptFileTable);
                }
            } else {
                if data_start == 0 {
                    return Err(FsError::CorruptFileTable);
                }
                let end = data_start
                    .checked_add(block_count)
                    .ok_or(FsError::CorruptFileTable)?;
                if end > total_blocks {
                    return Err(FsError::CorruptFileTable);
                }
                for prev in entries.iter().take(i) {
                    if prev.used && prev.block_count != 0 {
                        let prev_end = prev.data_start + prev.block_count;
                        if data_start < prev_end && prev.data_start < end {
                            return Err(FsError::CorruptFileTable);
                        }
                    }
                }
            }
            used_blocks = used_blocks
                .checked_add(block_count)
                .ok_or(FsError::CorruptFileTable)?;
            used_count += 1;

            let mut entry = FileEntry::EMPTY;
            entry.used = true;
            entry.path[..path_len].copy_from_slice(&path_field[..path_len]);
            entry.path_len = path_len as u8;
            entry.size = size;
            entry.data_start = data_start;
            entry.block_count = block_count;
            entry.data_crc = data_crc;
            entries[i] = entry;
        }

        if used_count != file_count {
            return Err(FsError::CorruptFileTable);
        }
        if used_blocks > total_blocks - 1 {
            return Err(FsError::CorruptFileTable);
        }
        if free_blocks != total_blocks - 1 - used_blocks {
            return Err(FsError::CorruptFileTable);
        }

        let mut fs = Self {
            device,
            total_blocks,
            free_blocks,
            entries,
            dirty: false,
        };

        for i in 0..MAX_FILES {
            let entry = fs.entries[i];
            if entry.used {
                let crc = fs.compute_crc(entry.data_start, entry.block_count, entry.size)?;
                if crc != entry.data_crc {
                    return Err(FsError::CorruptData);
                }
            }
        }
        Ok(fs)
    }

    /// Create an empty file at `path`.
    pub fn create(&mut self, path: &str) -> Result<(), FsError> {
        validate_file_path(path)?;
        let bytes = path.as_bytes();
        if self
            .entries
            .iter()
            .any(|e| e.used && &e.path[..e.path_len as usize] == bytes)
        {
            return Err(FsError::AlreadyExists);
        }
        let slot = self
            .entries
            .iter()
            .position(|e| !e.used)
            .ok_or(FsError::NoSpace)?;
        let mut entry = FileEntry::EMPTY;
        entry.used = true;
        entry.path[..bytes.len()].copy_from_slice(bytes);
        entry.path_len = bytes.len() as u8;
        self.entries[slot] = entry;
        self.dirty = true;
        Ok(())
    }

    /// Write `data` into `path` starting at `offset`, extending with zero fill
    /// if needed, and return the number of bytes written.
    ///
    /// `offset` must not exceed the current file size. If the resulting size
    /// would exceed [`MAX_FILE_SIZE`], or the new blocks do not fit, nothing
    /// in the metadata is changed and an error is returned.
    pub fn write(&mut self, path: &str, offset: u32, data: &[u8]) -> Result<usize, FsError> {
        let idx = self.find_index(path)?;
        let entry = self.entries[idx];
        if offset > entry.size {
            return Err(FsError::InvalidOffset);
        }
        if data.len() > MAX_FILE_SIZE {
            return Err(FsError::TooLarge);
        }
        let len = data.len();
        let len_u32 = len as u32;
        let end = offset.checked_add(len_u32).ok_or(FsError::TooLarge)?;
        if end > MAX_FILE_SIZE as u32 {
            return Err(FsError::TooLarge);
        }
        if len == 0 {
            return Ok(0);
        }
        let new_size = if end > entry.size { end } else { entry.size };
        let new_count = blocks_for(new_size);
        let placement = self.plan_place(idx, &entry, new_count)?;

        let old_start = entry.data_start;
        let old_count = entry.block_count;
        let target_start = match placement {
            Placement::Keep => old_start,
            Placement::Move(start) => start,
        };

        let mut block = [0u8; BLOCK_SIZE];
        let old_size = entry.size as usize;
        let new_size_usize = new_size as usize;
        let write_start = offset as usize;
        let write_end = write_start + len;

        for j in 0..new_count {
            let block_start = (j as usize) * BLOCK_SIZE;
            if j < old_count {
                let src = old_start.checked_add(j).ok_or(FsError::CorruptFileTable)?;
                self.device.read_block(src, &mut block).map_err(FsError::Device)?;
            } else {
                block = [0u8; BLOCK_SIZE];
            }

            // Zero any bytes that were outside the old logical size (new gap
            // or tail of a partial block) before applying the write patch.
            let keep = old_size.saturating_sub(block_start);
            if keep < BLOCK_SIZE {
                block[keep..].fill(0);
            }

            let lo = write_start.max(block_start);
            let hi = write_end.min(block_start + BLOCK_SIZE);
            if lo < hi {
                let dst = lo - block_start;
                let src = lo - write_start;
                let count = hi - lo;
                block[dst..dst + count].copy_from_slice(&data[src..src + count]);
            }

            let valid = new_size_usize.saturating_sub(block_start);
            if valid < BLOCK_SIZE {
                block[valid..].fill(0);
            }

            let dst_index = target_start.checked_add(j).ok_or(FsError::CorruptFileTable)?;
            self.device
                .write_block(dst_index, &block)
                .map_err(FsError::Device)?;
        }

        let crc = self.compute_crc(target_start, new_count, new_size)?;
        let target = &mut self.entries[idx];
        target.data_start = if new_count == 0 { 0 } else { target_start };
        target.block_count = new_count;
        target.size = new_size;
        target.data_crc = crc;
        self.free_blocks = self
            .free_blocks
            .checked_add(old_count)
            .and_then(|v| v.checked_sub(new_count))
            .ok_or(FsError::CorruptSuperblock)?;
        self.dirty = true;
        Ok(len)
    }

    /// Read up to `buf.len()` bytes from `path` starting at `offset`.
    ///
    /// Returns the number of bytes copied. If `offset == size`, returns `0`.
    /// If `offset > size`, returns [`FsError::InvalidOffset`]. The stored file
    /// CRC32 is verified before any bytes are returned.
    pub fn read(&mut self, path: &str, offset: u32, buf: &mut [u8]) -> Result<usize, FsError> {
        let idx = self.find_index(path)?;
        let entry = self.entries[idx];
        if offset > entry.size {
            return Err(FsError::InvalidOffset);
        }
        self.verify_entry(&entry)?;
        let available = (entry.size - offset) as usize;
        let count = buf.len().min(available);
        if count == 0 {
            return Ok(0);
        }
        let mut done = 0usize;
        let mut block = [0u8; BLOCK_SIZE];
        while done < count {
            let pos = offset as usize + done;
            let block_offset = (pos / BLOCK_SIZE) as u32;
            let in_block = pos % BLOCK_SIZE;
            let take = (BLOCK_SIZE - in_block).min(count - done);
            let index = entry
                .data_start
                .checked_add(block_offset)
                .ok_or(FsError::CorruptFileTable)?;
            self.device
                .read_block(index, &mut block)
                .map_err(FsError::Device)?;
            buf[done..done + take].copy_from_slice(&block[in_block..in_block + take]);
            done += take;
        }
        Ok(count)
    }

    /// Resize `path` to `new_size` bytes, zero-filling when growing.
    pub fn truncate(&mut self, path: &str, new_size: u32) -> Result<(), FsError> {
        let idx = self.find_index(path)?;
        if new_size > MAX_FILE_SIZE as u32 {
            return Err(FsError::TooLarge);
        }
        let entry = self.entries[idx];
        if new_size == entry.size {
            return Ok(());
        }
        let new_count = blocks_for(new_size);
        let placement = self.plan_place(idx, &entry, new_count)?;

        let old_start = entry.data_start;
        let old_count = entry.block_count;
        let target_start = match placement {
            Placement::Keep => old_start,
            Placement::Move(start) => start,
        };
        let kept_size = entry.size.min(new_size) as usize;
        let mut block = [0u8; BLOCK_SIZE];

        for j in 0..new_count {
            let block_start = (j as usize) * BLOCK_SIZE;
            if j < old_count {
                let src = old_start.checked_add(j).ok_or(FsError::CorruptFileTable)?;
                self.device.read_block(src, &mut block).map_err(FsError::Device)?;
            } else {
                block = [0u8; BLOCK_SIZE];
            }
            let keep = kept_size.saturating_sub(block_start);
            if keep < BLOCK_SIZE {
                block[keep..].fill(0);
            }
            let dst_index = target_start.checked_add(j).ok_or(FsError::CorruptFileTable)?;
            self.device
                .write_block(dst_index, &block)
                .map_err(FsError::Device)?;
        }

        let crc = self.compute_crc(target_start, new_count, new_size)?;
        let target = &mut self.entries[idx];
        target.data_start = if new_count == 0 { 0 } else { target_start };
        target.block_count = new_count;
        target.size = new_size;
        target.data_crc = crc;
        self.free_blocks = self
            .free_blocks
            .checked_add(old_count)
            .and_then(|v| v.checked_sub(new_count))
            .ok_or(FsError::CorruptSuperblock)?;
        self.dirty = true;
        Ok(())
    }

    /// Remove the file at `path`, freeing its file-table slot and data blocks.
    pub fn remove(&mut self, path: &str) -> Result<(), FsError> {
        let idx = self.find_index(path)?;
        let entry = self.entries[idx];
        self.free_blocks = self
            .free_blocks
            .checked_add(entry.block_count)
            .ok_or(FsError::CorruptSuperblock)?;
        self.entries[idx] = FileEntry::EMPTY;
        self.dirty = true;
        Ok(())
    }

    /// Look up metadata for `path`.
    pub fn stat(&self, path: &str) -> Result<FileStat<'_>, FsError> {
        let idx = self.find_index(path)?;
        let entry = &self.entries[idx];
        let path = core::str::from_utf8(&entry.path[..entry.path_len as usize])
            .map_err(|_| FsError::CorruptFileTable)?;
        Ok(FileStat {
            path,
            size: entry.size,
            blocks: entry.block_count,
            first_block: if entry.block_count == 0 {
                None
            } else {
                Some(entry.data_start)
            },
            checksum: entry.data_crc,
        })
    }

    /// Iterate over all live files in file-table slot order.
    pub fn list(&self) -> FileIter<'_> {
        FileIter {
            entries: &self.entries,
            next: 0,
        }
    }

    /// Persist metadata (if dirty) and flush the block device.
    pub fn flush(&mut self) -> Result<(), FsError> {
        if self.dirty {
            let superblock = self.encode_superblock();
            self.device
                .write_block(0, &superblock)
                .map_err(FsError::Device)?;
            self.device.flush().map_err(FsError::Device)?;
            self.dirty = false;
            Ok(())
        } else {
            self.device.flush().map_err(FsError::Device)
        }
    }

    /// Total number of blocks on the underlying device.
    pub fn total_blocks(&self) -> u32 {
        self.total_blocks
    }

    /// Number of currently unallocated data blocks (superblock excluded).
    pub fn free_blocks(&self) -> u32 {
        self.free_blocks
    }

    /// Number of live files.
    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| e.used).count()
    }

    /// Whether metadata has changes not yet written by [`Self::flush`].
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn find_index(&self, path: &str) -> Result<usize, FsError> {
        validate_file_path(path)?;
        let bytes = path.as_bytes();
        self.entries
            .iter()
            .position(|e| e.used && &e.path[..e.path_len as usize] == bytes)
            .ok_or(FsError::NotFound)
    }

    fn verify_entry(&mut self, entry: &FileEntry) -> Result<(), FsError> {
        let crc = self.compute_crc(entry.data_start, entry.block_count, entry.size)?;
        if crc != entry.data_crc {
            return Err(FsError::CorruptData);
        }
        Ok(())
    }

    fn compute_crc(&mut self, start: u32, block_count: u32, size: u32) -> Result<u32, FsError> {
        let mut crc = !0u32;
        let mut remaining = size as usize;
        let mut block = [0u8; BLOCK_SIZE];
        for j in 0..block_count {
            if remaining == 0 {
                return Err(FsError::CorruptFileTable);
            }
            let index = start.checked_add(j).ok_or(FsError::CorruptFileTable)?;
            self.device
                .read_block(index, &mut block)
                .map_err(FsError::Device)?;
            let take = remaining.min(BLOCK_SIZE);
            crc = crc_update(crc, &block[..take]);
            remaining -= take;
        }
        if remaining != 0 {
            return Err(FsError::CorruptFileTable);
        }
        Ok(!crc)
    }

    fn encode_superblock(&self) -> [u8; BLOCK_SIZE] {
        let mut block = [0u8; BLOCK_SIZE];
        block[0..8].copy_from_slice(&MAGIC);
        put_u32(&mut block, 8, VERSION);
        put_u32(&mut block, 12, BLOCK_SIZE as u32);
        put_u32(&mut block, 16, self.total_blocks);
        put_u32(&mut block, 20, MAX_FILES as u32);
        put_u32(&mut block, 24, ENTRY_SIZE as u32);
        put_u32(&mut block, 28, self.file_count() as u32);
        put_u32(&mut block, 32, self.free_blocks);
        put_u32(&mut block, 36, 0);
        for (i, entry) in self.entries.iter().enumerate() {
            let base = TABLE_OFFSET + i * ENTRY_SIZE;
            let raw = &mut block[base..base + ENTRY_SIZE];
            if !entry.used {
                continue;
            }
            put_u32(raw, 0, 1);
            put_u32(raw, 4, entry.path_len as u32);
            put_u32(raw, 8, entry.size);
            put_u32(raw, 12, entry.block_count);
            put_u32(raw, 16, entry.data_start);
            put_u32(raw, 20, entry.data_crc);
            raw[32..32 + MAX_PATH].copy_from_slice(&entry.path);
        }
        let crc = crc32(&block[..CRC_OFFSET]);
        put_u32(&mut block, CRC_OFFSET, crc);
        block
    }

    fn plan_place(
        &self,
        idx: usize,
        entry: &FileEntry,
        new_count: u32,
    ) -> Result<Placement, FsError> {
        let growth = new_count.saturating_sub(entry.block_count);
        if growth > self.free_blocks {
            return Err(FsError::NoSpace);
        }
        if new_count <= entry.block_count {
            return Ok(Placement::Keep);
        }
        if entry.block_count == 0 {
            return match self.find_free_run(new_count) {
                Some(start) => Ok(Placement::Move(start)),
                None => Err(FsError::NoSpace),
            };
        }
        if self.range_free_excluding(entry.data_start, new_count, Some(idx)) {
            return Ok(Placement::Keep);
        }
        match self.find_free_run(new_count) {
            Some(start) => Ok(Placement::Move(start)),
            None => Err(FsError::NoSpace),
        }
    }

    fn range_free_excluding(&self, start: u32, count: u32, exclude_idx: Option<usize>) -> bool {
        if count == 0 {
            return true;
        }
        let end = match start.checked_add(count) {
            Some(end) => end,
            None => return false,
        };
        if start < 1 || end > self.total_blocks {
            return false;
        }
        for (i, entry) in self.entries.iter().enumerate() {
            if !entry.used || entry.block_count == 0 || Some(i) == exclude_idx {
                continue;
            }
            let entry_end = entry.data_start + entry.block_count;
            if start < entry_end && entry.data_start < end {
                return false;
            }
        }
        true
    }

    fn find_free_run(&self, count: u32) -> Option<u32> {
        if count == 0 {
            return Some(0);
        }
        if count > self.free_blocks {
            return None;
        }
        let max_start = self.total_blocks.checked_sub(count)?;
        let mut start = 1u32;
        while start <= max_start {
            if self.range_free_excluding(start, count, None) {
                return Some(start);
            }
            start += 1;
        }
        None
    }
}

/// Validate a path for general filesystem grammar.
///
/// Rules: non-empty, at most [`MAX_PATH`] UTF-8 bytes, starts with `/`, no NUL
/// bytes, no empty components (`//`), no `.` or `..` components, and no
/// trailing slash except for root `/`. No normalization or slash deduplication
/// is performed.
pub fn validate_path(path: &str) -> Result<(), FsError> {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_PATH || bytes[0] != b'/' || bytes.contains(&0) {
        return Err(FsError::InvalidPath);
    }
    if bytes.len() == 1 {
        return Ok(());
    }
    let mut component_start = 1usize;
    let mut i = 1usize;
    while i <= bytes.len() {
        if i == bytes.len() || bytes[i] == b'/' {
            let component = &bytes[component_start..i];
            if component.is_empty() || component == b"." || component == b".." {
                return Err(FsError::InvalidPath);
            }
            component_start = i + 1;
        }
        i += 1;
    }
    Ok(())
}

/// Validate a path that must name a regular file (root `/` is rejected).
fn validate_file_path(path: &str) -> Result<(), FsError> {
    validate_path(path)?;
    if path.len() == 1 {
        return Err(FsError::InvalidPath);
    }
    Ok(())
}

fn blocks_for(size: u32) -> u32 {
    if size == 0 {
        0
    } else {
        (size as usize).div_ceil(BLOCK_SIZE) as u32
    }
}

fn put_u32(buf: &mut [u8], offset: usize, value: u32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn get_u32(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = crc32_table();

fn crc_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        let index = ((crc ^ byte as u32) & 0xFF) as usize;
        crc = CRC32_TABLE[index] ^ (crc >> 8);
    }
    crc
}

/// Standard IEEE CRC32 over `data`.
pub fn crc32(data: &[u8]) -> u32 {
    !crc_update(!0u32, data)
}

#[cfg(test)]
mod tests;
