//! In-memory representation of a scanned directory tree.
//!
//! Nodes live in a flat arena (`Vec<Node>`) so that large scans do not pay the
//! cost of one heap allocation per directory. Paths are reconstructed on demand
//! by walking the parent chain, which keeps memory proportional to the number
//! of entries rather than to the total length of every path.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Node is a symbolic link that was recorded but never followed.
pub const FLAG_SYMLINK: u8 = 1 << 0;
/// Node is a mount point that was deliberately not descended into.
pub const FLAG_MOUNT: u8 = 1 << 1;
/// Node could not be read (permissions, I/O error, ...).
pub const FLAG_UNREADABLE: u8 = 1 << 2;
/// Node is the root of the scan.
pub const FLAG_ROOT: u8 = 1 << 3;
/// Node was skipped because it is a broken symlink.
pub const FLAG_BROKEN: u8 = 1 << 4;
/// Directory whose contents were deliberately not scanned (mount point,
/// depth limit or a symlink that was not followed).
pub const FLAG_PARTIAL: u8 = 1 << 5;
/// Entry that was cleaned up during this session and no longer exists.
pub const FLAG_REMOVED: u8 = 1 << 6;
/// Hard link to an inode that was already counted elsewhere in the tree; its
/// size is recorded as zero so every inode is counted once.
pub const FLAG_HARDLINK: u8 = 1 << 7;

/// A single filesystem entry (file, directory or symlink).
#[derive(Debug, Clone)]
pub struct Node {
    /// Index of the parent directory, `None` for the root.
    pub parent: Option<u32>,
    /// File name without any directory component.
    pub name: String,
    /// Whether the entry is a directory.
    pub is_dir: bool,
    /// Bitwise combination of the `FLAG_*` constants.
    pub flags: u8,
    /// File size in bytes; for directories this is the recursive total of
    /// their contents. A directory's own entry size is never counted, both
    /// while scanning and in [`ScanTree::recompute`].
    pub size: u64,
    /// Apparent length in bytes (`st_size`), independent of the size mode.
    /// Duplicate detection compares files by this value.
    pub len: u64,
    /// Number of regular files in this subtree (1 for a file node).
    pub file_count: u64,
    /// Number of descendant directories.
    pub dir_count: u64,
    /// Last modification time, if the platform provided one.
    pub mtime: Option<SystemTime>,
    /// Depth below the scan root.
    pub depth: u16,
    /// Child node ids (empty for non-directories).
    pub children: Vec<u32>,
    // --- scanning bookkeeping -------------------------------------------------
    /// Number of sub-directories that have not finished yet.
    pub pending_dirs: u32,
    /// Whether the directory listing has been fully read.
    pub reading_done: bool,
    /// Whether the subtree has been folded into the parent totals.
    pub finalized: bool,
}

impl Node {
    pub fn is_symlink(&self) -> bool {
        self.flags & FLAG_SYMLINK != 0
    }

    pub fn is_mount(&self) -> bool {
        self.flags & FLAG_MOUNT != 0
    }

    pub fn is_unreadable(&self) -> bool {
        self.flags & FLAG_UNREADABLE != 0
    }

    pub fn is_broken(&self) -> bool {
        self.flags & FLAG_BROKEN != 0
    }

    /// True when the contents of this directory were not scanned.
    pub fn is_partial(&self) -> bool {
        self.flags & FLAG_PARTIAL != 0
    }

    /// True for an extra hard link of an inode counted elsewhere.
    pub fn is_hardlink(&self) -> bool {
        self.flags & FLAG_HARDLINK != 0
    }

    /// True when the entry was cleaned up and no longer exists on disk.
    pub fn is_removed(&self) -> bool {
        self.flags & FLAG_REMOVED != 0
    }
}

/// A problem encountered while scanning.
#[derive(Debug, Clone)]
pub struct ScanIssue {
    pub path: String,
    pub message: String,
}

/// Summary of the whole scan.
#[derive(Debug, Clone, Default)]
pub struct ScanTree {
    /// Flat arena of every discovered entry.
    pub nodes: Vec<Node>,
    /// Id of the root node (always `0`).
    pub root: u32,
    /// The path the scan was started from.
    pub root_path: PathBuf,
    /// Recoverable problems, capped in number.
    pub issues: Vec<ScanIssue>,
    /// Total number of problems encountered, including the ones not retained.
    pub issue_count: usize,
    /// Number of mount points that were not descended into.
    pub mounts_skipped: usize,
    /// Number of symlinks that were recorded but not followed.
    pub symlinks_skipped: usize,
    /// Wall clock duration of the scan.
    pub duration: Duration,
    /// Whether the scan was cancelled before finishing.
    pub cancelled: bool,
}

