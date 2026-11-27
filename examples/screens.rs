//! Development helper: renders every screen to stdout so the layout can be
//! reviewed without a terminal.
//!
//! Run with `cargo run --example screens`.

use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use clap::Parser;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use scour::app::{App, Mode, Phase};
use scour::cli::{Cli, Config, Settings};
use scour::fs::scanner::{self, ScanOptions};
use scour::ui;
use scour::views::View;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("Documents/Reports/2026")).unwrap();
    fs::create_dir_all(root.join("Media/Old Clips")).unwrap();
    fs::create_dir_all(root.join("Media/Archive Footage")).unwrap();
    fs::create_dir_all(root.join(".config/scour")).unwrap();
    fs::create_dir_all(root.join("Empty Folder")).unwrap();
    fs::write(root.join("Documents/Reports/2026/q3-forecast.pdf"), vec![0u8; 4_100_000]).unwrap();
    fs::write(root.join("Documents/Reports/2026/q2-forecast.pdf"), vec![0u8; 3_800_000]).unwrap();
    fs::write(root.join("Documents/notes.md"), vec![0u8; 92_000]).unwrap();
    fs::write(root.join("Media/Old Clips/clip-2011.mkv"), vec![0u8; 8_900_000]).unwrap();
    fs::write(root.join("Media/Old Clips/clip-2012.mkv"), vec![0u8; 8_900_000]).unwrap();
    fs::write(root.join("Media/Archive Footage/raw.mov"), vec![0u8; 22_000_000]).unwrap();
    fs::write(root.join(".config/scour/config.toml"), b"jobs = 4\n").unwrap();
    fs::write(root.join("README.md"), vec![0u8; 2_400]).unwrap();
    fs::write(root.join("backup-2024-11-03.tar.gz"), vec![0u8; 1_200_000]).unwrap();
    dir
}

fn main() {
    let dir = fixture();
    let root = dir.path();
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

    let (width, height) = (132u16, 38u16);

    for view in View::all() {
        app.set_view(*view);
        if *view == View::Duplicates {
            // Fake a duplicate group so the screen shows real content.
            let files: Vec<u32> = app
                .derived
                .files_by_size
                .iter()
                .copied()
                .filter(|id| {
                    app.tree
                        .lock()
                        .unwrap()
                        .node(*id)
                        .map(|n| n.name.starts_with("clip-"))
                        .unwrap_or(false)
                })
                .collect();
            if files.len() == 2 {
                app.duplicates.push(scour::fs::dupe::DuplicateGroup {
                    size: 8_900_000,
                    hash: "9f2c1ab4de55c6f8a1b2c3d4e5f60718".to_string(),
                    members: files,
                });
                app.dup_expanded.insert(0);
                app.rebuild_rows();
            }
        }
        println!("\n\n===== {} =====", view.title());
        print!("{}", render(&mut app, width, height));
    }

    println!("\n\n===== CLEANUP =====");
    app.set_view(View::LargestFiles);
    app.cursor = 0;
    app.toggle_mark();
    app.cursor = 1;
    app.toggle_mark();
    app.open_cleanup();
    print!("{}", render(&mut app, width, height));

    println!("\n\n===== HELP =====");
    app.mode = Mode::Help;
    print!("{}", render(&mut app, width, height));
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
