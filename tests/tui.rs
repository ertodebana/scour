//! Rendering tests: the interface must draw real content, not an empty frame.

use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use clap::Parser;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use scour::app::{App, Phase};
use scour::cli::{Cli, Config, Settings};
use scour::fs::scanner::{self, ScanOptions};
use scour::ui;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("documents/reports")).unwrap();
    fs::create_dir_all(root.join("media/old-clips")).unwrap();
    fs::create_dir_all(root.join("empty")).unwrap();
    fs::write(root.join("documents/reports/q1.pdf"), vec![0u8; 4096]).unwrap();
    fs::write(root.join("documents/notes.txt"), vec![0u8; 512]).unwrap();
    fs::write(root.join("media/old-clips/clip.mkv"), vec![0u8; 8192]).unwrap();
    fs::write(root.join("readme.md"), vec![0u8; 64]).unwrap();
    fs::write(root.join("archive.tar.gz"), vec![0u8; 2048]).unwrap();
    dir
}

fn scanned_app(root: &std::path::Path) -> App {
    let cli = Cli::try_parse_from(["scour", root.to_str().unwrap()]).unwrap();
    let settings = Settings::resolve(&cli, &Config::default()).unwrap();
    let mut app = App::new(settings);

    let options = ScanOptions {
        root: root.to_path_buf(),
        ..Default::default()
    };
    let progress = Arc::new(scanner::ScanProgress::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let tree = scanner::new_tree(&options.root);
    let tree = scanner::run_scan(options, progress, cancel, tree);
    app.tree = tree;
    app.phase = Phase::Ready;
    app.tree_version += 1;
    app.refresh();
    app
}

fn render(app: &mut App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        let mut line = String::new();
        for x in 0..width {
            line.push_str(buffer[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[test]
fn explorer_shows_the_scanned_tree() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    let screen = render(&mut app, 120, 30);

    assert!(screen.contains("SCOUR"), "header missing:\n{screen}");
    assert!(screen.contains("find what's buried"), "tagline missing");
    assert!(screen.contains("documents"), "directory missing:\n{screen}");
    assert!(screen.contains("readme.md"), "file missing:\n{screen}");
    assert!(screen.contains("KiB"), "size column missing:\n{screen}");
    assert!(screen.contains("navigate"), "help bar missing:\n{screen}");
}

#[test]
fn every_view_renders_without_panicking() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    for view in scour::views::View::all() {
        app.set_view(*view);
        let screen = render(&mut app, 140, 40);
        assert!(!screen.trim().is_empty(), "{view:?} rendered nothing");
        assert!(screen.contains("SCOUR"), "{view:?} lost the header");
    }
}

#[test]
fn narrow_terminals_still_render() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    for (width, height) in [(40u16, 12u16), (60, 20), (80, 24), (200, 60)] {
        let screen = render(&mut app, width, height);
        assert!(screen.contains("SCOUR"), "header lost at {width}x{height}");
    }
}

#[test]
fn the_treemap_draws_cells() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    app.set_view(scour::views::View::Treemap);
    let screen = render(&mut app, 140, 40);
    assert!(screen.contains("documents"), "treemap cell labels missing:\n{screen}");
}

#[test]
fn the_cleanup_dialog_lists_marked_entries() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    app.set_view(scour::views::View::LargestFiles);
    app.cursor = 0;
    app.toggle_mark();
    app.open_cleanup();
    let screen = render(&mut app, 140, 40);
    assert!(screen.contains("Cleanup"), "cleanup dialog missing:\n{screen}");
    assert!(screen.contains("Move to trash"), "reversible action missing");
    assert!(screen.contains("Delete permanently"), "irreversible action missing");
}

#[test]
fn the_help_overlay_lists_shortcuts() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    app.mode = scour::app::Mode::Help;
    let screen = render(&mut app, 140, 44);
    assert!(screen.contains("NAVIGATION"), "help sections missing:\n{screen}");
    assert!(screen.contains("largest files"), "help entries missing");
}

