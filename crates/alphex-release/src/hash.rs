//! SHA-256 hashing helpers for byte slices and single files.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use alphex_crypto::sha256::{Sha256, sha256};

use crate::hex;

/// Result of hashing a regular file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHash {
    /// Number of bytes read from the file.
    pub size: u64,
    /// Lowercase hexadecimal SHA-256 digest.
    pub sha256: String,
}

/// Errors produced while hashing a file.
#[derive(Debug)]
pub enum HashError {
    /// An I/O error occurred while inspecting or reading the path.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The path is a symbolic link; symlinks are never followed.
    Symlink {
        /// Path that is a symlink.
        path: PathBuf,
    },
    /// The path exists but is not a regular file (for example a directory).
    NotRegularFile {
        /// Path with an unsupported file type.
        path: PathBuf,
    },
}

impl fmt::Display for HashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "I/O error for '{}': {source}", path.display())
            }
            Self::Symlink { path } => {
                write!(f, "refusing to follow symlink '{}'", path.display())
            }
            Self::NotRegularFile { path } => {
                write!(f, "not a regular file: '{}'", path.display())
            }
        }
    }
}

impl std::error::Error for HashError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Returns the lowercase hexadecimal SHA-256 digest of `data`.
///
/// This is a thin, dependency-free wrapper around [`alphex_crypto::sha256`].
pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(&sha256(data))
}

/// Returns the raw 32-byte SHA-256 digest of `data`.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    sha256(data)
}

/// Returns the Unix permission bits (`mode & 0o7777`) for a file's metadata,
/// or `0` on non-Unix platforms.
#[cfg(unix)]
pub(crate) fn mode_bits(metadata: &fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    metadata.mode() & 0o7777
}

/// Returns `0` on non-Unix platforms, where permission bits are not portable.
#[cfg(not(unix))]
pub(crate) fn mode_bits(_metadata: &fs::Metadata) -> u32 {
    0
}

/// Opens `path` for reading without following a final-component symlink
/// where the platform exposes `O_NOFOLLOW`, and without blocking on a FIFO
/// swapped into place after the initial type check.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn open_read_nofollow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    // Linux ABI constants: O_NONBLOCK = 0o4000 (0x800),
    // O_NOFOLLOW = 0o400000 (0x20000). std sets O_CLOEXEC itself.
    const O_NONBLOCK: i32 = 0o4000;
    const O_NOFOLLOW: i32 = 0o400000;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)
}

/// Best-effort fallback for platforms without a hardcoded `O_NOFOLLOW`
/// value: the caller still validates the opened file descriptor type via
/// `fstat`, but a final-component symlink-to-regular-file swap is not
/// prevented on these platforms.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn open_read_nofollow(path: &Path) -> io::Result<File> {
    fs::OpenOptions::new().read(true).open(path)
}

/// Opens and validates a regular file, returning the open handle and its
/// descriptor metadata. The handle and metadata come from the same object,
/// eliminating the path-check/open race between `symlink_metadata` and
/// `File::open`.
fn open_regular_file(path: &Path) -> Result<(File, fs::Metadata), HashError> {
    let pre = fs::symlink_metadata(path).map_err(|source| HashError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let pre_type = pre.file_type();
    if pre_type.is_symlink() {
        return Err(HashError::Symlink {
            path: path.to_path_buf(),
        });
    }
    if !pre_type.is_file() {
        return Err(HashError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    let file = match open_read_nofollow(path) {
        Ok(file) => file,
        Err(source) => {
            if let Ok(current) = fs::symlink_metadata(path)
                && current.file_type().is_symlink()
            {
                return Err(HashError::Symlink {
                    path: path.to_path_buf(),
                });
            }
            return Err(HashError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let metadata = file.metadata().map_err(|source| HashError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        return Err(HashError::Symlink {
            path: path.to_path_buf(),
        });
    }
    if !file_type.is_file() {
        return Err(HashError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    Ok((file, metadata))
}

fn hash_stream(
    path: &Path,
    mut file: File,
    before: &fs::Metadata,
) -> Result<(FileHash, fs::Metadata), HashError> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65_536];
    let mut size: u64 = 0;
    loop {
        let read = file.read(&mut buffer).map_err(|source| HashError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size = size
            .checked_add(read as u64)
            .ok_or_else(|| HashError::Io {
                path: path.to_path_buf(),
                source: io::Error::new(io::ErrorKind::InvalidData, "file size overflow"),
            })?;
    }
    let after = file.metadata().map_err(|source| HashError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let changed = before.len() != size
        || after.len() != size
        || before.modified().ok() != after.modified().ok()
        || mode_bits(before) != mode_bits(&after);
    if changed {
        return Err(HashError::Io {
            path: path.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::InvalidData,
                "file changed while being hashed",
            ),
        });
    }
    Ok((
        FileHash {
            size,
            sha256: hex::encode(&hasher.finalize()),
        },
        after,
    ))
}

/// Hashes a regular file, returning its actual read size and SHA-256 digest.
///
/// Symlinks are rejected explicitly instead of being followed, and only
/// regular files are accepted. The file is opened once and validated with
/// descriptor metadata so a post-check symlink swap cannot redirect the read;
/// concurrent size, mtime, or mode changes fail closed. The content is
/// streamed in 64 KiB chunks so large files are not loaded into memory at once.
pub fn hash_file(path: &Path) -> Result<FileHash, HashError> {
    let (file, metadata) = open_regular_file(path)?;
    let (hash, _after) = hash_stream(path, file, &metadata)?;
    Ok(hash)
}

/// Like [`hash_file`], but also returns the recorded permission bits from the
/// same opened file descriptor.
pub(crate) fn hash_file_with_mode(path: &Path) -> Result<(FileHash, u32), HashError> {
    let (file, metadata) = open_regular_file(path)?;
    let mode = mode_bits(&metadata);
    let (hash, _after) = hash_stream(path, file, &metadata)?;
    Ok((hash, mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn hash_file_hashes_content_and_reports_size() {
        let dir = TempDir::new("hash-basic");
        let file = dir.path().join("data.bin");
        fs::write(&file, b"hello release").unwrap();
        let result = hash_file(&file).unwrap();
        assert_eq!(result.size, 13);
        assert_eq!(result.sha256, sha256_hex(b"hello release"));
        assert_eq!(
            sha256_bytes(b"hello release"),
            alphex_crypto::sha256::sha256(b"hello release")
        );
    }

    #[cfg(unix)]
    #[test]
    fn hash_file_rejects_symlink_and_directory() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = TempDir::new("hash-symlink");
        let target = dir.path().join("target.txt");
        fs::write(&target, b"secret").unwrap();
        let link = dir.path().join("link.txt");
        symlink(&target, &link).unwrap();

        assert!(matches!(
            hash_file(&link).unwrap_err(),
            HashError::Symlink { ref path } if path == &link
        ));
        assert!(matches!(
            hash_file(dir.path()).unwrap_err(),
            HashError::NotRegularFile { .. }
        ));
        assert!(matches!(
            hash_file_with_mode(&link).unwrap_err(),
            HashError::Symlink { .. }
        ));

        // The descriptor-derived mode matches the file on disk.
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        let (hash, mode) = hash_file_with_mode(&target).unwrap();
        assert_eq!(mode, 0o600);
        assert_eq!(hash.sha256, sha256_hex(b"secret"));
    }

    #[test]
    fn hash_file_missing_path_is_io_error() {
        let dir = TempDir::new("hash-missing");
        let missing = dir.path().join("missing.txt");
        assert!(matches!(hash_file(&missing).unwrap_err(), HashError::Io { .. }));
    }
}
