//! Concurrent, cancellable filesystem scanner.
//!
//! The scan runs on a small pool of worker threads. Directories are handed to
//! the workers through a queue; every worker owns the metadata of the entries
//! it reads and only takes the tree lock to publish a batch of children, which
//! keeps contention low even on a busy filesystem.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, RecvTimeoutError, Receiver, Sender};

use super::model::{
    NewChild, ScanTree, FLAG_BROKEN, FLAG_HARDLINK, FLAG_MOUNT, FLAG_PARTIAL, FLAG_SYMLINK, FLAG_UNREADABLE,
};

/// Knobs that control how a directory tree is walked.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Directory the scan starts from.
    pub root: PathBuf,
    /// Follow symlinks instead of recording them as leaf entries.
    pub follow_symlinks: bool,
    /// Descend into directories that live on a different filesystem.
    pub cross_devices: bool,
    /// Maximum depth below the root (`None` means unlimited).
    pub max_depth: Option<u16>,
    /// Include dot files in the results.
    pub hidden: bool,
    /// Number of worker threads.
    pub jobs: usize,
    /// Count apparent file lengths instead of allocated disk usage.
    pub apparent_size: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            root: PathBuf::from("."),
            follow_symlinks: false,
            cross_devices: false,
            max_depth: None,
            hidden: true,
            jobs: default_jobs(),
            apparent_size: false,
        }
    }
}

/// A conservative default that stays polite on small machines.
pub fn default_jobs() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1).clamp(1, 8))
        .unwrap_or(2)
}

/// Live progress counters, shared between the scanner and the UI.
#[derive(Debug, Default)]
pub struct ScanProgress {
    /// Directories that have been listed.
    pub dirs: AtomicU64,
    /// Files that have been seen.
    pub files: AtomicU64,
    /// Bytes accounted for so far.
    pub bytes: AtomicU64,
    /// Read errors encountered.
    pub errors: AtomicU64,
    /// Set once the scan has finished.
    pub finished: AtomicBool,
    /// Path of the directory currently being processed.
    pub current: Mutex<String>,
}

impl ScanProgress {
    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            dirs: self.dirs.load(Ordering::Relaxed),
            files: self.files.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            errors: self.errors.load(Ordering::Relaxed),
            finished: self.finished.load(Ordering::Relaxed),
            current: self.current.lock().map(|c| c.clone()).unwrap_or_default(),
        }
    }
}

/// Immutable view of the progress counters.
#[derive(Debug, Clone, Default)]
pub struct ProgressSnapshot {
    pub dirs: u64,
    pub files: u64,
    pub bytes: u64,
    pub errors: u64,
    pub finished: bool,
    pub current: String,
}

/// A directory queued for processing.
struct DirTask {
    id: u32,
    path: PathBuf,
    depth: u16,
}

/// Run a full scan and return the resulting tree.
///
/// The tree is handed in as a shared handle so that the interface can browse
/// partially scanned results while the scan is still running. Totals are
/// always recomputed before returning so that the tree is internally
/// consistent.
pub fn run_scan(
    options: ScanOptions,
    progress: Arc<ScanProgress>,
    cancel: Arc<AtomicBool>,
    tree: Arc<Mutex<ScanTree>>,
) -> Arc<Mutex<ScanTree>> {
    let started = Instant::now();

    {
        let mut guard = tree.lock().expect("tree lock poisoned");
        let root_meta = fs::symlink_metadata(&options.root).ok();
        let root_dev = root_meta.as_ref().map(|m| m.dev());
        if let Some(meta) = root_meta.as_ref() {
            guard.nodes[0].mtime = meta.modified().ok();
        }
        let _ = root_dev;
    }

    let (tx, rx) = unbounded::<DirTask>();
    let pending = Arc::new(AtomicU64::new(1));
    // (dev, ino) of followed symlinked directories and hard-linked files.
    let visited = Arc::new(Mutex::new(HashSet::<(u64, u64)>::new()));

    let root_dev = fs::symlink_metadata(&options.root).ok().map(|m| m.dev());

    let _ = tx.send(DirTask {
        id: 0,
        path: options.root.clone(),
        depth: 0,
    });

    let jobs = options.jobs.max(1);
    let mut handles = Vec::with_capacity(jobs);
    for _ in 0..jobs {
        let rx = rx.clone();
        let tx = tx.clone();
        let tree = Arc::clone(&tree);
        let pending = Arc::clone(&pending);
        let progress = Arc::clone(&progress);
        let cancel = Arc::clone(&cancel);
        let visited = Arc::clone(&visited);
        let options = options.clone();
        handles.push(std::thread::spawn(move || {
            worker_loop(
                rx,
                tx,
                tree,
                pending,
                progress,
                cancel,
                visited,
                &options,
                root_dev,
            );
        }));
    }
    // The original sender is dropped so the channel closes once every worker
    // has finished queuing work.
    drop(tx);
    for handle in handles {
        let _ = handle.join();
    }

    {
        let mut guard = tree.lock().expect("tree lock poisoned");
        guard.recompute();
        guard.duration = started.elapsed();
        guard.cancelled = cancel.load(Ordering::Relaxed);
    }
    progress.finished.store(true, Ordering::Relaxed);
    tree
}

