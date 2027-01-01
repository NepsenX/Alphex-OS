#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

//! Deterministic fixed-capacity in-memory RAM filesystem model.
//!
//! This crate is a dependency-free, allocation-free foundation suitable for a
//! future kernel `open`/`close`/`read`/`write`/`stat` backend, including the
//! fd-based [`RamFs::stat_handle`] entry point. All storage lives inside one
//! [`RamFs`] value. See `README.md` for the full contract, path grammar, handle
//! semantics, and the self-defined native ABI v1 stat layout (which is not the
//! Linux `struct stat` layout).

use core::fmt;
use core::ops::BitOr;

/// Maximum number of live files.
pub const MAX_FILES: usize = 16;
/// Maximum path length in bytes, including the leading `/`.
pub const MAX_PATH: usize = 128;
/// Maximum size of one file in bytes.
pub const MAX_FILE_SIZE: usize = 4096;
/// Maximum number of live open handles.
pub const MAX_OPEN_HANDLES: usize = 16;
/// Length of the self-defined native ABI v1 stat record in bytes.
pub const ABI_STAT_LEN: usize = 32;
/// Alignment of the self-defined native ABI v1 stat record in bytes.
pub const ABI_STAT_ALIGN: usize = 8;
/// Version number written into the native ABI stat record.
pub const ABI_STAT_VERSION: u32 = 1;
/// ABI stat kind value for a regular file.
pub const ABI_KIND_FILE: u32 = 1;
/// ABI stat kind value for a directory.
pub const ABI_KIND_DIRECTORY: u32 = 2;

const HANDLE_INDEX_MASK: u64 = 0xFF;
const HANDLE_GENERATION_SHIFT: u32 = 8;

const _: () = assert!(MAX_OPEN_HANDLES <= 256);
const _: () = assert!(MAX_FILE_SIZE <= u32::MAX as usize);
const _: () = assert!(ABI_STAT_LEN == 32);
const _: () = assert!(ABI_STAT_ALIGN == 8);

/// Errors returned by filesystem operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsError {
    /// Path is empty, relative, over `MAX_PATH`, or violates the strict grammar.
    InvalidPath,
    /// No file or directory exists at the path.
    NotFound,
    /// A file or directory already exists at the path.
    AlreadyExists,
    /// File table or handle table is full.
    NoSpace,
    /// Operation would exceed `MAX_FILE_SIZE`.
    TooLarge,
    /// Offset is outside the permitted range for the operation.
    InvalidOffset,
    /// Handle is unknown, closed, stale, or forged.
    BadHandle,
    /// Operation requires a regular file but the path is root or a directory.
    NotAFile,
    /// A path component is an existing regular file, not a directory.
    NotADirectory,
    /// Handle flags do not permit the requested read or write.
    PermissionDenied,
    /// Open flags are empty or internally inconsistent.
    InvalidFlags,
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPath => "invalid path",
            Self::NotFound => "not found",
            Self::AlreadyExists => "already exists",
            Self::NoSpace => "no space left",
            Self::TooLarge => "file too large",
            Self::InvalidOffset => "invalid offset",
            Self::BadHandle => "bad handle",
            Self::NotAFile => "not a regular file",
            Self::NotADirectory => "not a directory",
            Self::PermissionDenied => "permission denied",
            Self::InvalidFlags => "invalid open flags",
        })
    }
}

impl core::error::Error for FsError {}

/// Kind of a filesystem entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FileKind {
    /// Regular file.
    File = 1,
    /// Directory (root or an implicit directory derived from file paths).
    Directory = 2,
}

/// Metadata for a file or directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileStat {
    /// Size in bytes; always 0 for directories.
    pub size: u32,
    /// Entry kind.
    pub kind: FileKind,
}

impl FileStat {
    /// Encodes this stat into the self-defined 32-byte native ABI v1 record.
    ///
    /// Layout (all integers little-endian, 8-byte-natural alignment):
    /// - `0x00..0x04`: `version` (`u32`, always [`ABI_STAT_VERSION`] = 1)
    /// - `0x04..0x08`: `kind` (`u32`: [`ABI_KIND_FILE`] = 1,
    ///   [`ABI_KIND_DIRECTORY`] = 2)
    /// - `0x08..0x10`: `size_bytes` (`u64`, zero-extended from [`Self::size`])
    /// - `0x10..0x18`: `reserved0` (`u64`, always 0)
    /// - `0x18..0x20`: `reserved1` (`u64`, always 0)
    ///
    /// This is an Alphex-specific record. It is **not** a Linux `struct stat`
    /// layout and is not compatible with Linux `stat`/`statx` records. The
    /// returned array has byte alignment; callers needing aligned storage must
    /// copy it into an 8-byte-aligned 32-byte buffer.
    pub fn encode_abi(&self) -> [u8; ABI_STAT_LEN] {
        let mut out = [0u8; ABI_STAT_LEN];
        out[0..4].copy_from_slice(&ABI_STAT_VERSION.to_le_bytes());
        let kind = match self.kind {
            FileKind::File => ABI_KIND_FILE,
            FileKind::Directory => ABI_KIND_DIRECTORY,
        };
        out[4..8].copy_from_slice(&kind.to_le_bytes());
        out[8..16].copy_from_slice(&u64::from(self.size).to_le_bytes());
        // Reserved ranges 0x10..0x20 stay zero.
        out
    }
}

/// One entry yielded by [`RamFs::iter`] / [`RamFs::list`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileEntry<'a> {
    /// Full validated path of the file.
    pub path: &'a str,
    /// Metadata for the file.
    pub stat: FileStat,
}

/// Flags passed to [`RamFs::open`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpenFlags(u8);

impl OpenFlags {
    /// No flags. Rejected by `open` because at least `READ` or `WRITE` is needed.
    pub const NONE: Self = Self(0);
    /// Read access.
    pub const READ: Self = Self(1 << 0);
    /// Write access.
    pub const WRITE: Self = Self(1 << 1);
    /// Create the file if it does not already exist.
    pub const CREATE: Self = Self(1 << 2);
    /// Truncate the file to zero bytes on open; requires `WRITE`.
    pub const TRUNCATE: Self = Self(1 << 3);
    /// Writes always target EOF; requires `WRITE`.
    pub const APPEND: Self = Self(1 << 4);

    const ALL: u8 = 0x1F;

    /// Returns the raw flag bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Builds flags from raw bits, rejecting unknown bits.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::ALL != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    /// Returns whether every bit set in `other` is also set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns the union of two flag sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOr for OpenFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// Opaque handle token returned by [`RamFs::open`].
///
/// The low 8 bits encode the handle-slot index and the upper bits encode a
/// generation counter so that closed or invalidated handles fail closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handle(u64);

impl Handle {
    /// Returns the raw token suitable for storing in an external fd table.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Reconstructs a token from raw bits. Only tokens returned by `open` are
    /// valid; any other value is rejected as `BadHandle` when used.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

#[derive(Clone, Copy)]
struct FileSlot {
    used: bool,
    generation: u64,
    path_len: usize,
    len: usize,
    path: [u8; MAX_PATH],
    data: [u8; MAX_FILE_SIZE],
}

impl FileSlot {
    const EMPTY: Self = Self {
        used: false,
        generation: 0,
        path_len: 0,
        len: 0,
        path: [0u8; MAX_PATH],
        data: [0u8; MAX_FILE_SIZE],
    };
}

#[derive(Clone, Copy)]
struct HandleSlot {
    used: bool,
    file_slot: usize,
    file_generation: u64,
    flags: OpenFlags,
    cursor: usize,
    generation: u64,
}

impl HandleSlot {
    const EMPTY: Self = Self {
        used: false,
        file_slot: 0,
        file_generation: 0,
        flags: OpenFlags::NONE,
        cursor: 0,
        generation: 0,
    };
}

/// Fixed-capacity in-memory filesystem.
///
/// Contains all file bytes, paths, and open-handle state inline. It performs no
/// allocation and is deterministic; it is not synchronized for concurrent use.
pub struct RamFs {
    files: [FileSlot; MAX_FILES],
    handles: [HandleSlot; MAX_OPEN_HANDLES],
}

impl RamFs {
    /// Creates an empty filesystem containing only the root directory.
    pub const fn new() -> Self {
        Self {
            files: [const { FileSlot::EMPTY }; MAX_FILES],
            handles: [const { HandleSlot::EMPTY }; MAX_OPEN_HANDLES],
        }
    }

    /// Number of live files.
    pub fn file_count(&self) -> usize {
        self.files.iter().filter(|slot| slot.used).count()
    }

    /// Number of live open handles.
    pub fn open_handle_count(&self) -> usize {
        self.handles.iter().filter(|slot| slot.used).count()
    }

    /// Creates a new empty regular file at `path`.
    ///
    /// Fails with `AlreadyExists` if a file or implicit directory already uses
    /// the path, with `NotADirectory` if an ancestor component is a file, and
    /// with `NoSpace` when all file slots are occupied.
    pub fn create(&mut self, path: &str) -> Result<(), FsError> {
        validate_path(path)?;
        self.create_file_slot(path).map(|_| ())
    }

