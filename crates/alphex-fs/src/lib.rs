//! Host-testable in-memory VFS/filesystem for Alphex OS (Milestone T6/M6).
//!
//! The crate has no external dependencies and enforces fixed capacity and
//! storage quotas so that it can be exercised on a host without a real block
//! device.

use std::collections::BTreeMap;
use std::fmt;

mod snapshot;

pub use snapshot::{
    MAX_SNAPSHOT_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_VERSION, SnapshotError, crc32_ieee,
    snapshot_decode, snapshot_encode,
};

/// Identifier of the root directory.
pub const ROOT_ID: NodeId = NodeId(1);
/// Maximum number of live nodes, including the root directory.
pub const MAX_NODES: usize = 128;
/// Maximum size of a single file in bytes.
pub const MAX_FILE_BYTES: usize = 64 * 1024;
/// Maximum sum of all file sizes in bytes.
pub const MAX_TOTAL_BYTES: usize = 256 * 1024;
/// Maximum length of a single path component in bytes.
pub const MAX_NAME_LEN: usize = 255;

/// Errors returned by filesystem operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsError {
    NotFound,
    NotDirectory,
    IsDirectory,
    AlreadyExists,
    NameTooLong,
    TooManyNodes,
    QuotaExceeded,
    InvalidPath,
    PermissionDenied,
    NotEmpty,
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::NotFound => "node not found",
            Self::NotDirectory => "not a directory",
            Self::IsDirectory => "is a directory",
            Self::AlreadyExists => "already exists",
            Self::NameTooLong => "name too long",
            Self::TooManyNodes => "too many nodes",
            Self::QuotaExceeded => "storage quota exceeded",
            Self::InvalidPath => "invalid path",
            Self::PermissionDenied => "permission denied",
            Self::NotEmpty => "directory not empty",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for FsError {}

/// Kind of a filesystem node.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum NodeKind {
    File,
    Directory,
}

/// Stable identifier of a node. Root is [`ROOT_ID`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct NodeId(pub u32);

impl NodeId {
    /// Returns the raw numeric id.
    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) kind: NodeKind,
    pub(crate) parent: Option<NodeId>,
    pub(crate) name: String,
    pub(crate) children: BTreeMap<String, NodeId>,
    pub(crate) data: Vec<u8>,
}

/// In-memory virtual filesystem with fixed node and byte quotas.
#[derive(Clone, Debug)]
pub struct Vfs {
    pub(crate) slots: Vec<Option<Node>>,
    pub(crate) used_nodes: usize,
    pub(crate) total_bytes: usize,
}

impl Default for Vfs {
    fn default() -> Self {
        Self::new()
    }
}

impl Vfs {
    /// Creates a new filesystem containing only the root directory.
    pub fn new() -> Self {
        let root = Node {
            kind: NodeKind::Directory,
            parent: None,
            name: String::from("/"),
            children: BTreeMap::new(),
            data: Vec::new(),
        };
        Self {
            slots: vec![Some(root)],
            used_nodes: 1,
            total_bytes: 0,
        }
    }

    /// Total number of live nodes, including the root directory.
    pub fn node_count(&self) -> usize {
        self.used_nodes
    }

    /// Sum of all file sizes in bytes.
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Returns the kind of `id`, if it exists.
    pub fn kind(&self, id: NodeId) -> Option<NodeKind> {
        self.slot_index(id)
            .ok()
            .and_then(|idx| self.slots[idx].as_ref().map(|n| n.kind))
    }

    /// Returns the parent of `id`; the root has no parent.
    pub fn parent(&self, id: NodeId) -> Result<Option<NodeId>, FsError> {
        Ok(self.node(id)?.parent)
    }

    /// Creates a directory `name` inside directory `parent`.
    pub fn mkdir(&mut self, parent: NodeId, name: &str) -> Result<NodeId, FsError> {
        self.create_node(parent, name, NodeKind::Directory)
    }

    /// Creates an empty file `name` inside directory `parent`.
    pub fn create_file(&mut self, parent: NodeId, name: &str) -> Result<NodeId, FsError> {
        self.create_node(parent, name, NodeKind::File)
    }