/// Maximum number of individual issues kept in memory for display.
const MAX_RETAINED_ISSUES: usize = 256;

impl ScanTree {
    pub fn new(root_path: PathBuf) -> Self {
        let name = root_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root_path.to_string_lossy().into_owned());
        let root = Node {
            parent: None,
            name,
            is_dir: true,
            flags: FLAG_ROOT,
            size: 0,
            len: 0,
            file_count: 0,
            dir_count: 0,
            mtime: None,
            depth: 0,
            children: Vec::new(),
            pending_dirs: 0,
            reading_done: false,
            finalized: false,
        };
        ScanTree {
            nodes: vec![root],
            root: 0,
            root_path,
            issues: Vec::new(),
            issue_count: 0,
            mounts_skipped: 0,
            symlinks_skipped: 0,
            duration: Duration::default(),
            cancelled: false,
        }
    }

    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Full path of a node, reconstructed by walking up to the root.
    pub fn path_of(&self, id: u32) -> PathBuf {
        if id == self.root {
            return self.root_path.clone();
        }
        let mut parts: Vec<&str> = Vec::new();
        let mut current = id;
        while current != self.root {
            let Some(node) = self.nodes.get(current as usize) else {
                break;
            };
            parts.push(node.name.as_str());
            match node.parent {
                Some(parent) => current = parent,
                None => break,
            }
        }
        parts.reverse();
        let mut path = self.root_path.clone();
        for part in parts {
            path.push(part);
        }
        path
    }

    /// Path relative to the scan root, using `/` separators for display.
    pub fn relative_path_of(&self, id: u32) -> String {
        if id == self.root {
            return ".".to_string();
        }
        let mut parts: Vec<&str> = Vec::new();
        let mut current = id;
        while current != self.root {
            let Some(node) = self.nodes.get(current as usize) else {
                break;
            };
            parts.push(node.name.as_str());
            match node.parent {
                Some(parent) => current = parent,
                None => break,
            }
        }
        parts.reverse();
        parts.join("/")
    }

    /// Ids of every node in the tree (breadth first).
    pub fn all_ids(&self) -> Vec<u32> {
        (0..self.nodes.len() as u32).collect()
    }

    /// Record a recoverable problem, keeping only a bounded number of them.
    pub fn push_issue(&mut self, path: &Path, message: String) {
        self.issue_count += 1;
        if self.issues.len() < MAX_RETAINED_ISSUES {
            self.issues.push(ScanIssue {
                path: path.to_string_lossy().into_owned(),
                message,
            });
        }
    }

    /// Append child nodes to `parent` and return their ids.
    ///
    /// `children` carries the freshly read directory entries; the returned ids
    /// are in the same order as the input.
    pub fn add_children(&mut self, parent: u32, children: Vec<NewChild>) -> Vec<u32> {
        if children.is_empty() {
            return Vec::new();
        }
        let parent_depth = self.nodes[parent as usize].depth + 1;
        let mut ids = Vec::with_capacity(children.len());
        for child in children {
            let id = self.nodes.len() as u32;
            let is_dir = child.is_dir;
            let recurse = child.recurse;
            self.nodes.push(Node {
                parent: Some(parent),
                name: child.name,
                is_dir,
                flags: child.flags,
                // Directories start empty: only their contents count.
                size: if is_dir { 0 } else { child.size },
                len: child.len,
                file_count: if is_dir { 0 } else { 1 },
                dir_count: 0,
                mtime: child.mtime,
                depth: parent_depth,
                children: Vec::new(),
                pending_dirs: 0,
                reading_done: !is_dir || !recurse,
                finalized: !is_dir || !recurse,
            });
            if is_dir {
                if recurse {
                    // Directories that will be descended into hold the parent
                    // open until their subtree is complete.
                    self.nodes[parent as usize].pending_dirs += 1;
                } else {
                    // Never descended into, so it is final right away.
                    self.nodes[parent as usize].dir_count += 1;
                }
            } else {
                // Regular files contribute to the parent immediately so that
                // running totals stay correct while the scan is in flight.
                self.nodes[parent as usize].size += child.size;
                self.nodes[parent as usize].file_count += 1;
            }
            self.nodes[parent as usize].children.push(id);
            ids.push(id);
        }
        ids
    }

    /// Mark a directory as fully read and fold finished subtrees upwards.
    pub fn complete_dir(&mut self, id: u32) {
        let Some(node) = self.nodes.get_mut(id as usize) else {
            return;
        };
        if !node.is_dir {
            return;
        }
        node.reading_done = true;
        self.propagate(id);
    }

    /// Fold a completed subtree into its ancestors.
    fn propagate(&mut self, id: u32) {
        let mut current = id;
        loop {
            let Some(node) = self.nodes.get(current as usize) else {
                return;
            };
            if node.finalized || !node.reading_done || node.pending_dirs > 0 {
                return;
            }
            let size = node.size;
            let files = node.file_count;
            let dirs = node.dir_count;
            self.nodes[current as usize].finalized = true;
            let Some(parent) = self.nodes[current as usize].parent else {
                return;
            };
            {
                let p = &mut self.nodes[parent as usize];
                p.size += size;
                p.file_count += files;
                p.dir_count += dirs + 1;
                p.pending_dirs = p.pending_dirs.saturating_sub(1);
            }
            current = parent;
        }
    }

    /// Mark an entry as removed and drop its contribution to the totals.
    pub fn remove_entry(&mut self, id: u32) {
        let Some(node) = self.nodes.get_mut(id as usize) else {
            return;
        };
        node.flags |= FLAG_REMOVED;
        node.size = 0;
        node.file_count = 0;
        node.dir_count = 0;
        node.children.clear();
    }

    /// Recompute every aggregate bottom-up.
    ///
    /// This is the authoritative pass: it repairs totals when a scan was
    /// cancelled or when a directory disappeared mid-scan.
    pub fn recompute(&mut self) {
        for id in (0..self.nodes.len() as u32).rev() {
            if !self.nodes[id as usize].is_dir {
                continue;
            }
            let children = self.nodes[id as usize].children.clone();
            let mut size = 0u64;
            let mut files = 0u64;
            let mut dirs = 0u64;
            for child in children {
                let Some(node) = self.nodes.get(child as usize) else {
                    continue;
                };
                if node.is_removed() {
                    continue;
                }
                size += node.size;
                files += node.file_count;
                if node.is_dir {
                    dirs += node.dir_count + 1;
                }
            }
            let node = &mut self.nodes[id as usize];
            node.size = size;
            node.file_count = files;
            node.dir_count = dirs;
        }
    }
}