    /// Writes `data` into an existing file at `offset`, returning bytes written.
    ///
    /// Does not create on write. Gaps beyond EOF are zero-filled. A zero-length
    /// write is a no-op after validating the path, file existence, and offset.
    pub fn write(&mut self, path: &str, data: &[u8], offset: usize) -> Result<usize, FsError> {
        validate_path(path)?;
        if path == "/" {
            return Err(FsError::NotAFile);
        }
        let idx = match self.find_file(path) {
            Some(idx) => idx,
            None => return Err(self.missing_error(path)),
        };
        self.write_file_at(idx, offset, data)
    }

    /// Reads up to `out.len()` bytes from an existing file at `offset`.
    ///
    /// Returns the number of bytes copied. `offset == size` returns `Ok(0)`;
    /// `offset > size` returns `InvalidOffset`.
    pub fn read(&self, path: &str, offset: usize, out: &mut [u8]) -> Result<usize, FsError> {
        validate_path(path)?;
        if path == "/" {
            return Err(FsError::NotAFile);
        }
        let idx = match self.find_file(path) {
            Some(idx) => idx,
            None => return Err(self.missing_error(path)),
        };
        let slot = &self.files[idx];
        if offset > slot.len {
            return Err(FsError::InvalidOffset);
        }
        let available = slot.len - offset;
        let n = core::cmp::min(out.len(), available);
        out[..n].copy_from_slice(&slot.data[offset..offset + n]);
        Ok(n)
    }

    /// Resizes an existing regular file to exactly `len` bytes.
    ///
    /// Growing zero-fills and shrinking zeroes discarded bytes. `len` above
    /// `MAX_FILE_SIZE` returns `TooLarge`.
    pub fn truncate(&mut self, path: &str, len: usize) -> Result<(), FsError> {
        validate_path(path)?;
        if path == "/" {
            return Err(FsError::NotAFile);
        }
        let idx = match self.find_file(path) {
            Some(idx) => idx,
            None => return Err(self.missing_error(path)),
        };
        if len > MAX_FILE_SIZE {
            return Err(FsError::TooLarge);
        }
        self.truncate_file_slot(idx, len);
        Ok(())
    }

    /// Removes a regular file and invalidates all handles that refer to it.
    ///
    /// Root and implicit directories return `NotAFile`. Removing the last file
    /// under an implicit directory also removes that directory from existence.
    pub fn remove(&mut self, path: &str) -> Result<(), FsError> {
        validate_path(path)?;
        if path == "/" {
            return Err(FsError::NotAFile);
        }
        let idx = match self.find_file(path) {
            Some(idx) => idx,
            None => return Err(self.missing_error(path)),
        };
        self.invalidate_handles_for_file(idx);

        let slot = &mut self.files[idx];
        let old_len = slot.len;
        let old_path_len = slot.path_len;
        slot.used = false;
        slot.generation = slot.generation.wrapping_add(1);
        slot.len = 0;
        slot.path_len = 0;
        slot.data[..old_len].fill(0);
        slot.path[..old_path_len].fill(0);
        Ok(())
    }

    /// Returns whether `path` names root, a file, or an implicit directory.
    ///
    /// Invalid paths return `false`; this method never panics.
    pub fn exists(&self, path: &str) -> bool {
        if validate_path(path).is_err() {
            return false;
        }
        if path == "/" {
            return true;
        }
        self.find_file(path).is_some() || self.is_implicit_dir(path)
    }

    /// Returns metadata for `path`.
    ///
    /// Root and implicit directories report `FileKind::Directory` with size 0.
    /// A path under an existing file returns `NotADirectory`.
    pub fn stat(&self, path: &str) -> Result<FileStat, FsError> {
        validate_path(path)?;
        if path == "/" {
            return Ok(FileStat {
                size: 0,
                kind: FileKind::Directory,
            });
        }
        if let Some(idx) = self.find_file(path) {
            return Ok(self.file_slot_stat(idx));
        }
        if self.is_implicit_dir(path) {
            return Ok(FileStat {
                size: 0,
                kind: FileKind::Directory,
            });
        }
        Err(self.missing_error(path))
    }

    /// Iterates live files in slot order (creation order with reused slots
    /// appearing at the reused slot's position).
    pub fn iter(&self) -> FileIter<'_> {
        FileIter {
            fs: self,
            next: 0,
        }
    }

    /// Alias for [`Self::iter`].
    pub fn list(&self) -> FileIter<'_> {
        self.iter()
    }

    /// Opens a file handle according to `flags`.
    ///
    /// `CREATE` creates a missing file; it does not truncate or fail when the
    /// file exists. `TRUNCATE` and `APPEND` require `WRITE`. At least `READ` or
    /// `WRITE` is required. Any error leaves filesystem and handle state
    /// unchanged.
    pub fn open(&mut self, path: &str, flags: OpenFlags) -> Result<Handle, FsError> {
        validate_path(path)?;
        if path == "/" {
            return Err(FsError::NotAFile);
        }
        let readable = flags.contains(OpenFlags::READ);
        let writable = flags.contains(OpenFlags::WRITE);
        if !readable && !writable {
            return Err(FsError::InvalidFlags);
        }
        if (flags.contains(OpenFlags::TRUNCATE) || flags.contains(OpenFlags::APPEND)) && !writable {
            return Err(FsError::InvalidFlags);
        }

        let (fidx, hidx) = match self.find_file(path) {
            Some(idx) => {
                let hidx = self.free_handle_slot().ok_or(FsError::NoSpace)?;
                (idx, hidx)
            }
            None => {
                if self.is_implicit_dir(path) {
                    return Err(FsError::NotAFile);
                }
                if self.has_file_ancestor(path) {
                    return Err(FsError::NotADirectory);
                }
                if !flags.contains(OpenFlags::CREATE) {
                    return Err(FsError::NotFound);
                }
                let hidx = self.free_handle_slot().ok_or(FsError::NoSpace)?;
                let idx = self.create_file_slot(path)?;
                (idx, hidx)
            }
        };

        if flags.contains(OpenFlags::TRUNCATE) {
            self.truncate_file_slot(fidx, 0);
        }

        let file_generation = self.files[fidx].generation;
        let slot = &mut self.handles[hidx];
        slot.used = true;
        slot.file_slot = fidx;
        slot.file_generation = file_generation;
        slot.flags = flags;
        slot.cursor = 0;
        let raw = (slot.generation << HANDLE_GENERATION_SHIFT) | (hidx as u64);
        Ok(Handle(raw))
    }

    /// Reads from a handle's current cursor and advances the cursor.
    ///
    /// Returns `Ok(0)` when the cursor is at or beyond EOF. A handle without
    /// `READ` returns `PermissionDenied`; an invalid handle returns `BadHandle`.
    pub fn read_handle(&mut self, handle: Handle, out: &mut [u8]) -> Result<usize, FsError> {
        let (hidx, fidx) = self.resolve_handle(handle)?;
        if !self.handles[hidx].flags.contains(OpenFlags::READ) {
            return Err(FsError::PermissionDenied);
        }
        let cursor = self.handles[hidx].cursor;
        let slot = &self.files[fidx];
        if cursor >= slot.len {
            return Ok(0);
        }
        let available = slot.len - cursor;
        let n = core::cmp::min(out.len(), available);
        out[..n].copy_from_slice(&slot.data[cursor..cursor + n]);
        self.handles[hidx].cursor = cursor + n;
        Ok(n)
    }

    /// Writes `data` at a handle's cursor (or at EOF when `APPEND` is set) and
    /// advances the cursor when at least one byte is written.
    ///
    /// Returns bytes written. Gaps are zero-filled. A handle without `WRITE`
    /// returns `PermissionDenied`; an invalid handle returns `BadHandle`.
    pub fn write_handle(&mut self, handle: Handle, data: &[u8]) -> Result<usize, FsError> {
        let (hidx, fidx) = self.resolve_handle(handle)?;
        let flags = self.handles[hidx].flags;
        if !flags.contains(OpenFlags::WRITE) {
            return Err(FsError::PermissionDenied);
        }
        let start = if flags.contains(OpenFlags::APPEND) {
            self.files[fidx].len
        } else {
            self.handles[hidx].cursor
        };
        let written = self.write_file_at(fidx, start, data)?;
        if written > 0 {
            self.handles[hidx].cursor = start + written;
        }
        Ok(written)
    }

    /// Moves a handle's cursor to `offset` in bytes.
    ///
    /// Offsets above `MAX_FILE_SIZE` return `InvalidOffset`. Seeking past the
    /// current EOF is allowed up to that limit; subsequent writes zero-fill the
    /// gap and reads return `Ok(0)` until the file grows.
    pub fn seek_handle(&mut self, handle: Handle, offset: usize) -> Result<usize, FsError> {
        let (hidx, _) = self.resolve_handle(handle)?;
        if offset > MAX_FILE_SIZE {
            return Err(FsError::InvalidOffset);
        }
        self.handles[hidx].cursor = offset;
        Ok(offset)
    }

    /// Closes a handle, making the token stale. Closing does not remove the file.
    pub fn close_handle(&mut self, handle: Handle) -> Result<(), FsError> {
        let hidx = self.handle_slot_index(handle)?;
        self.invalidate_handle_slot(hidx);
        Ok(())
    }