    /// Writes `data` into file `id` starting at `offset`.
    ///
    /// Writing past the current end zero-fills the gap. Both the per-file and
    /// total byte quotas are enforced before any mutation occurs.
    pub fn write_file(&mut self, id: NodeId, offset: usize, data: &[u8]) -> Result<(), FsError> {
        let idx = self.slot_index(id)?;
        let node = self.slots[idx].as_ref().ok_or(FsError::NotFound)?;
        if node.kind != NodeKind::File {
            return Err(FsError::IsDirectory);
        }

        if data.is_empty() {
            if offset > MAX_FILE_BYTES {
                return Err(FsError::QuotaExceeded);
            }
            return Ok(());
        }

        let end = offset.checked_add(data.len()).ok_or(FsError::QuotaExceeded)?;
        if offset > MAX_FILE_BYTES || end > MAX_FILE_BYTES {
            return Err(FsError::QuotaExceeded);
        }

        let old_len = node.data.len();
        let new_len = old_len.max(end);
        let delta = new_len - old_len;
        let new_total = self
            .total_bytes
            .checked_add(delta)
            .ok_or(FsError::QuotaExceeded)?;
        if new_total > MAX_TOTAL_BYTES {
            return Err(FsError::QuotaExceeded);
        }

        let node = self.slots[idx].as_mut().ok_or(FsError::NotFound)?;
        if new_len > old_len {
            node.data.resize(new_len, 0);
        }
        node.data[offset..end].copy_from_slice(data);
        self.total_bytes = new_total;
        Ok(())
    }

    /// Reads the full contents of file `id`.
    pub fn read_file(&self, id: NodeId) -> Result<&[u8], FsError> {
        let node = self.node(id)?;
        if node.kind != NodeKind::File {
            return Err(FsError::IsDirectory);
        }
        Ok(&node.data)
    }

    /// Looks up `name` inside directory `parent`.
    pub fn lookup(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        let node = self.node(parent).ok()?;
        if node.kind != NodeKind::Directory {
            return None;
        }
        node.children.get(name).copied()
    }

    /// Lists directory `parent` entries sorted by name.
    pub fn list(&self, parent: NodeId) -> Result<Vec<(String, NodeKind)>, FsError> {
        let node = self.node(parent)?;
        if node.kind != NodeKind::Directory {
            return Err(FsError::NotDirectory);
        }
        let mut entries = Vec::with_capacity(node.children.len());
        for (name, &child_id) in &node.children {
            let child = self.node(child_id)?;
            entries.push((name.clone(), child.kind));
        }
        Ok(entries)
    }

    /// Removes the node `id`. Root cannot be removed and non-empty directories
    /// are rejected. File bytes are released from the quota and the slot is
    /// available for reuse.
    pub fn remove(&mut self, id: NodeId) -> Result<(), FsError> {
        if id == ROOT_ID {
            return Err(FsError::PermissionDenied);
        }
        let idx = self.slot_index(id)?;
        let node = self.slots[idx].as_ref().ok_or(FsError::NotFound)?;
        if node.kind == NodeKind::Directory && !node.children.is_empty() {
            return Err(FsError::NotEmpty);
        }
        let parent = node.parent.ok_or(FsError::PermissionDenied)?;
        let name = node.name.clone();
        let freed = if node.kind == NodeKind::File {
            node.data.len()
        } else {
            0
        };

        let parent_idx = self.slot_index(parent)?;
        let parent_node = self.slots[parent_idx]
            .as_mut()
            .ok_or(FsError::NotFound)?;
        if parent_node.children.remove(&name).is_none() {
            return Err(FsError::NotFound);
        }
        self.slots[idx] = None;
        self.used_nodes -= 1;
        self.total_bytes -= freed;
        Ok(())
    }

    /// Looks up and then removes a child by name.
    pub fn remove_child(&mut self, parent: NodeId, name: &str) -> Result<(), FsError> {
        let id = self.lookup(parent, name).ok_or(FsError::NotFound)?;
        self.remove(id)
    }