/// A freshly discovered directory entry, before it becomes a [`Node`].
#[derive(Debug, Clone)]
pub struct NewChild {
    pub name: String,
    pub is_dir: bool,
    pub flags: u8,
    /// Size counted in the totals (disk usage or apparent length).
    pub size: u64,
    /// Apparent length in bytes.
    pub len: u64,
    pub mtime: Option<SystemTime>,
    /// Whether the scanner will descend into this entry.
    pub recurse: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Root with two children: the file `a.txt` (10 bytes) and the
    /// directory `sub`. Returns the ids of both children.
    fn tree_with_children() -> (ScanTree, u32, u32) {
        let mut tree = ScanTree::new(PathBuf::from("/tmp/root"));
        let ids = tree.add_children(
            0,
            vec![
                NewChild {
                    name: "a.txt".into(),
                    is_dir: false,
                    flags: 0,
                    size: 10,
                    len: 10,
                    mtime: None,
                    recurse: false,
                },
                NewChild {
                    name: "sub".into(),
                    is_dir: true,
                    flags: 0,
                    size: 0,
                    len: 0,
                    mtime: None,
                    recurse: true,
                },
            ],
        );
        let file = ids[0];
        let dir = ids[1];
        (tree, file, dir)
    }

    #[test]
    fn paths_are_reconstructed_from_parents() {
        let (mut tree, _, dir) = tree_with_children();
        let ids = tree.add_children(
            dir,
            vec![NewChild {
                name: "deep.bin".into(),
                is_dir: false,
                flags: 0,
                size: 5,
                len: 5,
                mtime: None,
                recurse: false,
            }],
        );
        let deep = ids[0];
        assert_eq!(tree.path_of(deep), PathBuf::from("/tmp/root/sub/deep.bin"));
        assert_eq!(tree.relative_path_of(deep), "sub/deep.bin");
        assert_eq!(tree.relative_path_of(tree.root), ".");
        assert_eq!(tree.path_of(tree.root), PathBuf::from("/tmp/root"));
    }

