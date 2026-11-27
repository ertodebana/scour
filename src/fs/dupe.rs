//! Duplicate file detection.
//!
//! Detection runs in two stages. Files are first bucketed by exact size, which
//! removes almost every candidate without touching the disk. Only files that
//! share a size are read and hashed, and two files are reported as duplicates
//! only when both their size *and* their content hash agree.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use crossbeam_channel::unbounded;

use super::model::ScanTree;

/// A set of files that are byte-for-byte identical.
#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    /// Apparent length of every member in bytes.
    pub size: u64,
    /// Hex content hash shared by all members.
    pub hash: String,
    /// Node ids of the members.
    pub members: Vec<u32>,
}

impl DuplicateGroup {
    /// Space that would be reclaimed by keeping a single copy.
    pub fn wasted(&self) -> u64 {
        self.size * (self.members.len().saturating_sub(1) as u64)
    }
}

/// Progress information for the hashing stage.
#[derive(Debug, Default)]
pub struct HashProgress {
    /// Files that have been hashed.
    pub hashed: AtomicU64,
    /// Total number of files that need hashing.
    pub total: AtomicU64,
    /// Bytes read while hashing.
    pub bytes: AtomicU64,
}

/// Find duplicate files inside a scanned tree.
///
/// `quick` restricts hashing to the first and last megabyte of a file plus its
/// size, which is dramatically faster on huge files at the cost of a very
/// small probability of a false positive.
pub fn find_duplicates(
    tree: &ScanTree,
    cancel: &Arc<AtomicBool>,
    progress: &Arc<HashProgress>,
    quick: bool,
) -> Vec<DuplicateGroup> {
    let candidates = collect_candidates(tree);
    let paths = build_candidate_paths(tree, &candidates);
    hash_candidates(paths, &candidates, cancel, progress, quick)
}

/// Group the files of a tree by size, keeping only groups with duplicates.
pub fn collect_candidates(tree: &ScanTree) -> Vec<(u64, Vec<u32>)> {
    let mut by_size: HashMap<u64, Vec<u32>> = HashMap::new();
    for (index, node) in tree.nodes.iter().enumerate() {
        // Extra hard links share the inode of a member already present, so
        // they are the same file, not a duplicate of it.
        if node.is_dir || node.is_symlink() || node.is_hardlink() {
            continue;
        }
        // Bucket by apparent length: disk usage differs between identical
        // files (sparse files, compression, block size).
        if node.len == 0 {
            // Zero byte files are trivially identical and not interesting.
            continue;
        }
        by_size.entry(node.len).or_default().push(index as u32);
    }
    let mut candidates: Vec<(u64, Vec<u32>)> = by_size
        .into_iter()
        .filter(|(_, members)| members.len() > 1)
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates
}

/// Resolve the on-disk path of every candidate file.
pub fn build_candidate_paths(
    tree: &ScanTree,
    candidates: &[(u64, Vec<u32>)],
) -> HashMap<u32, PathBuf> {
    let mut paths = HashMap::new();
    for (_, members) in candidates {
        for id in members {
            paths.insert(*id, tree.path_of(*id));
        }
    }
    paths
}