    /// Renames and/or moves node `id` into directory `new_parent` under
    /// `new_name`.
    pub fn rename(
        &mut self,
        id: NodeId,
        new_parent: NodeId,
        new_name: &str,
    ) -> Result<(), FsError> {
        if id == ROOT_ID {
            return Err(FsError::PermissionDenied);
        }
        validate_name(new_name)?;
        let idx = self.slot_index(id)?;
        let node = self.slots[idx].as_ref().ok_or(FsError::NotFound)?;
        let old_parent = node.parent.ok_or(FsError::PermissionDenied)?;
        let old_name = node.name.clone();

        if new_parent != old_parent {
            let dest = self.node(new_parent)?;
            if dest.kind != NodeKind::Directory {
                return Err(FsError::NotDirectory);
            }
            // Prevent moving a directory into itself or one of its descendants.
            let mut cursor = Some(new_parent);
            while let Some(ancestor) = cursor {
                if ancestor == id {
                    return Err(FsError::InvalidPath);
                }
                cursor = self.node(ancestor)?.parent;
            }
            if dest.children.contains_key(new_name) {
                return Err(FsError::AlreadyExists);
            }
        } else if old_name == new_name {
            return Ok(());
        } else if self.node(new_parent)?.children.contains_key(new_name) {
            return Err(FsError::AlreadyExists);
        }

        let old_parent_idx = self.slot_index(old_parent)?;
        self.slots[old_parent_idx]
            .as_mut()
            .ok_or(FsError::NotFound)?
            .children
            .remove(&old_name);

        let new_parent_idx = self.slot_index(new_parent)?;
        self.slots[new_parent_idx]
            .as_mut()
            .ok_or(FsError::NotFound)?
            .children
            .insert(new_name.to_owned(), id);

        let node = self.slots[idx].as_mut().ok_or(FsError::NotFound)?;
        node.parent = Some(new_parent);
        node.name = new_name.to_owned();
        Ok(())
    }

    fn create_node(&mut self, parent: NodeId, name: &str, kind: NodeKind) -> Result<NodeId, FsError> {
        validate_name(name)?;
        let parent_node = self.node(parent)?;
        if parent_node.kind != NodeKind::Directory {
            return Err(FsError::NotDirectory);
        }
        if parent_node.children.contains_key(name) {
            return Err(FsError::AlreadyExists);
        }
        if self.used_nodes >= MAX_NODES {
            return Err(FsError::TooManyNodes);
        }

        let idx = match self.slots.iter().position(Option::is_none) {
            Some(idx) => idx,
            None => {
                if self.slots.len() >= MAX_NODES {
                    return Err(FsError::TooManyNodes);
                }
                self.slots.push(None);
                self.slots.len() - 1
            }
        };
        let new_id = NodeId((idx + 1) as u32);
        self.slots[idx] = Some(Node {
            kind,
            parent: Some(parent),
            name: name.to_owned(),
            children: BTreeMap::new(),
            data: Vec::new(),
        });
        let parent_idx = self.slot_index(parent)?;
        self.slots[parent_idx]
            .as_mut()
            .ok_or(FsError::NotFound)?
            .children
            .insert(name.to_owned(), new_id);
        self.used_nodes += 1;
        Ok(new_id)
    }

    fn slot_index(&self, id: NodeId) -> Result<usize, FsError> {
        let idx = (id.0 as usize).checked_sub(1).ok_or(FsError::NotFound)?;
        if idx >= self.slots.len() || self.slots[idx].is_none() {
            return Err(FsError::NotFound);
        }
        Ok(idx)
    }

    fn node(&self, id: NodeId) -> Result<&Node, FsError> {
        let idx = self.slot_index(id)?;
        self.slots[idx].as_ref().ok_or(FsError::NotFound)
    }
}

/// Validates a single path component.
pub fn validate_name(name: &str) -> Result<(), FsError> {
    if name.len() > MAX_NAME_LEN {
        return Err(FsError::NameTooLong);
    }
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(FsError::InvalidPath);
    }
    Ok(())
}

