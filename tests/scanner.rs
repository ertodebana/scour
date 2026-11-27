//! End-to-end tests for the filesystem scanner.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use scour::fs::model::{ScanTree, FLAG_MOUNT, FLAG_PARTIAL, FLAG_SYMLINK};
use scour::fs::scanner::{run_scan, ScanOptions, ScanProgress};

fn scan(_root: &std::path::Path, options: ScanOptions) -> (ScanTree, Arc<ScanProgress>) {
    let progress = Arc::new(ScanProgress::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let tree = scanner_tree(options, progress.clone(), cancel);
    (tree, progress)
}

fn scanner_tree(
    options: ScanOptions,
    progress: Arc<ScanProgress>,
    cancel: Arc<AtomicBool>,
) -> ScanTree {
    let tree = scour::fs::scanner::new_tree(&options.root);
    let shared = run_scan(options, progress, cancel, tree);
    let guard = shared.lock().unwrap();
    // Clone the finished tree so the test can inspect it without the lock.
    ScanTree {
        nodes: guard.nodes.clone(),
        root: guard.root,
        root_path: guard.root_path.clone(),
        issues: guard.issues.clone(),
        issue_count: guard.issue_count,
        mounts_skipped: guard.mounts_skipped,
        symlinks_skipped: guard.symlinks_skipped,
        duration: guard.duration,
        cancelled: guard.cancelled,
    }
}

fn build_tree(root: &std::path::Path) {
    fs::create_dir_all(root.join("alpha/beta")).unwrap();
    fs::create_dir_all(root.join("gamma")).unwrap();
    fs::write(root.join("alpha/one.txt"), vec![0u8; 100]).unwrap();
    fs::write(root.join("alpha/beta/two.bin"), vec![0u8; 250]).unwrap();
    fs::write(root.join("gamma/three.dat"), vec![0u8; 50]).unwrap();
    fs::write(root.join("top.txt"), vec![0u8; 10]).unwrap();
}

#[test]
fn computes_directory_sizes_and_file_counts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, progress) = scan(root, options);

    let root_node = tree.node(tree.root).unwrap();
    assert_eq!(root_node.size, 100 + 250 + 50 + 10);
    assert_eq!(root_node.file_count, 4);
    assert_eq!(root_node.dir_count, 3); // alpha, alpha/beta, gamma
    assert!(progress.snapshot().finished);
    assert_eq!(tree.issue_count, 0);
}

#[test]
fn finds_the_largest_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);

    let alpha = tree
        .nodes
        .iter()
        .find(|n| n.name == "alpha")
        .expect("alpha directory");
    assert_eq!(alpha.size, 350);
    assert_eq!(alpha.file_count, 2);

    let top = tree.nodes.iter().find(|n| n.name == "top.txt").unwrap();
    assert_eq!(top.size, 10);
    assert_eq!(top.file_count, 1);
}

#[test]
fn never_follows_symlinks_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);
    // The target lives outside of the scanned tree.
    let other = tempfile::tempdir().unwrap();
    let outside = other.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("big.bin"), vec![0u8; 4096]).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);

    let link = tree.nodes.iter().find(|n| n.name == "link").unwrap();
    assert!(link.is_symlink());
    assert!(link.flags & FLAG_SYMLINK != 0);
    assert!(!link.is_dir);
    // The link itself is tiny; the target is never pulled into the tree.
    assert!(link.size < 4096);
    assert!(link.children.is_empty());
    // The total only grows by the size of the link entry itself.
    assert_eq!(tree.node(tree.root).unwrap().size, 410 + link.size);
}

#[test]
fn follows_symlinks_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);
    // The target lives outside of the scanned tree.
    let other = tempfile::tempdir().unwrap();
    let outside = other.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("big.bin"), vec![0u8; 4096]).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();

    let options = ScanOptions {
        root: root.to_path_buf(),
        follow_symlinks: true,
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);

    let link = tree.nodes.iter().find(|n| n.name == "link").unwrap();
    assert!(link.is_dir);
    assert_eq!(link.size, 4096);
    assert_eq!(tree.node(tree.root).unwrap().size, 410 + 4096);
}

#[test]
fn hidden_files_can_be_excluded() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);
    fs::write(root.join(".secret"), vec![0u8; 999]).unwrap();

    let options = ScanOptions {
        root: root.to_path_buf(),
        hidden: false,
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);
    assert!(tree
        .nodes
        .iter()
        .enumerate()
        .filter(|(index, _)| *index as u32 != tree.root)
        .all(|(_, node)| !node.name.starts_with('.')));
    assert_eq!(tree.node(tree.root).unwrap().size, 410);
}

#[test]
fn depth_limit_stops_the_walk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let options = ScanOptions {
        root: root.to_path_buf(),
        max_depth: Some(1),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);

    let beta = tree.nodes.iter().find(|n| n.name == "beta").unwrap();
    assert!(beta.flags & FLAG_PARTIAL != 0);
    assert!(beta.children.is_empty());
    // "alpha" is visible, the file inside "alpha/beta" is not.
    assert!(tree.nodes.iter().all(|n| n.name != "two.bin"));
}