    /// Returns metadata for the open file referenced by `handle`.
    ///
    /// The handle is validated with the same generation, used-slot, and
    /// file-generation checks as [`Self::read_handle`], [`Self::write_handle`],
    /// and [`Self::seek_handle`]. The cursor is not modified and no read/write
    /// flag is required: any live handle may be stat'ed. Closed, stale, or
    /// forged tokens return `BadHandle` without mutating filesystem state.
    ///
    /// Because file slots only store regular files (directories are implicit
    /// and cannot be opened), a successful result always reports
    /// `FileKind::File` with the current file size.
    pub fn stat_handle(&self, handle: Handle) -> Result<FileStat, FsError> {
        let (_, fidx) = self.resolve_handle(handle)?;
        Ok(self.file_slot_stat(fidx))
    }

    fn file_slot_stat(&self, idx: usize) -> FileStat {
        let slot = &self.files[idx];
        FileStat {
            size: slot.len as u32,
            kind: FileKind::File,
        }
    }

    fn find_file(&self, path: &str) -> Option<usize> {
        self.find_file_bytes(path.as_bytes())
    }

    fn find_file_bytes(&self, path: &[u8]) -> Option<usize> {
        for (idx, slot) in self.files.iter().enumerate() {
            if slot.used && &slot.path[..slot.path_len] == path {
                return Some(idx);
            }
        }
        None
    }

    fn free_file_slot(&self) -> Option<usize> {
        self.files.iter().position(|slot| !slot.used)
    }

    fn free_handle_slot(&self) -> Option<usize> {
        self.handles.iter().position(|slot| !slot.used)
    }

    fn is_implicit_dir(&self, path: &str) -> bool {
        let bytes = path.as_bytes();
        if path == "/" || bytes.is_empty() {
            return false;
        }
        for slot in &self.files {
            if slot.used
                && slot.path_len > bytes.len() + 1
                && &slot.path[..bytes.len()] == bytes
                && slot.path[bytes.len()] == b'/'
            {
                return true;
            }
        }
        false
    }

    fn has_file_ancestor(&self, path: &str) -> bool {
        let bytes = path.as_bytes();
        let mut i = 1usize;
        while i < bytes.len() {
            if bytes[i] == b'/' && self.find_file_bytes(&bytes[..i]).is_some() {
                return true;
            }
            i += 1;
        }
        false
    }

    fn missing_error(&self, path: &str) -> FsError {
        if self.is_implicit_dir(path) {
            FsError::NotAFile
        } else if self.has_file_ancestor(path) {
            FsError::NotADirectory
        } else {
            FsError::NotFound
        }
    }

    /// Creates and returns a slot index. Caller must validate `path` first.
    fn create_file_slot(&mut self, path: &str) -> Result<usize, FsError> {
        if path == "/" {
            return Err(FsError::AlreadyExists);
        }
        if self.find_file(path).is_some() || self.is_implicit_dir(path) {
            return Err(FsError::AlreadyExists);
        }
        if self.has_file_ancestor(path) {
            return Err(FsError::NotADirectory);
        }
        let idx = self.free_file_slot().ok_or(FsError::NoSpace)?;
        let slot = &mut self.files[idx];
        slot.used = true;
        slot.generation = slot.generation.wrapping_add(1);
        slot.path_len = path.len();
        slot.len = 0;
        slot.path.fill(0);
        slot.path[..path.len()].copy_from_slice(path.as_bytes());
        slot.data.fill(0);
        Ok(idx)
    }

    fn write_file_at(&mut self, idx: usize, offset: usize, data: &[u8]) -> Result<usize, FsError> {
        if offset > MAX_FILE_SIZE {
            return Err(FsError::InvalidOffset);
        }
        if data.is_empty() {
            return Ok(0);
        }
        let end = offset.checked_add(data.len()).ok_or(FsError::TooLarge)?;
        if end > MAX_FILE_SIZE {
            return Err(FsError::TooLarge);
        }
        let slot = &mut self.files[idx];
        if offset > slot.len {
            slot.data[slot.len..offset].fill(0);
        }
        slot.data[offset..end].copy_from_slice(data);
        if end > slot.len {
            slot.len = end;
        }
        Ok(data.len())
    }

    fn truncate_file_slot(&mut self, idx: usize, len: usize) {
        let slot = &mut self.files[idx];
        if len < slot.len {
            slot.data[len..slot.len].fill(0);
        } else if len > slot.len {
            slot.data[slot.len..len].fill(0);
        }
        slot.len = len;
    }

    fn invalidate_handles_for_file(&mut self, file_idx: usize) {
        for hidx in 0..MAX_OPEN_HANDLES {
            let matches = self.handles[hidx].used && self.handles[hidx].file_slot == file_idx;
            if matches {
                self.invalidate_handle_slot(hidx);
            }
        }
    }

    fn invalidate_handle_slot(&mut self, hidx: usize) {
        let slot = &mut self.handles[hidx];
        slot.used = false;
        slot.file_slot = 0;
        slot.file_generation = 0;
        slot.flags = OpenFlags::NONE;
        slot.cursor = 0;
        slot.generation = slot.generation.wrapping_add(1);
    }

    fn handle_slot_index(&self, handle: Handle) -> Result<usize, FsError> {
        let raw = handle.raw();
        let idx = (raw & HANDLE_INDEX_MASK) as usize;
        let generation = raw >> HANDLE_GENERATION_SHIFT;
        let slot = self.handles.get(idx).ok_or(FsError::BadHandle)?;
        if !slot.used || slot.generation != generation {
            return Err(FsError::BadHandle);
        }
        Ok(idx)
    }

    fn resolve_handle(&self, handle: Handle) -> Result<(usize, usize), FsError> {
        let hidx = self.handle_slot_index(handle)?;
        let h = &self.handles[hidx];
        let fidx = h.file_slot;
        let file = self.files.get(fidx).ok_or(FsError::BadHandle)?;
        if !file.used || file.generation != h.file_generation {
            return Err(FsError::BadHandle);
        }
        Ok((hidx, fidx))
    }
}

impl Default for RamFs {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for RamFs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RamFs")
            .field("files", &self.file_count())
            .field("open_handles", &self.open_handle_count())
            .finish()
    }
}

/// Validates a strict absolute Alphex RAM filesystem path.
///
/// Rules: non-empty, at most `MAX_PATH` UTF-8 bytes, starts with `/`, no NUL
/// bytes, no empty components (`//`), no `.` or `..` components, and no trailing
/// slash except for root `/`. No normalization or slash deduplication is done.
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

/// Iterator over live files in slot order.
pub struct FileIter<'a> {
    fs: &'a RamFs,
    next: usize,
}

impl<'a> Iterator for FileIter<'a> {
    type Item = FileEntry<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        while self.next < MAX_FILES {
            let idx = self.next;
            self.next += 1;
            let slot = &self.fs.files[idx];
            if slot.used {
                let path = core::str::from_utf8(&slot.path[..slot.path_len]).ok()?;
                return Some(FileEntry {
                    path,
                    stat: self.fs.file_slot_stat(idx),
                });
            }
        }
        None
    }
}