#[test]
fn search_filters_the_visible_rows() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    let before = app.rows.len();
    app.search = "readme".to_string();
    app.rows_dirty = true;
    app.rebuild_rows();
    assert!(app.rows.len() < before);
    assert_eq!(app.rows.len(), 1);
    assert_eq!(app.rows[0].label, "readme.md");
}

#[test]
fn filters_reject_small_files() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    app.filters.min_size = Some(1024);
    app.rows_dirty = true;
    app.rebuild_rows();
    assert!(app.rows.iter().all(|row| row.size >= 1024));
    assert!(!app.rows.is_empty());
}

#[test]
fn duplicate_detection_groups_identical_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("one.bin"), vec![1u8; 128]).unwrap();
    fs::write(root.join("two.bin"), vec![1u8; 128]).unwrap();
    fs::write(root.join("three.bin"), vec![2u8; 128]).unwrap();

    let app = scanned_app(root);
    let candidates = scour::fs::dupe::collect_candidates(&app.tree.lock().unwrap());
    assert_eq!(candidates.len(), 1);
    let paths = scour::fs::dupe::build_candidate_paths(&app.tree.lock().unwrap(), &candidates);
    let groups = scour::fs::dupe::hash_candidates(
        &paths,
        &candidates,
        &Arc::new(AtomicBool::new(false)),
        &Arc::new(scour::fs::dupe::HashProgress::default()),
        false,
    );
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].members.len(), 2);
    assert_eq!(groups[0].wasted(), 128);
}

#[test]
fn cleanup_updates_the_tree_totals() {
    let dir = fixture();
    let mut app = scanned_app(dir.path());
    let trash = dir.path().join("trash");
    app.settings.trash_dir = trash.clone();

    let before = app.tree.lock().unwrap().node(0).unwrap().size;
    let files_before = app.tree.lock().unwrap().node(0).unwrap().file_count;
    assert!(before > 0);

    app.set_view(scour::views::View::LargestFiles);
    app.cursor = 0;
    app.toggle_mark();
    let marked = app.marked.iter().copied().collect::<Vec<_>>();
    assert_eq!(marked.len(), 1);

    let mut rx = app.rx.take().unwrap();
    app.run_cleanup(&marked, false);
    // The I/O runs on a worker; the tree only changes when its result is
    // handled on the UI side.
    assert!(app.cleanup_running);
    assert!(!app.tree.lock().unwrap().node(marked[0]).unwrap().is_removed());
    wait_for(&mut app, &mut rx);
    assert!(!app.cleanup_running);

    let tree = app.tree.lock().unwrap();
    let root = tree.node(0).unwrap();
    assert!(root.size < before, "total did not shrink: {} -> {}", before, root.size);
    assert!(root.file_count < files_before);
    assert!(tree.node(marked[0]).unwrap().is_removed());
    drop(tree);

    // The entry really moved into the trash.
    assert!(trash.join("files").exists());
    assert!(trash.join("files").join("clip.mkv").exists());
}

fn app_with_duplicates(root: &std::path::Path) -> App {
    let mut app = scanned_app(root);
    let tree = app.tree.lock().unwrap();
    let candidates = scour::fs::dupe::collect_candidates(&tree);
    let paths = scour::fs::dupe::build_candidate_paths(&tree, &candidates);
    drop(tree);
    app.duplicates = scour::fs::dupe::hash_candidates(
        &paths,
        &candidates,
        &Arc::new(AtomicBool::new(false)),
        &Arc::new(scour::fs::dupe::HashProgress::default()),
        false,
    );
    app.set_view(scour::views::View::Duplicates);
    app
}

#[test]
fn marking_a_duplicate_group_keeps_one_copy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["a.bin", "b.bin", "c.bin"] {
        fs::write(root.join(name), vec![9u8; 256]).unwrap();
    }
    let mut app = app_with_duplicates(root);
    assert_eq!(app.duplicates.len(), 1);
    app.cursor = 0;
    app.toggle_mark();
    assert_eq!(app.marked.len(), 2, "a group mark must leave one copy unmarked");
    let members = app.duplicates[0].members.clone();
    assert!(members.iter().any(|id| !app.marked.contains(id)));
}