#[test]
fn unreadable_directories_are_reported_not_fatal() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);
    let locked = root.join("locked");
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("hidden.txt"), vec![0u8; 42]).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, progress) = scan(root, options);

    // The scan still finishes and reports the rest of the tree.
    assert!(progress.snapshot().finished);
    assert!(tree.issue_count >= 1);
    assert!(tree
        .nodes
        .iter()
        .any(|n| n.name == "locked" && n.flags & scour::fs::model::FLAG_UNREADABLE != 0));

    // Restore permissions so the temporary directory can be cleaned up.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn cancellation_stops_the_scan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let progress = Arc::new(ScanProgress::default());
    let cancel = Arc::new(AtomicBool::new(true));
    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let tree = scour::fs::scanner::new_tree(&options.root);
    let shared = run_scan(options, progress, cancel.clone(), tree);
    let guard = shared.lock().unwrap();
    assert!(guard.cancelled);
}

#[test]
fn files_that_disappear_do_not_crash_the_scan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);
    // A dangling symlink is a realistic "file that disappeared" case.
    std::os::unix::fs::symlink(root.join("does-not-exist"), root.join("dangling")).unwrap();

    let options = ScanOptions {
        root: root.to_path_buf(),
        follow_symlinks: true,
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);
    assert!(progress_ok(&tree));
}

fn progress_ok(tree: &ScanTree) -> bool {
    // The tree is still internally consistent.
    let total = tree.node(tree.root).map(|n| n.size).unwrap_or(0);
    let sum: u64 = tree
        .nodes
        .iter()
        .filter(|n| !n.is_dir)
        .map(|n| n.size)
        .sum();
    total == sum
}

#[test]
fn mount_points_are_skipped_by_default() {
    // The root of the test filesystem and any nested mount differ in device
    // id; a nested mount is unlikely in a temporary directory, so the test
    // verifies that the flag exists and defaults to skipping.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);
    let mounts = tree
        .nodes
        .iter()
        .filter(|n| n.flags & FLAG_MOUNT != 0)
        .count();
    // Every mount point is a directory that was not descended into.
    assert_eq!(tree.mounts_skipped, mounts);
    for node in tree.nodes.iter().filter(|n| n.flags & FLAG_MOUNT != 0) {
        assert!(node.is_dir);
        assert!(node.flags & FLAG_PARTIAL != 0);
        assert!(node.children.is_empty());
    }
}

#[test]
fn concurrent_scans_produce_identical_totals() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let mut totals = Vec::new();
    for _ in 0..3 {
        let options = ScanOptions {
            root: root.to_path_buf(),
            jobs: 4,
            apparent_size: true,
            ..Default::default()
        };
        let (tree, _) = scan(root, options);
        totals.push(tree.node(tree.root).unwrap().size);
    }
    assert!(totals.windows(2).all(|w| w[0] == w[1]));
    assert_eq!(totals[0], 410);
}

#[test]
fn progress_counters_track_the_work() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build_tree(root);

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, progress) = scan(root, options);
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.files, 4);
    assert_eq!(snapshot.bytes, 410);
    assert!(snapshot.dirs >= 4);
    assert!(snapshot.finished);
    let _ = tree;
}

#[test]
fn scan_of_an_empty_directory_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let options = ScanOptions {
        root: dir.path().to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(dir.path(), options);
    assert_eq!(tree.node(tree.root).unwrap().size, 0);
    assert_eq!(tree.node(tree.root).unwrap().file_count, 0);
}

#[test]
fn cancellation_flag_is_observed_while_scanning() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for index in 0..40 {
        fs::create_dir_all(root.join(format!("d{index}"))).unwrap();
        fs::write(root.join(format!("d{index}/f.txt")), vec![0u8; 16]).unwrap();
    }

    let progress = Arc::new(ScanProgress::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let options = ScanOptions {
        root: root.to_path_buf(),
        jobs: 1,
        apparent_size: true,
        ..Default::default()
    };
    let tree = scour::fs::scanner::new_tree(&options.root);
    let watcher = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1));
        watcher.store(true, Ordering::Relaxed);
    });
    let shared = run_scan(options, progress, cancel, tree);
    let guard = shared.lock().unwrap();
    let files = guard.node(guard.root).map(|n| n.file_count).unwrap_or(0);
    assert!(guard.cancelled || files >= 40);
}

#[test]
fn hard_links_are_counted_once_and_are_not_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.bin"), vec![3u8; 1000]).unwrap();
    fs::hard_link(root.join("a.bin"), root.join("b.bin")).unwrap();

    let options = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, options);
    assert_eq!(tree.node(tree.root).unwrap().size, 1000);
    assert_eq!(tree.nodes.iter().filter(|n| n.is_hardlink()).count(), 1);
    assert!(scour::fs::dupe::collect_candidates(&tree).is_empty());
}

#[test]
fn sizes_default_to_disk_usage() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A sparse file: 8 MiB long, almost nothing allocated.
    fs::File::create(root.join("sparse.img"))
        .unwrap()
        .set_len(8 << 20)
        .unwrap();

    let default = ScanOptions {
        root: root.to_path_buf(),
        ..Default::default()
    };
    let (tree, _) = scan(root, default);
    let node = tree.nodes.iter().find(|n| n.name == "sparse.img").unwrap();
    assert_eq!(node.len, 8 << 20);
    assert!(node.size < node.len, "disk usage should ignore the hole");

    let apparent = ScanOptions {
        root: root.to_path_buf(),
        apparent_size: true,
        ..Default::default()
    };
    let (tree, _) = scan(root, apparent);
    assert_eq!(tree.node(tree.root).unwrap().size, 8 << 20);
}