/// Create the shared tree handle for a scan.
pub fn new_tree(root: &Path) -> Arc<Mutex<ScanTree>> {
    Arc::new(Mutex::new(ScanTree::new(root.to_path_buf())))
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    rx: Receiver<DirTask>,
    tx: Sender<DirTask>,
    tree: Arc<Mutex<ScanTree>>,
    pending: Arc<AtomicU64>,
    progress: Arc<ScanProgress>,
    cancel: Arc<AtomicBool>,
    visited: Arc<Mutex<HashSet<(u64, u64)>>>,
    options: &ScanOptions,
    root_dev: Option<u64>,
) {
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(task) => {
                process_directory(
                    &task,
                    &tx,
                    &tree,
                    &pending,
                    &progress,
                    &cancel,
                    &visited,
                    options,
                    root_dev,
                );
                // Release this task's slot. When it was the last one, every
                // other worker will observe an empty queue and stop.
                if pending.fetch_sub(1, Ordering::SeqCst) == 1 {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if pending.load(Ordering::SeqCst) == 0 {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_directory(
    task: &DirTask,
    tx: &Sender<DirTask>,
    tree: &Arc<Mutex<ScanTree>>,
    pending: &Arc<AtomicU64>,
    progress: &Arc<ScanProgress>,
    cancel: &Arc<AtomicBool>,
    visited: &Arc<Mutex<HashSet<(u64, u64)>>>,
    options: &ScanOptions,
    root_dev: Option<u64>,
) {
    progress.dirs.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut current) = progress.current.lock() {
        current.clear();
        current.push_str(&task.path.to_string_lossy());
    }

    let entries = match fs::read_dir(&task.path) {
        Ok(entries) => entries,
        Err(err) => {
            progress.errors.fetch_add(1, Ordering::Relaxed);
            let mut guard = tree.lock().expect("tree lock poisoned");
            guard.nodes[task.id as usize].flags |= FLAG_UNREADABLE;
            guard.push_issue(&task.path, err.to_string());
            guard.complete_dir(task.id);
            return;
        }
    };

    let mut discovered: Vec<NewChild> = Vec::new();
    for entry_result in entries {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let entry = match entry_result {
            Ok(entry) => entry,
            Err(err) => {
                progress.errors.fetch_add(1, Ordering::Relaxed);
                tree.lock()
                    .expect("tree lock poisoned")
                    .push_issue(&task.path, err.to_string());
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !options.hidden && name.starts_with('.') {
            continue;
        }
        let path = entry.path();

        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(err) => {
                progress.errors.fetch_add(1, Ordering::Relaxed);
                tree.lock()
                    .expect("tree lock poisoned")
                    .push_issue(&path, err.to_string());
                continue;
            }
        };

        let mut flags = 0u8;
        let mut is_dir = file_type.is_dir();
        let mut size = 0u64;
        let mut len = 0u64;
        let mut mtime = None;
        // (dev, ino) of a regular file with more than one hard link.
        let mut linked: Option<(u64, u64)> = None;

        if file_type.is_symlink() {
            flags |= FLAG_SYMLINK;
            if options.follow_symlinks {
                match fs::metadata(&path) {
                    Ok(target) => {
                        is_dir = target.is_dir();
                        (size, len) = sizes(&target, options.apparent_size);
                        mtime = target.modified().ok();
                        if target.is_file() && target.nlink() > 1 {
                            linked = Some((target.dev(), target.ino()));
                        }
                    }
                    Err(_) => {
                        flags |= FLAG_BROKEN;
                        if let Ok(link) = entry.metadata() {
                            (size, len) = sizes(&link, options.apparent_size);
                            mtime = link.modified().ok();
                        }
                    }
                }
            } else {
                // A symlink is a leaf entry: it is recorded with the size of
                // the link itself, never with the size of its target.
                match entry.metadata() {
                    Ok(meta) => {
                        (size, len) = sizes(&meta, options.apparent_size);
                        mtime = meta.modified().ok();
                    }
                    Err(err) => {
                        progress.errors.fetch_add(1, Ordering::Relaxed);
                        tree.lock()
                            .expect("tree lock poisoned")
                            .push_issue(&path, err.to_string());
                        continue;
                    }
                }
            }
        } else {
            match entry.metadata() {
                Ok(meta) => {
                    (size, len) = sizes(&meta, options.apparent_size);
                    mtime = meta.modified().ok();
                    if meta.is_file() && meta.nlink() > 1 {
                        linked = Some((meta.dev(), meta.ino()));
                    }
                }
                Err(err) => {
                    progress.errors.fetch_add(1, Ordering::Relaxed);
                    tree.lock()
                        .expect("tree lock poisoned")
                        .push_issue(&path, err.to_string());
                    continue;
                }
            }
        }

        let mut recurse = is_dir;
        if is_dir {
            // A directory's own entry size is not counted (see `Node::size`).
            size = 0;
        }

        if is_dir {
            // Never leave the selected root unless explicitly allowed.
            if let Some(root) = root_dev {
                if let Ok(meta) = fs::metadata(&path) {
                    if meta.dev() != root && !options.cross_devices {
                        flags |= FLAG_MOUNT | FLAG_PARTIAL;
                        recurse = false;
                    }
                }
            }
            if let Some(max_depth) = options.max_depth {
                if task.depth + 1 > max_depth {
                    flags |= FLAG_PARTIAL;
                    recurse = false;
                }
            }
            if flags & FLAG_SYMLINK != 0 && recurse {
                // Guard against symlink loops when following links.
                if let Ok(meta) = fs::metadata(&path) {
                    let key = (meta.dev(), meta.ino());
                    let mut seen = visited.lock().expect("visited lock poisoned");
                    if !seen.insert(key) {
                        flags |= FLAG_BROKEN;
                        recurse = false;
                    }
                }
            }
        }

        if let Some(key) = linked {
            // Count every inode once: later links are recorded with size 0.
            if !visited.lock().expect("visited lock poisoned").insert(key) {
                flags |= FLAG_HARDLINK;
                size = 0;
            }
        }

        if !is_dir {
            progress.files.fetch_add(1, Ordering::Relaxed);
            progress.bytes.fetch_add(size, Ordering::Relaxed);
        }

        discovered.push(NewChild {
            name,
            is_dir,
            flags,
            size,
            len,
            mtime,
            recurse,
        });
    }

    // Publish the batch under a single lock acquisition.
    let ids = {
        let mut guard = tree.lock().expect("tree lock poisoned");
        let ids = guard.add_children(task.id, discovered);
        let mut symlinks = 0usize;
        let mut mounts = 0usize;
        for id in &ids {
            let node = &guard.nodes[*id as usize];
            if node.is_symlink() {
                symlinks += 1;
            }
            if node.is_mount() {
                mounts += 1;
            }
        }
        guard.symlinks_skipped += symlinks;
        guard.mounts_skipped += mounts;
        ids
    };

    // Queue the sub-directories that still need to be walked.
    let to_queue: Vec<(u32, PathBuf)> = {
        let guard = tree.lock().expect("tree lock poisoned");
        ids.iter()
            .filter_map(|id| {
                let node = &guard.nodes[*id as usize];
                if !node.is_dir || node.flags & (FLAG_PARTIAL | FLAG_BROKEN) != 0 {
                    return None;
                }
                Some((*id, task.path.join(&node.name)))
            })
            .collect()
    };
    for (id, path) in to_queue {
        pending.fetch_add(1, Ordering::SeqCst);
        if tx
            .send(DirTask {
                id,
                path,
                depth: task.depth + 1,
            })
            .is_err()
        {
            pending.fetch_sub(1, Ordering::SeqCst);
            break;
        }
    }

    let mut guard = tree.lock().expect("tree lock poisoned");
    guard.complete_dir(task.id);
}

/// `(size, len)` of an entry: `size` is what the totals count (allocated
/// blocks unless `apparent` is set, like `du`), `len` the apparent length.
fn sizes(meta: &fs::Metadata, apparent: bool) -> (u64, u64) {
    let len = meta.len();
    if apparent {
        (len, len)
    } else {
        (meta.blocks() * 512, len)
    }
}

/// Resolve a possibly relative path into an absolute one without requiring it
/// to exist.
pub fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    }
}