#[test]
fn cleanup_refuses_to_remove_every_copy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.bin"), vec![9u8; 256]).unwrap();
    fs::write(root.join("b.bin"), vec![9u8; 256]).unwrap();
    let mut app = app_with_duplicates(root);
    app.settings.trash_dir = root.join("trash");
    let members = app.duplicates[0].members.clone();
    app.marked.extend(members.iter().copied());

    app.open_cleanup();
    assert!(!matches!(app.mode, scour::app::Mode::Cleanup(_)));

    app.run_cleanup(&members, true);
    assert!(root.join("a.bin").exists() && root.join("b.bin").exists());

    // Marking one copy plus the directory holding the other is refused too.
    let mixed = vec![members[0], 0];
    assert!(app.removes_every_copy(&mixed));
    // Deleting the directory alone is still allowed.
    assert!(!app.removes_every_copy(&[0]));
}

fn wait_for(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<scour::app::Message>) {
    let message = rx.blocking_recv().expect("worker message");
    app.on_message(message);
}

#[test]
fn rescan_after_cancel_starts_fresh() {
    let dir = fixture();
    let cli = Cli::try_parse_from(["scour", dir.path().to_str().unwrap()]).unwrap();
    let mut app = App::new(Settings::resolve(&cli, &Config::default()).unwrap());
    let mut rx = app.rx.take().unwrap();

    app.start_scan();
    app.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    wait_for(&mut app, &mut rx);

    app.start_scan();
    wait_for(&mut app, &mut rx);
    let tree = app.tree.lock().unwrap();
    assert!(!tree.cancelled, "second scan inherited the cancel flag");
    assert_eq!(tree.node(0).unwrap().file_count, 5);
    drop(tree);
    assert_eq!(app.progress.snapshot().files, 5, "progress counters accumulated");
}

#[test]
fn stale_worker_results_are_ignored() {
    use scour::app::Message;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.bin"), vec![1u8; 64]).unwrap();
    fs::write(dir.path().join("b.bin"), vec![1u8; 64]).unwrap();
    let stale = app_with_duplicates(dir.path()).duplicates;

    let cli = Cli::try_parse_from(["scour", dir.path().to_str().unwrap()]).unwrap();
    let mut app = App::new(Settings::resolve(&cli, &Config::default()).unwrap());
    let mut rx = app.rx.take().unwrap();
    app.start_scan();
    let old_cancel = Arc::clone(&app.cancel);
    let old = app.generation;
    app.start_scan();
    assert!(old_cancel.load(std::sync::atomic::Ordering::Relaxed), "old scan not cancelled");

    app.on_message(Message::DuplicatesFinished { generation: old, groups: stale });
    assert!(app.duplicates.is_empty(), "stale duplicate groups were applied");
    app.on_message(Message::ScanFinished { generation: old });
    assert_eq!(app.phase, Phase::Scanning, "stale scan result was applied");

    // Drain both scans; only the current one finishes the phase.
    for _ in 0..2 {
        wait_for(&mut app, &mut rx);
    }
    assert_eq!(app.phase, Phase::Ready);
}

#[test]
fn duplicates_are_only_hashed_on_request() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.bin"), vec![5u8; 300]).unwrap();
    fs::write(dir.path().join("b.bin"), vec![5u8; 300]).unwrap();
    let mut app = scanned_app(dir.path());
    assert!(!app.settings.detect_duplicates);
    assert!(!app.duplicates_started);

    let mut rx = app.rx.take().unwrap();
    app.set_view(scour::views::View::Duplicates);
    assert!(app.duplicates_started);
    wait_for(&mut app, &mut rx);
    assert_eq!(app.duplicates.len(), 1);
}