    #[test]
    fn sizes_aggregate_up_the_tree() {
        let (mut tree, _, dir) = tree_with_children();
        // "a.txt" is 10 bytes, "sub" holds a 5 byte file.
        let deep = tree.add_children(
            dir,
            vec![NewChild {
                name: "deep.bin".into(),
                is_dir: false,
                flags: 0,
                size: 5,
                len: 5,
                mtime: None,
                recurse: false,
            }],
        );
        tree.complete_dir(dir);
        tree.recompute();

        assert_eq!(tree.node(dir).unwrap().size, 5);
        assert_eq!(tree.node(tree.root).unwrap().size, 15);
        assert_eq!(tree.node(tree.root).unwrap().file_count, 2);
        assert_eq!(tree.node(tree.root).unwrap().dir_count, 1);
        assert_eq!(tree.node(deep[0]).unwrap().file_count, 1);
    }

    #[test]
    fn recompute_is_idempotent() {
        let (mut tree, _, dir) = tree_with_children();
        tree.add_children(
            dir,
            vec![NewChild {
                name: "deep.bin".into(),
                is_dir: false,
                flags: 0,
                size: 5,
                len: 5,
                mtime: None,
                recurse: false,
            }],
        );
        tree.complete_dir(dir);
        tree.recompute();
        let once = tree.node(tree.root).unwrap().size;
        tree.recompute();
        assert_eq!(tree.node(tree.root).unwrap().size, once);
    }

    #[test]
    fn live_totals_match_recompute() {
        let mut tree = ScanTree::new(PathBuf::from("/tmp/root"));
        let ids = tree.add_children(
            0,
            vec![
                NewChild { name: "f".into(), is_dir: false, flags: 0, size: 7, len: 7, mtime: None, recurse: false },
                NewChild { name: "d".into(), is_dir: true, flags: 0, size: 4096, len: 4096, mtime: None, recurse: true },
                NewChild { name: "p".into(), is_dir: true, flags: 0, size: 4096, len: 4096, mtime: None, recurse: false },
            ],
        );
        tree.add_children(
            ids[1],
            vec![NewChild { name: "g".into(), is_dir: false, flags: 0, size: 5, len: 5, mtime: None, recurse: false }],
        );
        tree.complete_dir(ids[1]);
        tree.complete_dir(0);
        let live: Vec<(u64, u64, u64)> =
            tree.nodes.iter().map(|n| (n.size, n.file_count, n.dir_count)).collect();
        tree.recompute();
        let recomputed: Vec<(u64, u64, u64)> =
            tree.nodes.iter().map(|n| (n.size, n.file_count, n.dir_count)).collect();
        assert_eq!(live, recomputed);
        assert_eq!(tree.node(0).unwrap().size, 12);
    }

    #[test]
    fn issues_are_capped_but_counted() {
        let mut tree = ScanTree::new(PathBuf::from("/tmp/root"));
        for i in 0..MAX_RETAINED_ISSUES + 10 {
            tree.push_issue(Path::new("/x"), format!("err {i}"));
        }
        assert_eq!(tree.issues.len(), MAX_RETAINED_ISSUES);
        assert_eq!(tree.issue_count, MAX_RETAINED_ISSUES + 10);
    }
}

#[cfg(test)]
mod removal_tests {
    use super::*;

    #[test]
    fn removing_an_entry_shrinks_the_totals() {
        let mut tree = ScanTree::new(PathBuf::from("/tmp/root"));
        let ids = tree.add_children(
            0,
            vec![
                NewChild { name: "big.bin".into(), is_dir: false, flags: 0, size: 500, len: 500, mtime: None, recurse: false },
                NewChild { name: "small.bin".into(), is_dir: false, flags: 0, size: 100, len: 100, mtime: None, recurse: false },
            ],
        );
        tree.complete_dir(0);
        tree.recompute();
        assert_eq!(tree.node(0).unwrap().size, 600);
        assert_eq!(tree.node(0).unwrap().file_count, 2);

        tree.remove_entry(ids[0]);
        tree.recompute();
        assert_eq!(tree.node(0).unwrap().size, 100);
        assert_eq!(tree.node(0).unwrap().file_count, 1);
        assert!(tree.node(ids[0]).unwrap().is_removed());
    }
}