impl core::iter::FusedIterator for FileIter<'_> {}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(fs: &RamFs, path: &str) -> Vec<u8> {
        let stat = fs.stat(path).expect("read_all stat");
        let mut buf = vec![0u8; stat.size as usize + 8];
        let n = fs.read(path, 0, &mut buf).expect("read_all read");
        buf.truncate(n);
        buf
    }

    #[test]
    fn new_fs_is_empty_and_root_is_a_directory() {
        let mut fs = RamFs::new();
        assert_eq!(fs.file_count(), 0);
        assert_eq!(fs.open_handle_count(), 0);
        assert!(fs.exists("/"));
        assert!(!fs.exists("/missing"));
        assert_eq!(
            fs.stat("/"),
            Ok(FileStat {
                size: 0,
                kind: FileKind::Directory
            })
        );
        assert_eq!(fs.iter().count(), 0);
        assert_eq!(fs.list().count(), 0);

        assert_eq!(fs.create("/"), Err(FsError::AlreadyExists));
        assert_eq!(fs.remove("/"), Err(FsError::NotAFile));
        assert_eq!(fs.truncate("/", 0), Err(FsError::NotAFile));
        let mut buf = [0u8; 4];
        assert_eq!(fs.read("/", 0, &mut buf), Err(FsError::NotAFile));
        assert_eq!(fs.write("/", b"x", 0), Err(FsError::NotAFile));
        assert_eq!(fs.open("/", OpenFlags::READ), Err(FsError::NotAFile));
    }

    #[test]
    fn path_validation_is_strict() {
        assert_eq!(validate_path("/"), Ok(()));
        assert_eq!(validate_path("/a"), Ok(()));
        assert_eq!(validate_path("/a/b"), Ok(()));
        assert_eq!(validate_path("/héllo/世界.txt"), Ok(()));

        let bad_paths = [
            "",
            "a",
            "a/b",
            "/a/",
            "//",
            "//a",
            "/a//b",
            "/.",
            "/..",
            "/./a",
            "/../a",
            "/a/.",
            "/a/..",
            "/a/./b",
            "/a/../b",
            "/a\0b",
            "/\0",
            "/a\\b/",
        ];
        for bad in bad_paths {
            assert_eq!(validate_path(bad), Err(FsError::InvalidPath), "{bad:?}");
            assert!(!RamFs::new().exists(bad), "{bad:?}");
            assert_eq!(RamFs::new().create(bad), Err(FsError::InvalidPath), "{bad:?}");
        }
    }

    #[test]
    fn path_limit_is_measured_in_utf8_bytes() {
        let mut fs = RamFs::new();
        let exact = format!("/{}", "a".repeat(MAX_PATH - 1));
        assert_eq!(exact.len(), MAX_PATH);
        assert_eq!(validate_path(&exact), Ok(()));
        assert_eq!(fs.create(&exact), Ok(()));
        assert!(fs.exists(&exact));

        let too_long = format!("/{}", "a".repeat(MAX_PATH));
        assert_eq!(too_long.len(), MAX_PATH + 1);
        assert_eq!(validate_path(&too_long), Err(FsError::InvalidPath));
        assert_eq!(fs.create(&too_long), Err(FsError::InvalidPath));

        // "é" is two UTF-8 bytes: 1 + 63 * 2 = 127 bytes, but 1 + 64 * 2 = 129.
        let utf8_ok = format!("/{}", "é".repeat(63));
        assert_eq!(utf8_ok.len(), 127);
        assert_eq!(validate_path(&utf8_ok), Ok(()));
        assert_eq!(fs.create(&utf8_ok), Ok(()));

        let utf8_bad = format!("/{}", "é".repeat(64));
        assert_eq!(utf8_bad.len(), 129);
        assert_eq!(validate_path(&utf8_bad), Err(FsError::InvalidPath));
        assert_eq!(fs.create(&utf8_bad), Err(FsError::InvalidPath));
    }

    #[test]
    fn create_is_strict_and_rejects_duplicates() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/a"), Ok(()));
        assert_eq!(fs.file_count(), 1);
        assert!(fs.exists("/a"));
        assert_eq!(
            fs.stat("/a"),
            Ok(FileStat {
                size: 0,
                kind: FileKind::File
            })
        );
        assert_eq!(fs.create("/a"), Err(FsError::AlreadyExists));
        assert_eq!(fs.create("/b"), Ok(()));
        assert_eq!(fs.file_count(), 2);
        assert_eq!(fs.create("relative"), Err(FsError::InvalidPath));
        assert_eq!(fs.file_count(), 2);
    }

    #[test]
    fn empty_file_read_writes_and_empty_buffers() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/empty"), Ok(()));
        let mut buf = [0xAAu8; 8];
        assert_eq!(fs.read("/empty", 0, &mut buf), Ok(0));
        assert_eq!(fs.read("/empty", 1, &mut buf), Err(FsError::InvalidOffset));
        assert_eq!(fs.write("/empty", b"", 0), Ok(0));
        assert_eq!(fs.write("/empty", b"", MAX_FILE_SIZE), Ok(0));
        assert_eq!(
            fs.write("/empty", b"", MAX_FILE_SIZE + 1),
            Err(FsError::InvalidOffset)
        );
        assert_eq!(fs.stat("/empty"), Ok(FileStat {
            size: 0,
            kind: FileKind::File
        }));
        let mut empty = [];
        assert_eq!(fs.read("/empty", 0, &mut empty), Ok(0));
    }

    #[test]
    fn write_read_roundtrip_and_partial_offsets() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"hello world", 0), Ok(11));
        assert_eq!(fs.stat("/f").unwrap().size, 11);

        let mut buf = [0u8; 16];
        assert_eq!(fs.read("/f", 0, &mut buf), Ok(11));
        assert_eq!(&buf[..11], b"hello world");

        let mut small = [0u8; 4];
        assert_eq!(fs.read("/f", 6, &mut small), Ok(4));
        assert_eq!(&small, b"worl");

        let mut one = [0u8; 1];
        assert_eq!(fs.read("/f", 11, &mut one), Ok(0));
        assert_eq!(fs.read("/f", 12, &mut one), Err(FsError::InvalidOffset));
        let mut empty = [];
        assert_eq!(fs.read("/f", 11, &mut empty), Ok(0));
        assert_eq!(fs.read("/f", 12, &mut empty), Err(FsError::InvalidOffset));
    }

    #[test]
    fn overwrite_in_place_and_zero_fill_gap() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"abc", 0), Ok(3));
        assert_eq!(fs.write("/f", b"Z", 1), Ok(1));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"aZc");
        assert_eq!(fs.stat("/f").unwrap().size, 3);

        assert_eq!(fs.write("/f", b"XY", 5), Ok(2));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"aZc\0\0XY");
        assert_eq!(fs.stat("/f").unwrap().size, 7);

        // Overwriting in the middle never truncates trailing bytes.
        assert_eq!(fs.write("/f", b"Q", 2), Ok(1));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"aZQ\0\0XY");
        assert_eq!(fs.stat("/f").unwrap().size, 7);
    }

    #[test]
    fn empty_write_never_fills_a_gap_or_extends() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"", 10), Ok(0));
        assert_eq!(fs.stat("/f").unwrap().size, 0);
        assert_eq!(fs.write("/f", b"abc", 0), Ok(3));
        assert_eq!(fs.write("/f", b"", 20), Ok(0));
        assert_eq!(fs.stat("/f").unwrap().size, 3);
        assert_eq!(read_all(&fs, "/f").as_slice(), b"abc");
    }

    #[test]
    fn path_write_never_creates_on_write() {
        let mut fs = RamFs::new();
        assert_eq!(fs.write("/missing", b"x", 0), Err(FsError::NotFound));
        assert_eq!(fs.file_count(), 0);
        assert!(!fs.exists("/missing"));

        assert_eq!(fs.create("/dir/file"), Ok(()));
        let mut buf = [0u8; 1];
        assert_eq!(fs.write("/dir", b"x", 0), Err(FsError::NotAFile));
        assert_eq!(fs.read("/dir", 0, &mut buf), Err(FsError::NotAFile));
        assert_eq!(fs.truncate("/dir", 0), Err(FsError::NotAFile));
        assert_eq!(fs.remove("/dir"), Err(FsError::NotAFile));
        assert_eq!(fs.write("/dir/missing", b"x", 0), Err(FsError::NotFound));
    }

    #[test]
    fn write_capacity_and_offset_limits_preserve_file() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        let fill = [0xABu8; MAX_FILE_SIZE];
        assert_eq!(fs.write("/f", &fill, 0), Ok(MAX_FILE_SIZE));
        assert_eq!(fs.stat("/f").unwrap().size as usize, MAX_FILE_SIZE);

        let extra = [0u8; MAX_FILE_SIZE + 1];
        assert_eq!(fs.write("/f", &extra, 0), Err(FsError::TooLarge));
        assert_eq!(fs.write("/f", b"x", MAX_FILE_SIZE), Err(FsError::TooLarge));
        assert_eq!(
            fs.write("/f", b"x", MAX_FILE_SIZE + 1),
            Err(FsError::InvalidOffset)
        );
        assert_eq!(fs.write("/f", b"x", usize::MAX), Err(FsError::InvalidOffset));
        assert_eq!(fs.write("/f", b"", usize::MAX), Err(FsError::InvalidOffset));
        assert_eq!(fs.stat("/f").unwrap().size as usize, MAX_FILE_SIZE);

        assert_eq!(fs.write("/f", b"x", MAX_FILE_SIZE - 1), Ok(1));
        let data = read_all(&fs, "/f");
        assert_eq!(data.len(), MAX_FILE_SIZE);
        assert!(data[..MAX_FILE_SIZE - 1].iter().all(|&b| b == 0xAB));
        assert_eq!(data[MAX_FILE_SIZE - 1], b'x');
    }

    #[test]
    fn read_huge_offset_errors_without_panic() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"data", 0), Ok(4));
        let mut buf = [0u8; 4];
        assert_eq!(fs.read("/f", usize::MAX, &mut buf), Err(FsError::InvalidOffset));
        assert_eq!(fs.stat("/f").unwrap().size, 4);
    }

    #[test]
    fn truncate_shrinks_zero_fills_and_grows() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"abcdef", 0), Ok(6));

        assert_eq!(fs.truncate("/f", 3), Ok(()));
        assert_eq!(fs.stat("/f").unwrap().size, 3);
        assert_eq!(read_all(&fs, "/f").as_slice(), b"abc");
        let mut one = [0u8; 1];
        assert_eq!(fs.read("/f", 3, &mut one), Ok(0));
        assert_eq!(fs.read("/f", 4, &mut one), Err(FsError::InvalidOffset));

        assert_eq!(fs.truncate("/f", 6), Ok(()));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"abc\0\0\0");

        assert_eq!(fs.truncate("/f", 0), Ok(()));
        assert!(read_all(&fs, "/f").is_empty());
        assert_eq!(fs.stat("/f").unwrap().size, 0);

        assert_eq!(fs.truncate("/f", 5), Ok(()));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"\0\0\0\0\0");
    }

    #[test]
    fn truncate_errors_leave_file_unchanged() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"ab", 0), Ok(2));
        assert_eq!(fs.truncate("/f", MAX_FILE_SIZE + 1), Err(FsError::TooLarge));
        assert_eq!(fs.truncate("/f", usize::MAX), Err(FsError::TooLarge));
        assert_eq!(fs.stat("/f").unwrap().size, 2);
        assert_eq!(read_all(&fs, "/f").as_slice(), b"ab");

        assert_eq!(fs.truncate("/missing", 0), Err(FsError::NotFound));
        assert_eq!(fs.truncate("/", 0), Err(FsError::NotAFile));
        let mut bad_buf = [0u8; 1];
        assert_eq!(fs.truncate("/missing/child", 0), Err(FsError::NotFound));
        assert_eq!(fs.read("/missing", 0, &mut bad_buf), Err(FsError::NotFound));
    }

    #[test]
    fn stat_encode_abi_is_native_v1_and_not_linux_stat() {
        assert_eq!(ABI_STAT_LEN, 32);
        assert_eq!(ABI_STAT_ALIGN, 8);
        assert_eq!(ABI_STAT_VERSION, 1);

        let file = FileStat {
            size: 0x0102_0304,
            kind: FileKind::File,
        };
        let bytes = file.encode_abi();
        assert_eq!(bytes.len(), 32);
        assert_eq!(&bytes[0..4], &[1, 0, 0, 0]);
        assert_eq!(&bytes[4..8], &[1, 0, 0, 0]);
        assert_eq!(&bytes[8..16], &[0x04, 0x03, 0x02, 0x01, 0, 0, 0, 0]);
        assert_eq!(&bytes[16..32], &[0u8; 16]);

        let dir = FileStat {
            size: 0,
            kind: FileKind::Directory,
        };
        let dir_bytes = dir.encode_abi();
        assert_eq!(&dir_bytes[0..4], &[1, 0, 0, 0]);
        assert_eq!(&dir_bytes[4..8], &[2, 0, 0, 0]);
        assert_eq!(&dir_bytes[8..32], &[0u8; 24]);

        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"abc", 0), Ok(3));
        let encoded = fs.stat("/f").unwrap().encode_abi();
        assert_eq!(&encoded[0..4], &1u32.to_le_bytes());
        assert_eq!(&encoded[4..8], &1u32.to_le_bytes());
        assert_eq!(&encoded[8..16], &3u64.to_le_bytes());
        assert_eq!(&encoded[16..32], &[0u8; 16]);
    }

    #[test]
    fn nested_paths_create_implicit_directories() {
        let mut fs = RamFs::new();
        assert!(!fs.exists("/a"));
        assert_eq!(fs.create("/a/b/c.txt"), Ok(()));
        assert_eq!(fs.file_count(), 1);

        assert_eq!(
            fs.stat("/a"),
            Ok(FileStat {
                size: 0,
                kind: FileKind::Directory
            })
        );
        assert_eq!(
            fs.stat("/a/b"),
            Ok(FileStat {
                size: 0,
                kind: FileKind::Directory
            })
        );
        assert_eq!(
            fs.stat("/a/b/c.txt"),
            Ok(FileStat {
                size: 0,
                kind: FileKind::File
            })
        );
        assert!(fs.exists("/a"));
        assert!(fs.exists("/a/b"));
        assert!(fs.exists("/a/b/c.txt"));
        assert!(!fs.exists("/a/b/c"));
        assert!(!fs.exists("/a/b/c.txt/x"));

        assert_eq!(fs.write("/a/b/c.txt", b"hi", 0), Ok(2));
        assert_eq!(read_all(&fs, "/a/b/c.txt").as_slice(), b"hi");
        assert_eq!(fs.stat("/a/b/c.txt").unwrap().size, 2);
        assert_eq!(fs.stat("/a").unwrap().size, 0);

        let listed: Vec<&str> = fs.iter().map(|e| e.path).collect();
        assert_eq!(listed, vec!["/a/b/c.txt"]);
        assert_eq!(fs.stat("/a/b/c.txt/child"), Err(FsError::NotADirectory));
        assert_eq!(fs.stat("/a/b/missing"), Err(FsError::NotFound));
    }

    #[test]
    fn file_and_directory_conflicts_are_rejected() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/a"), Ok(()));
        assert_eq!(fs.create("/a/b"), Err(FsError::NotADirectory));
        assert_eq!(
            fs.open("/a/b", OpenFlags::READ | OpenFlags::CREATE),
            Err(FsError::NotADirectory)
        );
        assert_eq!(fs.stat("/a/b"), Err(FsError::NotADirectory));
        assert_eq!(fs.write("/a/b", b"x", 0), Err(FsError::NotADirectory));
        let mut buf = [0u8; 1];
        assert_eq!(fs.read("/a/b", 0, &mut buf), Err(FsError::NotADirectory));
        assert_eq!(fs.remove("/a/b"), Err(FsError::NotADirectory));

        assert_eq!(fs.remove("/a"), Ok(()));
        assert_eq!(fs.create("/a/b"), Ok(()));
        assert_eq!(fs.create("/a"), Err(FsError::AlreadyExists));
        assert_eq!(fs.stat("/a").unwrap().kind, FileKind::Directory);
        assert_eq!(
            fs.open("/a", OpenFlags::READ | OpenFlags::CREATE),
            Err(FsError::NotAFile)
        );
        assert_eq!(fs.create("/a/b"), Err(FsError::AlreadyExists));
        assert_eq!(fs.remove("/a"), Err(FsError::NotAFile));

        assert_eq!(fs.remove("/a/b"), Ok(()));
        assert!(!fs.exists("/a"));
        assert_eq!(fs.stat("/a"), Err(FsError::NotFound));
        assert_eq!(fs.create("/a"), Ok(()));
        assert_eq!(fs.stat("/a").unwrap().kind, FileKind::File);
    }

    #[test]
    fn remove_clears_data_and_reused_slot_starts_empty() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/secret"), Ok(()));
        let payload = [0x5Au8; MAX_FILE_SIZE];
        assert_eq!(fs.write("/secret", &payload, 0), Ok(MAX_FILE_SIZE));
        assert_eq!(fs.remove("/secret"), Ok(()));
        assert_eq!(fs.file_count(), 0);
        assert!(!fs.exists("/secret"));
        assert_eq!(fs.remove("/secret"), Err(FsError::NotFound));
        let mut buf = [0u8; 1];
        assert_eq!(fs.read("/secret", 0, &mut buf), Err(FsError::NotFound));

        assert_eq!(fs.create("/fresh"), Ok(()));
        assert_eq!(fs.stat("/fresh").unwrap().size, 0);
        assert!(read_all(&fs, "/fresh").is_empty());
        let mut out = [0xEEu8; 16];
        assert_eq!(fs.read("/fresh", 0, &mut out), Ok(0));
        assert_eq!(out, [0xEEu8; 16]);
        assert_eq!(fs.write("/secret", b"x", 0), Err(FsError::NotFound));
    }

    #[test]
    fn max_files_capacity_reuse_and_slot_order_listing() {
        let mut fs = RamFs::new();
        for i in 0..MAX_FILES {
            let path = format!("/f{i}");
            assert_eq!(fs.create(&path), Ok(()));
            assert_eq!(fs.write(&path, &[i as u8], 0), Ok(1));
        }
        assert_eq!(fs.file_count(), MAX_FILES);
        assert_eq!(fs.create("/overflow"), Err(FsError::NoSpace));
        assert!(!fs.exists("/overflow"));
        assert_eq!(fs.file_count(), MAX_FILES);

        assert_eq!(fs.remove("/f5"), Ok(()));
        assert_eq!(fs.file_count(), MAX_FILES - 1);
        assert_eq!(fs.create("/reused"), Ok(()));
        assert_eq!(fs.file_count(), MAX_FILES);
        assert_eq!(fs.stat("/reused").unwrap().size, 0);
        assert!(read_all(&fs, "/reused").is_empty());
        assert_eq!(read_all(&fs, "/f6").as_slice(), &[6u8]);

        let listed: Vec<&str> = fs.list().map(|e| e.path).collect();
        let expected = vec![
            "/f0", "/f1", "/f2", "/f3", "/f4", "/reused", "/f6", "/f7", "/f8", "/f9", "/f10",
            "/f11", "/f12", "/f13", "/f14", "/f15",
        ];
        assert_eq!(listed, expected);
        assert!(fs.iter().all(|e| e.stat.kind == FileKind::File));
    }

    #[test]
    fn iter_reports_sizes_and_utf8_paths() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/z"), Ok(()));
        assert_eq!(fs.write("/z", b"123", 0), Ok(3));
        assert_eq!(fs.create("/héllo/世界.txt"), Ok(()));
        assert_eq!(fs.write("/héllo/世界.txt", b"xy", 0), Ok(2));

        let entries: Vec<FileEntry<'_>> = fs.iter().collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "/z");
        assert_eq!(
            entries[0].stat,
            FileStat {
                size: 3,
                kind: FileKind::File
            }
        );
        assert_eq!(entries[1].path, "/héllo/世界.txt");
        assert_eq!(
            entries[1].stat,
            FileStat {
                size: 2,
                kind: FileKind::File
            }
        );

        let listed: Vec<&str> = fs.list().map(|entry| entry.path).collect();
        assert_eq!(listed, vec!["/z", "/héllo/世界.txt"]);
        assert!(fs.list().all(|entry| entry.path != "/"));
    }

    #[test]
    fn missing_paths_report_classified_errors() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/plain"), Ok(()));
        assert_eq!(fs.create("/dir/file"), Ok(()));
        let mut buf = [0u8; 4];

        assert_eq!(fs.stat("/missing"), Err(FsError::NotFound));
        assert_eq!(fs.read("/missing", 0, &mut buf), Err(FsError::NotFound));
        assert_eq!(fs.remove("/missing"), Err(FsError::NotFound));
        assert_eq!(fs.truncate("/missing", 0), Err(FsError::NotFound));
        assert_eq!(fs.open("/missing", OpenFlags::READ), Err(FsError::NotFound));

        assert_eq!(fs.write("/plain/child", b"x", 0), Err(FsError::NotADirectory));
        assert_eq!(
            fs.read("/plain/child", 0, &mut buf),
            Err(FsError::NotADirectory)
        );
        assert_eq!(fs.stat("/plain/child"), Err(FsError::NotADirectory));
        assert_eq!(fs.truncate("/plain/child", 0), Err(FsError::NotADirectory));
        assert_eq!(fs.remove("/plain/child"), Err(FsError::NotADirectory));
        assert_eq!(
            fs.open("/plain/child", OpenFlags::READ | OpenFlags::CREATE),
            Err(FsError::NotADirectory)
        );
        assert!(!fs.exists("/plain/child"));

        assert_eq!(fs.write("/dir/missing", b"x", 0), Err(FsError::NotFound));
        assert_eq!(fs.open("/dir/missing", OpenFlags::READ), Err(FsError::NotFound));
        assert!(!fs.exists("/dir/missing"));
        assert!(fs.exists("/dir"));
        assert_eq!(fs.file_count(), 2);
    }

    #[test]
    fn removing_last_nested_file_removes_implicit_directories() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/d1/d2/f"), Ok(()));
        assert!(fs.exists("/d1"));
        assert!(fs.exists("/d1/d2"));
        assert_eq!(fs.remove("/d1"), Err(FsError::NotAFile));
        assert_eq!(fs.remove("/d1/d2"), Err(FsError::NotAFile));

        assert_eq!(fs.remove("/d1/d2/f"), Ok(()));
        assert!(!fs.exists("/d1"));
        assert!(!fs.exists("/d1/d2"));
        assert_eq!(fs.stat("/d1"), Err(FsError::NotFound));

        // The path is now free and can become a regular file.
        let handle = fs.open("/d1", OpenFlags::READ | OpenFlags::CREATE).unwrap();
        assert_eq!(fs.stat("/d1").unwrap().kind, FileKind::File);
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn open_create_write_seek_read_close_roundtrip() {
        let mut fs = RamFs::new();
        assert_eq!(
            fs.open("/f", OpenFlags::READ | OpenFlags::WRITE),
            Err(FsError::NotFound)
        );
        assert_eq!(fs.open_handle_count(), 0);

        let handle = fs
            .open(
                "/f",
                OpenFlags::READ | OpenFlags::WRITE | OpenFlags::CREATE,
            )
            .unwrap();
        assert_eq!(fs.open_handle_count(), 1);
        assert_eq!(
            fs.stat("/f"),
            Ok(FileStat {
                size: 0,
                kind: FileKind::File
            })
        );
        assert_eq!(fs.write_handle(handle, b"hello"), Ok(5));
        assert_eq!(fs.stat("/f").unwrap().size, 5);

        assert_eq!(fs.seek_handle(handle, 1), Ok(1));
        let mut buf = [0u8; 4];
        assert_eq!(fs.read_handle(handle, &mut buf), Ok(4));
        assert_eq!(&buf, b"ello");
        assert_eq!(fs.read_handle(handle, &mut buf[..1]), Ok(0));

        assert_eq!(fs.seek_handle(handle, 0), Ok(0));
        let mut all = [0u8; 8];
        assert_eq!(fs.read_handle(handle, &mut all), Ok(5));
        assert_eq!(&all[..5], b"hello");
        assert_eq!(fs.close_handle(handle), Ok(()));
        assert_eq!(fs.open_handle_count(), 0);
        assert_eq!(fs.read_handle(handle, &mut all), Err(FsError::BadHandle));
        assert_eq!(fs.close_handle(handle), Err(FsError::BadHandle));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"hello");
    }

    #[test]
    fn handles_share_content_with_independent_cursors() {
        let mut fs = RamFs::new();
        let writer = fs
            .open(
                "/f",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        let reader = fs.open("/f", OpenFlags::READ).unwrap();
        assert_eq!(fs.open_handle_count(), 2);

        assert_eq!(fs.write_handle(writer, b"abc"), Ok(3));
        assert_eq!(fs.seek_handle(writer, 0), Ok(0));
        assert_eq!(fs.seek_handle(reader, 0), Ok(0));

        let mut one = [0u8; 1];
        let mut two = [0u8; 2];
        assert_eq!(fs.read_handle(writer, &mut one), Ok(1));
        assert_eq!(&one, b"a");
        assert_eq!(fs.read_handle(reader, &mut two), Ok(2));
        assert_eq!(&two, b"ab");

        // Writer cursor is 1: "XYZ" overwrites "bc" and extends by one byte.
        assert_eq!(fs.write_handle(writer, b"XYZ"), Ok(3));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"aXYZ");
        assert_eq!(fs.stat("/f").unwrap().size, 4);

        // Reader cursor is still 2 and now observes the shared update.
        assert_eq!(fs.read_handle(reader, &mut two), Ok(2));
        assert_eq!(&two, b"YZ");

        assert_eq!(fs.seek_handle(writer, 0), Ok(0));
        let mut full = [0u8; 4];
        assert_eq!(fs.read_handle(writer, &mut full), Ok(4));
        assert_eq!(&full, b"aXYZ");

        assert_eq!(fs.close_handle(writer), Ok(()));
        assert_eq!(fs.open_handle_count(), 1);
        assert_eq!(fs.seek_handle(reader, 0), Ok(0));
        assert_eq!(fs.read_handle(reader, &mut full), Ok(4));
        assert_eq!(&full, b"aXYZ");
    }

    #[test]
    fn open_flag_validation_and_handle_permissions() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        let mut buf = [0u8; 4];

        assert_eq!(OpenFlags::default(), OpenFlags::NONE);
        assert_eq!(OpenFlags::from_bits(0x80), None);
        let all = OpenFlags::READ | OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::APPEND;
        assert_eq!(OpenFlags::from_bits(0x1F), Some(all));
        assert_eq!(OpenFlags::READ.union(OpenFlags::WRITE).bits(), 0x03);
        assert!(all.contains(OpenFlags::READ));
        assert!(OpenFlags::from_bits(0x03).unwrap().contains(OpenFlags::WRITE));

        assert_eq!(fs.open("/f", OpenFlags::NONE), Err(FsError::InvalidFlags));
        assert_eq!(fs.open("/f", OpenFlags::CREATE), Err(FsError::InvalidFlags));
        assert_eq!(
            fs.open("/f", OpenFlags::READ | OpenFlags::TRUNCATE),
            Err(FsError::InvalidFlags)
        );
        assert_eq!(
            fs.open("/f", OpenFlags::READ | OpenFlags::APPEND),
            Err(FsError::InvalidFlags)
        );
        assert_eq!(
            fs.open("/f", OpenFlags::TRUNCATE),
            Err(FsError::InvalidFlags)
        );
        assert_eq!(fs.open("/f", OpenFlags::APPEND), Err(FsError::InvalidFlags));
        assert_eq!(fs.open_handle_count(), 0);

        let write_only = fs.open("/f", OpenFlags::WRITE).unwrap();
        assert_eq!(
            fs.read_handle(write_only, &mut buf),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(fs.write_handle(write_only, b"ab"), Ok(2));
        assert_eq!(fs.close_handle(write_only), Ok(()));

        let read_only = fs.open("/f", OpenFlags::READ).unwrap();
        assert_eq!(
            fs.write_handle(read_only, b"x"),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(fs.read_handle(read_only, &mut buf), Ok(2));
        assert_eq!(&buf[..2], b"ab");
        assert_eq!(fs.stat("/f").unwrap().size, 2);
        assert_eq!(fs.close_handle(read_only), Ok(()));
    }

    #[test]
    fn open_create_and_truncate_semantics() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/f",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.write_handle(handle, b"abcdef"), Ok(6));
        assert_eq!(fs.close_handle(handle), Ok(()));

        // CREATE on an existing file opens it without truncation.
        let handle = fs.open("/f", OpenFlags::CREATE | OpenFlags::READ).unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(fs.read_handle(handle, &mut buf), Ok(6));
        assert_eq!(&buf[..6], b"abcdef");
        assert_eq!(fs.close_handle(handle), Ok(()));

        // TRUNCATE clears the existing file before the handle is returned.
        let handle = fs
            .open("/f", OpenFlags::READ | OpenFlags::WRITE | OpenFlags::TRUNCATE)
            .unwrap();
        assert_eq!(fs.stat("/f").unwrap().size, 0);
        assert_eq!(fs.read_handle(handle, &mut buf), Ok(0));
        assert_eq!(fs.write_handle(handle, b"xy"), Ok(2));
        assert_eq!(fs.close_handle(handle), Ok(()));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"xy");

        // CREATE | TRUNCATE creates a missing file as empty.
        let handle = fs
            .open(
                "/new",
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.stat("/new").unwrap().size, 0);
        assert_eq!(fs.write_handle(handle, b"z"), Ok(1));
        assert_eq!(fs.close_handle(handle), Ok(()));
        assert_eq!(read_all(&fs, "/new").as_slice(), b"z");

        // CREATE | TRUNCATE on an existing file clears it.
        let handle = fs
            .open(
                "/new",
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.stat("/new").unwrap().size, 0);
        assert_eq!(fs.close_handle(handle), Ok(()));
        assert!(read_all(&fs, "/new").is_empty());

        // TRUNCATE without CREATE still requires the file to exist.
        assert_eq!(
            fs.open(
                "/missing",
                OpenFlags::READ | OpenFlags::WRITE | OpenFlags::TRUNCATE
            ),
            Err(FsError::NotFound)
        );
        assert!(!fs.exists("/missing"));
    }

    #[test]
    fn append_handle_always_writes_at_eof() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/log",
                OpenFlags::CREATE
                    | OpenFlags::READ
                    | OpenFlags::WRITE
                    | OpenFlags::APPEND,
            )
            .unwrap();
        assert_eq!(fs.write_handle(handle, b"ab"), Ok(2));

        assert_eq!(fs.seek_handle(handle, 0), Ok(0));
        let mut buf = [0u8; 4];
        assert_eq!(fs.read_handle(handle, &mut buf), Ok(2));
        assert_eq!(&buf[..2], b"ab");

        // Reads move the cursor, but APPEND writes ignore it.
        assert_eq!(fs.seek_handle(handle, 0), Ok(0));
        assert_eq!(fs.write_handle(handle, b"cd"), Ok(2));
        assert_eq!(read_all(&fs, "/log").as_slice(), b"abcd");
        assert_eq!(fs.read_handle(handle, &mut buf[..1]), Ok(0));

        // A path write also does not move the append point backwards.
        assert_eq!(fs.write("/log", b"!", 4), Ok(1));
        assert_eq!(fs.seek_handle(handle, 1), Ok(1));
        assert_eq!(fs.write_handle(handle, b"ef"), Ok(2));
        assert_eq!(read_all(&fs, "/log").as_slice(), b"abcd!ef");
        assert_eq!(fs.write_handle(handle, b"Z"), Ok(1));
        assert_eq!(read_all(&fs, "/log").as_slice(), b"abcd!efZ");
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn handle_write_zero_fills_gaps_and_respects_limits() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/g",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();

        assert_eq!(fs.seek_handle(handle, 4), Ok(4));
        assert_eq!(fs.write_handle(handle, b"XY"), Ok(2));
        assert_eq!(fs.stat("/g").unwrap().size, 6);
        assert_eq!(read_all(&fs, "/g").as_slice(), b"\0\0\0\0XY");

        // An empty handle write does not advance the cursor.
        assert_eq!(fs.seek_handle(handle, 2), Ok(2));
        assert_eq!(fs.write_handle(handle, b""), Ok(0));
        assert_eq!(fs.write_handle(handle, b"Q"), Ok(1));
        assert_eq!(read_all(&fs, "/g").as_slice(), b"\0\0Q\0XY");

        assert_eq!(fs.seek_handle(handle, MAX_FILE_SIZE), Ok(MAX_FILE_SIZE));
        assert_eq!(fs.write_handle(handle, b"q"), Err(FsError::TooLarge));
        assert_eq!(fs.stat("/g").unwrap().size, 6);
        assert_eq!(fs.read_handle(handle, &mut [0u8; 1]), Ok(0));
        assert_eq!(
            fs.seek_handle(handle, MAX_FILE_SIZE + 1),
            Err(FsError::InvalidOffset)
        );
        assert_eq!(fs.write_handle(handle, b""), Ok(0));

        assert_eq!(fs.seek_handle(handle, 0), Ok(0));
        let fill = [0x5Au8; MAX_FILE_SIZE];
        assert_eq!(
            fs.write_handle(handle, &fill),
            Ok(MAX_FILE_SIZE)
        );
        assert_eq!(fs.stat("/g").unwrap().size as usize, MAX_FILE_SIZE);
        assert_eq!(
            fs.seek_handle(handle, MAX_FILE_SIZE),
            Ok(MAX_FILE_SIZE)
        );
        assert_eq!(fs.write_handle(handle, b"x"), Err(FsError::TooLarge));
        let data = read_all(&fs, "/g");
        assert_eq!(data.len(), MAX_FILE_SIZE);
        assert!(data.iter().all(|&b| b == 0x5A));
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn close_and_forged_handles_fail_closed() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/f",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        let raw = handle.raw();
        assert_eq!(Handle::from_raw(raw), handle);
        assert_eq!(fs.close_handle(handle), Ok(()));
        assert_eq!(fs.open_handle_count(), 0);

        let mut buf = [0u8; 1];
        assert_eq!(fs.close_handle(handle), Err(FsError::BadHandle));
        assert_eq!(fs.read_handle(handle, &mut buf), Err(FsError::BadHandle));
        assert_eq!(fs.write_handle(handle, b"x"), Err(FsError::BadHandle));
        assert_eq!(fs.seek_handle(handle, 0), Err(FsError::BadHandle));
        assert_eq!(
            fs.close_handle(Handle::from_raw(raw)),
            Err(FsError::BadHandle)
        );
        assert_eq!(
            fs.close_handle(Handle::from_raw(u64::MAX)),
            Err(FsError::BadHandle)
        );
        assert_eq!(
            fs.read_handle(Handle::from_raw(raw ^ 0x100), &mut buf),
            Err(FsError::BadHandle)
        );

        let reopened = fs.open("/f", OpenFlags::READ | OpenFlags::WRITE).unwrap();
        assert_ne!(reopened, handle);
        assert_eq!(fs.open_handle_count(), 1);
        assert_eq!(fs.read_handle(handle, &mut buf), Err(FsError::BadHandle));
        assert_eq!(fs.write_handle(reopened, b"ok"), Ok(2));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"ok");
        assert_eq!(fs.close_handle(reopened), Ok(()));
    }

    #[test]
    fn remove_invalidates_all_handles_and_reuse_does_not_revive_them() {
        let mut fs = RamFs::new();
        let writer = fs
            .open(
                "/a",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.write_handle(writer, b"old"), Ok(3));
        let reader = fs.open("/a", OpenFlags::READ).unwrap();
        assert_eq!(fs.open_handle_count(), 2);

        assert_eq!(fs.remove("/a"), Ok(()));
        assert_eq!(fs.open_handle_count(), 0);
        let mut buf = [0u8; 4];
        for token in [writer, reader] {
            assert_eq!(fs.read_handle(token, &mut buf), Err(FsError::BadHandle));
            assert_eq!(fs.write_handle(token, b"x"), Err(FsError::BadHandle));
            assert_eq!(fs.seek_handle(token, 0), Err(FsError::BadHandle));
            assert_eq!(fs.close_handle(token), Err(FsError::BadHandle));
        }

        assert_eq!(fs.create("/a"), Ok(()));
        let fresh = fs.open("/a", OpenFlags::READ | OpenFlags::WRITE).unwrap();
        assert_ne!(fresh, writer);
        assert_ne!(fresh, reader);
        for token in [writer, reader] {
            assert_eq!(fs.read_handle(token, &mut buf), Err(FsError::BadHandle));
        }
        assert_eq!(fs.write_handle(fresh, b"new"), Ok(3));
        assert_eq!(read_all(&fs, "/a").as_slice(), b"new");
        assert_eq!(fs.open_handle_count(), 1);
        assert_eq!(fs.close_handle(fresh), Ok(()));
    }

    #[test]
    fn handle_table_capacity_and_atomic_open_failures() {
        let mut fs = RamFs::new();
        let seed = fs.open("/target", OpenFlags::CREATE | OpenFlags::WRITE).unwrap();
        assert_eq!(fs.write_handle(seed, b"data"), Ok(4));
        assert_eq!(fs.close_handle(seed), Ok(()));

        let mut handles = Vec::new();
        for _ in 0..MAX_OPEN_HANDLES {
            handles.push(fs.open("/target", OpenFlags::READ).unwrap());
        }
        assert_eq!(fs.open_handle_count(), MAX_OPEN_HANDLES);

        // Full handle table: CREATE must not create the file as a side effect.
        assert_eq!(
            fs.open("/new", OpenFlags::READ | OpenFlags::CREATE),
            Err(FsError::NoSpace)
        );
        assert!(!fs.exists("/new"));
        assert_eq!(fs.file_count(), 1);

        // Full handle table: TRUNCATE must not clear the file as a side effect.
        assert_eq!(
            fs.open(
                "/target",
                OpenFlags::READ | OpenFlags::WRITE | OpenFlags::TRUNCATE
            ),
            Err(FsError::NoSpace)
        );
        assert_eq!(fs.stat("/target").unwrap().size, 4);
        assert_eq!(read_all(&fs, "/target").as_slice(), b"data");

        let closed = handles.remove(0);
        assert_eq!(fs.close_handle(closed), Ok(()));
        assert_eq!(fs.open_handle_count(), MAX_OPEN_HANDLES - 1);
        let mut buf = [0u8; 4];
        assert_eq!(fs.read_handle(closed, &mut buf), Err(FsError::BadHandle));

        let reused = fs
            .open(
                "/target",
                OpenFlags::READ | OpenFlags::WRITE | OpenFlags::TRUNCATE,
            )
            .unwrap();
        assert_ne!(reused, closed);
        assert_eq!(fs.open_handle_count(), MAX_OPEN_HANDLES);
        assert_eq!(fs.stat("/target").unwrap().size, 0);
        assert_eq!(fs.read_handle(closed, &mut buf), Err(FsError::BadHandle));
        assert_eq!(fs.write_handle(reused, b"z"), Ok(1));
        assert_eq!(read_all(&fs, "/target").as_slice(), b"z");
        assert_eq!(fs.close_handle(reused), Ok(()));
    }

    #[test]
    fn file_table_full_create_open_fails_without_leaking_handle() {
        let mut fs = RamFs::new();
        for i in 0..MAX_FILES {
            assert_eq!(fs.create(&format!("/f{i}")), Ok(()));
        }
        assert_eq!(fs.file_count(), MAX_FILES);

        assert_eq!(
            fs.open("/extra", OpenFlags::READ | OpenFlags::CREATE),
            Err(FsError::NoSpace)
        );
        assert_eq!(fs.file_count(), MAX_FILES);
        assert_eq!(fs.open_handle_count(), 0);
        assert!(!fs.exists("/extra"));

        // Opening an existing file with CREATE needs no file slot.
        let handle = fs.open("/f0", OpenFlags::READ | OpenFlags::CREATE).unwrap();
        assert_eq!(fs.open_handle_count(), 1);
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn truncate_with_open_handle_and_cursor_past_eof() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/f",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.write_handle(handle, b"abcdef"), Ok(6));
        assert_eq!(fs.seek_handle(handle, 4), Ok(4));

        assert_eq!(fs.truncate("/f", 2), Ok(()));
        assert_eq!(fs.stat("/f").unwrap().size, 2);
        let mut buf = [0u8; 4];
        assert_eq!(fs.read_handle(handle, &mut buf), Ok(0));

        assert_eq!(fs.seek_handle(handle, 0), Ok(0));
        assert_eq!(fs.read_handle(handle, &mut buf[..2]), Ok(2));
        assert_eq!(&buf[..2], b"ab");
        assert_eq!(fs.seek_handle(handle, 2), Ok(2));
        assert_eq!(fs.write_handle(handle, b"Z"), Ok(1));
        assert_eq!(read_all(&fs, "/f").as_slice(), b"abZ");
        assert_eq!(fs.open_handle_count(), 1);

        assert_eq!(fs.truncate("/f", 5), Ok(()));
        assert_eq!(fs.seek_handle(handle, 0), Ok(0));
        let mut five = [0xFFu8; 5];
        assert_eq!(fs.read_handle(handle, &mut five), Ok(5));
        assert_eq!(&five, b"abZ\0\0");
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn stat_handle_reports_size_and_kind_after_write_and_truncate() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/f",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(
            fs.stat_handle(handle),
            Ok(FileStat {
                size: 0,
                kind: FileKind::File
            })
        );

        assert_eq!(fs.write_handle(handle, b"hello"), Ok(5));
        assert_eq!(
            fs.stat_handle(handle),
            Ok(FileStat {
                size: 5,
                kind: FileKind::File
            })
        );

        assert_eq!(fs.truncate("/f", 2), Ok(()));
        assert_eq!(
            fs.stat_handle(handle),
            Ok(FileStat {
                size: 2,
                kind: FileKind::File
            })
        );

        assert_eq!(fs.truncate("/f", 9), Ok(()));
        assert_eq!(
            fs.stat_handle(handle),
            Ok(FileStat {
                size: 9,
                kind: FileKind::File
            })
        );

        assert_eq!(fs.seek_handle(handle, 12), Ok(12));
        assert_eq!(fs.write_handle(handle, b"AB"), Ok(2));
        assert_eq!(
            fs.stat_handle(handle),
            Ok(FileStat {
                size: 14,
                kind: FileKind::File
            })
        );
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn stat_handle_matches_path_stat_for_the_same_open_file() {
        let mut fs = RamFs::new();
        let handle = fs
            .open(
                "/dir/file",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.stat_handle(handle), fs.stat("/dir/file"));

        assert_eq!(fs.write_handle(handle, b"abcdef"), Ok(6));
        assert_eq!(fs.stat_handle(handle), fs.stat("/dir/file"));
        assert_eq!(
            fs.stat_handle(handle),
            Ok(FileStat {
                size: 6,
                kind: FileKind::File
            })
        );

        assert_eq!(fs.truncate("/dir/file", 3), Ok(()));
        assert_eq!(fs.stat_handle(handle), fs.stat("/dir/file"));
        assert_eq!(fs.stat_handle(handle).unwrap().size, 3);

        assert_eq!(fs.seek_handle(handle, 1), Ok(1));
        let before = fs.stat_handle(handle);
        let mut buf = [0u8; 2];
        assert_eq!(fs.read_handle(handle, &mut buf), Ok(2));
        assert_eq!(&buf, b"bc");
        assert_eq!(fs.stat_handle(handle), before);
        assert_eq!(fs.stat_handle(handle), fs.stat("/dir/file"));
        assert_eq!(fs.close_handle(handle), Ok(()));
    }

    #[test]
    fn stat_handle_rejects_closed_stale_and_invalid_handles_without_mutation() {
        let mut fs = RamFs::new();
        assert_eq!(fs.stat_handle(Handle::from_raw(0)), Err(FsError::BadHandle));
        assert_eq!(fs.stat_handle(Handle::from_raw(u64::MAX)), Err(FsError::BadHandle));

        let handle = fs
            .open(
                "/f",
                OpenFlags::CREATE | OpenFlags::READ | OpenFlags::WRITE,
            )
            .unwrap();
        assert_eq!(fs.write_handle(handle, b"data"), Ok(4));
        assert_eq!(fs.close_handle(handle), Ok(()));
        assert_eq!(fs.file_count(), 1);
        assert_eq!(fs.open_handle_count(), 0);
        assert_eq!(fs.stat("/f").unwrap().size, 4);

        let raw = handle.raw();
        let forged = [
            handle,
            Handle::from_raw(raw ^ 0x100),
            Handle::from_raw(raw | 0xFF),
            Handle::from_raw(0),
            Handle::from_raw(u64::MAX),
        ];
        for token in forged {
            assert_eq!(fs.stat_handle(token), Err(FsError::BadHandle));
        }
        assert_eq!(fs.file_count(), 1);
        assert_eq!(fs.open_handle_count(), 0);
        assert_eq!(fs.stat("/f").unwrap().size, 4);
        assert_eq!(read_all(&fs, "/f").as_slice(), b"data");

        // Removing the file invalidates live handles, and recreation does not
        // revive their tokens.
        let stale = fs.open("/f", OpenFlags::READ).unwrap();
        assert_eq!(fs.remove("/f"), Ok(()));
        assert_eq!(fs.stat_handle(stale), Err(FsError::BadHandle));
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.stat_handle(stale), Err(FsError::BadHandle));
        let fresh = fs.open("/f", OpenFlags::READ).unwrap();
        assert_ne!(fresh, stale);
        assert_eq!(
            fs.stat_handle(fresh),
            Ok(FileStat {
                size: 0,
                kind: FileKind::File
            })
        );
        assert_eq!(fs.stat_handle(stale), Err(FsError::BadHandle));
        assert_eq!(fs.close_handle(fresh), Ok(()));
    }

    #[test]
    fn stat_handle_works_for_any_live_handle_without_moving_cursor() {
        let mut fs = RamFs::new();
        assert_eq!(fs.create("/f"), Ok(()));
        assert_eq!(fs.write("/f", b"abcdef", 0), Ok(6));
        let read_only = fs.open("/f", OpenFlags::READ).unwrap();
        let write_only = fs.open("/f", OpenFlags::WRITE).unwrap();

        assert_eq!(
            fs.stat_handle(read_only),
            Ok(FileStat {
                size: 6,
                kind: FileKind::File
            })
        );
        assert_eq!(
            fs.stat_handle(write_only),
            Ok(FileStat {
                size: 6,
                kind: FileKind::File
            })
        );

        let mut buf = [0u8; 2];
        assert_eq!(fs.read_handle(read_only, &mut buf), Ok(2));
        assert_eq!(&buf, b"ab");
        assert_eq!(fs.stat_handle(read_only).unwrap().size, 6);
        assert_eq!(fs.read_handle(read_only, &mut buf), Ok(2));
        assert_eq!(&buf, b"cd");

        assert_eq!(
            fs.read_handle(write_only, &mut buf),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(fs.stat_handle(write_only).unwrap().size, 6);

        assert_eq!(
            fs.stat_handle(Handle::from_raw(u64::MAX)),
            Err(FsError::BadHandle)
        );
        assert_eq!(fs.open_handle_count(), 2);
        assert_eq!(fs.write_handle(write_only, b"Z"), Ok(1));
        assert_eq!(
            fs.stat_handle(read_only),
            Ok(FileStat {
                size: 6,
                kind: FileKind::File
            })
        );
        assert_eq!(fs.close_handle(read_only), Ok(()));
        assert_eq!(fs.close_handle(write_only), Ok(()));
    }
}