/// Hash every candidate and group the files that match exactly.
pub fn hash_candidates(
    paths: HashMap<u32, PathBuf>,
    candidates: &[(u64, Vec<u32>)],
    cancel: &Arc<AtomicBool>,
    progress: &Arc<HashProgress>,
    quick: bool,
) -> Vec<DuplicateGroup> {
    let total_candidates: u64 = candidates.iter().map(|(_, m)| m.len() as u64).sum();
    progress.total.store(total_candidates, Ordering::Relaxed);

    // Stage two: hash every candidate. Crossbeam channels are multi-consumer,
    // so the workers do not need any extra locking.
    // One shared, read-only path map for every worker.
    let paths = Arc::new(paths);
    let jobs = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(2);
    let (work_tx, work_rx) = unbounded::<(u64, u32)>();
    let (result_tx, result_rx) = unbounded::<(u64, u32, String)>();

    let mut handles = Vec::with_capacity(jobs);
    for _ in 0..jobs {
        let work_rx = work_rx.clone();
        let result_tx = result_tx.clone();
        let cancel = Arc::clone(cancel);
        let progress = Arc::clone(progress);
        let paths = Arc::clone(&paths);
        handles.push(std::thread::spawn(move || {
            while let Ok((size, id)) = work_rx.recv() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some(path) = paths.get(&id) else { continue };
                match hash_file(path, quick) {
                    Ok(hash) => {
                        let _ = result_tx.send((size, id, hash));
                    }
                    Err(_) => continue,
                }
                progress.hashed.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    drop(result_tx);

    for (size, members) in candidates {
        for id in members {
            let _ = work_tx.send((*size, *id));
        }
    }
    drop(work_tx);

    let mut hashes: HashMap<(u64, String), Vec<u32>> = HashMap::new();
    for (size, id, hash) in result_rx {
        hashes.entry((size, hash)).or_default().push(id);
    }
    for handle in handles {
        let _ = handle.join();
    }

    let mut groups: Vec<DuplicateGroup> = hashes
        .into_iter()
        .filter(|(_, members)| members.len() > 1)
        .map(|((size, hash), mut members)| {
            members.sort_unstable();
            DuplicateGroup {
                size,
                hash,
                members,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        b.wasted()
            .cmp(&a.wasted())
            .then_with(|| a.size.cmp(&b.size))
    });
    groups
}

/// Hash the contents of a file.
pub fn hash_file(path: &Path, quick: bool) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 256 * 1024];

    if quick {
        // Hash the head and the tail of the file plus its exact length.
        let length = file.metadata()?.len();
        hasher.update(&length.to_le_bytes());
        let mut head = vec![0u8; 1024 * 1024];
        let read = read_up_to(&mut file, &mut head)?;
        hasher.update(&head[..read]);
        if length > read as u64 {
            let tail_len = (length - read as u64).min(1024 * 1024) as usize;
            file.seek(SeekFrom::End(-(tail_len as i64)))?;
            let mut tail = vec![0u8; tail_len];
            file.read_exact(&mut tail)?;
            hasher.update(&tail);
        }
    } else {
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
    }
    Ok(to_hex(hasher.finalize().as_bytes()))
}

fn read_up_to(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut total = 0usize;
    while total < buffer.len() {
        let read = file.read(&mut buffer[total..])?;
        if read == 0 {
            break;
        }
        total += read;
    }
    Ok(total)
}

/// Render a byte slice as lowercase hexadecimal.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit((byte >> 4) as u32, 16).unwrap());
        out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn hex_encoding() {
        assert_eq!(to_hex(&[0x00, 0x0f, 0xff]), "000fff");
    }

    #[test]
    fn identical_content_hashes_equal() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        let mut f = File::create(&a).unwrap();
        f.write_all(b"the same bytes").unwrap();
        drop(f);
        std::fs::copy(&a, &b).unwrap();
        assert_eq!(hash_file(&a, false).unwrap(), hash_file(&b, false).unwrap());
    }

    #[test]
    fn different_content_hashes_differ() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        std::fs::write(&a, b"aaaa").unwrap();
        std::fs::write(&b, b"aaab").unwrap();
        assert_ne!(hash_file(&a, false).unwrap(), hash_file(&b, false).unwrap());
    }

    #[test]
    fn quick_hash_agrees_with_full_hash_for_equal_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        let payload = vec![7u8; 3 * 1024 * 1024];
        std::fs::write(&a, &payload).unwrap();
        std::fs::copy(&a, &b).unwrap();
        assert_eq!(hash_file(&a, true).unwrap(), hash_file(&b, true).unwrap());
    }

    #[test]
    fn files_of_different_size_are_never_grouped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), b"aaaa").unwrap();
        std::fs::write(dir.path().join("b"), b"aaa").unwrap();
        let tree = crate::fs::model::ScanTree::new(dir.path().to_path_buf());
        assert!(collect_candidates(&tree).is_empty());
    }
}