/// Normalizes an absolute path, rejecting relative paths, `.`, `..`, empty
/// segments, and components longer than 255 bytes.
///
/// The root path `/` normalizes to `/`; all other paths have no trailing slash.
pub fn normalize_path(path: &str) -> Result<String, FsError> {
    if path.is_empty() || !path.starts_with('/') || path.contains('\0') {
        return Err(FsError::InvalidPath);
    }
    if path == "/" {
        return Ok(String::from("/"));
    }
    let rest = &path[1..];
    let mut out = String::with_capacity(path.len());
    for segment in rest.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(FsError::InvalidPath);
        }
        if segment.len() > MAX_NAME_LEN {
            return Err(FsError::NameTooLong);
        }
        out.push('/');
        out.push_str(segment);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_read_write_and_lookup() {
        let mut fs = Vfs::new();
        assert_eq!(fs.node_count(), 1);
        assert_eq!(fs.total_bytes(), 0);

        let docs = fs.mkdir(ROOT_ID, "docs").unwrap();
        let hello = fs.create_file(docs, "hello.txt").unwrap();
        assert_eq!(fs.lookup(ROOT_ID, "docs"), Some(docs));
        assert_eq!(fs.lookup(docs, "hello.txt"), Some(hello));
        assert_eq!(fs.lookup(docs, "missing"), None);

        fs.write_file(hello, 0, b"hello").unwrap();
        fs.write_file(hello, 5, b" world").unwrap();
        assert_eq!(fs.read_file(hello).unwrap(), b"hello world");
        assert_eq!(fs.total_bytes(), 11);
        assert_eq!(fs.node_count(), 3);

        let entries = fs.list(docs).unwrap();
        assert_eq!(entries, vec![(String::from("hello.txt"), NodeKind::File)]);
        let roots = fs.list(ROOT_ID).unwrap();
        assert_eq!(roots, vec![(String::from("docs"), NodeKind::Directory)]);
    }

    #[test]
    fn write_offset_zero_fills_and_overwrites() {
        let mut fs = Vfs::new();
        let f = fs.create_file(ROOT_ID, "sparse").unwrap();
        fs.write_file(f, 4, b"ab").unwrap();
        assert_eq!(fs.read_file(f).unwrap(), &[0, 0, 0, 0, b'a', b'b']);
        assert_eq!(fs.total_bytes(), 6);

        fs.write_file(f, 0, b"XY").unwrap();
        assert_eq!(fs.read_file(f).unwrap(), &[b'X', b'Y', 0, 0, b'a', b'b']);
        assert_eq!(fs.total_bytes(), 6);

        // Empty write must not extend or fail at a valid offset.
        fs.write_file(f, 2, b"").unwrap();
        assert_eq!(fs.read_file(f).unwrap().len(), 6);
    }

    #[test]
    fn write_limits_per_file_and_quota() {
        let mut fs = Vfs::new();
        let f = fs.create_file(ROOT_ID, "big").unwrap();
        fs.write_file(f, MAX_FILE_BYTES - 2, b"ok").unwrap();
        assert_eq!(fs.read_file(f).unwrap().len(), MAX_FILE_BYTES);

        // Overwriting inside the existing size is allowed without growing the file.
        fs.write_file(f, MAX_FILE_BYTES - 2, b"no").unwrap();
        assert_eq!(fs.read_file(f).unwrap().len(), MAX_FILE_BYTES);
        // Any growth past the per-file limit is rejected.
        assert_eq!(fs.write_file(f, MAX_FILE_BYTES - 1, b"no"), Err(FsError::QuotaExceeded));
        assert_eq!(fs.write_file(f, MAX_FILE_BYTES, b"x"), Err(FsError::QuotaExceeded));
        assert_eq!(fs.write_file(f, usize::MAX, b"x"), Err(FsError::QuotaExceeded));
        assert_eq!(fs.read_file(f).unwrap().len(), MAX_FILE_BYTES);
        assert_eq!(fs.total_bytes(), MAX_FILE_BYTES);
    }

    #[test]
    fn total_byte_quota_and_release_on_remove() {
        let mut fs = Vfs::new();
        let a = fs.create_file(ROOT_ID, "a").unwrap();
        let b = fs.create_file(ROOT_ID, "b").unwrap();
        let c = fs.create_file(ROOT_ID, "c").unwrap();
        let d = fs.create_file(ROOT_ID, "d").unwrap();

        let chunk = vec![7u8; MAX_FILE_BYTES];
        for id in [a, b, c, d] {
            fs.write_file(id, 0, &chunk).unwrap();
        }
        assert_eq!(fs.total_bytes(), MAX_TOTAL_BYTES);

        let e = fs.create_file(ROOT_ID, "e").unwrap();
        assert_eq!(fs.write_file(e, 0, b"1"), Err(FsError::QuotaExceeded));
        assert_eq!(fs.read_file(e).unwrap(), b"");

        fs.remove(b).unwrap();
        assert_eq!(fs.total_bytes(), MAX_TOTAL_BYTES - MAX_FILE_BYTES);
        fs.write_file(e, 0, b"1").unwrap();
        assert_eq!(fs.total_bytes(), MAX_TOTAL_BYTES - MAX_FILE_BYTES + 1);
    }

    #[test]
    fn directory_and_kind_errors() {
        let mut fs = Vfs::new();
        let f = fs.create_file(ROOT_ID, "file").unwrap();
        let d = fs.mkdir(ROOT_ID, "dir").unwrap();

        assert_eq!(fs.mkdir(f, "child"), Err(FsError::NotDirectory));
        assert_eq!(fs.create_file(f, "child"), Err(FsError::NotDirectory));
        assert_eq!(fs.write_file(d, 0, b"x"), Err(FsError::IsDirectory));
        assert_eq!(fs.read_file(d), Err(FsError::IsDirectory));
        assert_eq!(fs.list(f), Err(FsError::NotDirectory));
        assert_eq!(fs.list(NodeId(999)), Err(FsError::NotFound));
        assert_eq!(fs.read_file(NodeId(0)), Err(FsError::NotFound));
        assert_eq!(fs.write_file(NodeId(999), 0, b"x"), Err(FsError::NotFound));
        assert_eq!(fs.mkdir(NodeId(999), "x"), Err(FsError::NotFound));
        assert_eq!(fs.remove(NodeId(999)), Err(FsError::NotFound));
        assert_eq!(fs.kind(f), Some(NodeKind::File));
        assert_eq!(fs.kind(d), Some(NodeKind::Directory));
        assert_eq!(fs.kind(NodeId(999)), None);
    }

    #[test]
    fn duplicate_and_invalid_names() {
        let mut fs = Vfs::new();
        let _ = fs.mkdir(ROOT_ID, "same").unwrap();
        assert_eq!(fs.mkdir(ROOT_ID, "same"), Err(FsError::AlreadyExists));
        assert_eq!(fs.create_file(ROOT_ID, "same"), Err(FsError::AlreadyExists));

        assert_eq!(fs.create_file(ROOT_ID, ""), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file(ROOT_ID, "."), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file(ROOT_ID, ".."), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file(ROOT_ID, "a/b"), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file(ROOT_ID, "a\0b"), Err(FsError::InvalidPath));

        let long = "x".repeat(MAX_NAME_LEN + 1);
        assert_eq!(fs.mkdir(ROOT_ID, &long), Err(FsError::NameTooLong));
        let max = "y".repeat(MAX_NAME_LEN);
        assert!(fs.create_file(ROOT_ID, &max).is_ok());
        assert_eq!(fs.node_count(), 3);
    }

    #[test]
    fn remove_non_empty_directory_and_root_protection() {
        let mut fs = Vfs::new();
        let d = fs.mkdir(ROOT_ID, "d").unwrap();
        let f = fs.create_file(d, "f").unwrap();
        let bytes = fs.create_file(ROOT_ID, "bytes").unwrap();
        fs.write_file(bytes, 0, b"12345").unwrap();

        assert_eq!(fs.remove(d), Err(FsError::NotEmpty));
        assert_eq!(fs.remove(ROOT_ID), Err(FsError::PermissionDenied));
        assert_eq!(fs.rename(ROOT_ID, ROOT_ID, "root2"), Err(FsError::PermissionDenied));

        fs.remove(f).unwrap();
        assert_eq!(fs.remove(d), Ok(()));
        assert!(fs.lookup(ROOT_ID, "d").is_none());
        assert_eq!(fs.read_file(f), Err(FsError::NotFound));

        fs.remove_child(ROOT_ID, "bytes").unwrap();
        assert_eq!(fs.total_bytes(), 0);
        assert_eq!(fs.remove_child(ROOT_ID, "bytes"), Err(FsError::NotFound));
        assert_eq!(fs.node_count(), 1);
    }

    #[test]
    fn deleted_slots_are_reused_safely() {
        let mut fs = Vfs::new();
        let first = fs.create_file(ROOT_ID, "first").unwrap();
        fs.remove(first).unwrap();
        let second = fs.create_file(ROOT_ID, "second").unwrap();
        assert_eq!(first, second, "freed slot should be reused");
        assert_eq!(fs.read_file(first).unwrap(), b"");
        assert_eq!(fs.list(ROOT_ID).unwrap().len(), 1);
    }

    #[test]
    fn node_capacity_limit_and_reclaim() {
        let mut fs = Vfs::new();
        let mut ids = Vec::new();
        for i in 0..(MAX_NODES - 1) {
            ids.push(fs.create_file(ROOT_ID, &format!("f{i}")).unwrap());
        }
        assert_eq!(fs.node_count(), MAX_NODES);
        assert_eq!(fs.create_file(ROOT_ID, "overflow"), Err(FsError::TooManyNodes));
        assert_eq!(fs.mkdir(ROOT_ID, "overflow"), Err(FsError::TooManyNodes));

        fs.remove(ids[10]).unwrap();
        let reused = fs.create_file(ROOT_ID, "overflow").unwrap();
        assert_eq!(reused, ids[10]);
        assert_eq!(fs.node_count(), MAX_NODES);
    }

    #[test]
    fn normalize_path_rules() {
        assert_eq!(normalize_path("/").unwrap(), "/");
        assert_eq!(normalize_path("/a/b/c").unwrap(), "/a/b/c");
        assert_eq!(normalize_path("/a").unwrap(), "/a");

        assert_eq!(normalize_path(""), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("a/b"), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("//"), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("/a//b"), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("/a/"), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("/a/./b"), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("/a/../b"), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("/.."), Err(FsError::InvalidPath));
        assert_eq!(normalize_path("/a\0b"), Err(FsError::InvalidPath));

        let long_segment = format!("/{}", "z".repeat(MAX_NAME_LEN + 1));
        assert_eq!(normalize_path(&long_segment), Err(FsError::NameTooLong));
        let max_segment = format!("/{}", "z".repeat(MAX_NAME_LEN));
        assert_eq!(normalize_path(&max_segment).unwrap(), max_segment);
    }

    #[test]
    fn rename_across_directories_and_collisions() {
        let mut fs = Vfs::new();
        let a = fs.mkdir(ROOT_ID, "a").unwrap();
        let b = fs.mkdir(ROOT_ID, "b").unwrap();
        let f = fs.create_file(a, "old").unwrap();
        fs.write_file(f, 0, b"data").unwrap();

        fs.rename(f, b, "new").unwrap();
        assert_eq!(fs.lookup(a, "old"), None);
        assert_eq!(fs.lookup(b, "new"), Some(f));
        assert_eq!(fs.read_file(f).unwrap(), b"data");
        assert_eq!(fs.parent(f).unwrap(), Some(b));

        // Same-name rename in same parent is a no-op.
        fs.rename(f, b, "new").unwrap();

        let other = fs.create_file(b, "taken").unwrap();
        assert_eq!(fs.rename(f, b, "taken"), Err(FsError::AlreadyExists));
        assert_eq!(fs.rename(f, b, "bad/name"), Err(FsError::InvalidPath));
        assert_eq!(fs.rename(other, f, "x"), Err(FsError::NotDirectory));

        // Rename in place and move directory.
        fs.rename(other, b, "renamed").unwrap();
        assert_eq!(fs.lookup(b, "renamed"), Some(other));
        fs.rename(a, b, "moved_a").unwrap();
        assert_eq!(fs.lookup(ROOT_ID, "a"), None);
        assert_eq!(fs.lookup(b, "moved_a"), Some(a));
    }

    #[test]
    fn rename_rejects_directory_cycle() {
        let mut fs = Vfs::new();
        let a = fs.mkdir(ROOT_ID, "a").unwrap();
        let b = fs.mkdir(a, "b").unwrap();
        let c = fs.mkdir(b, "c").unwrap();

        assert_eq!(fs.rename(a, a, "self"), Err(FsError::InvalidPath));
        assert_eq!(fs.rename(a, b, "into_b"), Err(FsError::InvalidPath));
        assert_eq!(fs.rename(a, c, "into_c"), Err(FsError::InvalidPath));
        assert_eq!(fs.lookup(ROOT_ID, "a"), Some(a));
        assert_eq!(fs.lookup(a, "b"), Some(b));
        assert_eq!(fs.lookup(b, "c"), Some(c));
    }

    #[test]
    fn write_exact_boundaries_and_error_display() {
        let mut fs = Vfs::new();
        let f = fs.create_file(ROOT_ID, "exact").unwrap();
        let data = vec![1u8; MAX_FILE_BYTES];
        fs.write_file(f, 0, &data).unwrap();
        assert_eq!(fs.read_file(f).unwrap().len(), MAX_FILE_BYTES);
        // Rewriting within the same range is allowed and does not change quota usage.
        fs.write_file(f, 0, &data).unwrap();
        assert_eq!(fs.total_bytes(), MAX_FILE_BYTES);

        assert_eq!(FsError::NotFound.to_string(), "node not found");
        assert_eq!(FsError::NotDirectory.to_string(), "not a directory");
        assert_eq!(FsError::IsDirectory.to_string(), "is a directory");
        assert_eq!(FsError::AlreadyExists.to_string(), "already exists");
        assert_eq!(FsError::NameTooLong.to_string(), "name too long");
        assert_eq!(FsError::TooManyNodes.to_string(), "too many nodes");
        assert_eq!(FsError::QuotaExceeded.to_string(), "storage quota exceeded");
        assert_eq!(FsError::InvalidPath.to_string(), "invalid path");
        assert_eq!(FsError::PermissionDenied.to_string(), "permission denied");
        assert_eq!(FsError::NotEmpty.to_string(), "directory not empty");
    }
}
