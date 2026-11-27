//! Entry point: terminal setup, the event loop and the background workers.

use std::io::{self, Stdout};
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use crossterm::event::{Event, EventStream, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use scour::app::{App, Message};
use scour::cli::{Cli, Config, Settings};
use scour::ui;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let config = Config::load();
    let settings = Settings::resolve(&cli, &config)?;

    // Fail early and clearly when the target cannot be scanned, instead of
    // opening an interface onto an empty tree.
    let root = &settings.scan.root;
    if !root.exists() {
        anyhow::bail!("no such directory: {}", root.display());
    }
    if !root.is_dir() {
        anyhow::bail!("not a directory: {}", root.display());
    }

    let mut app = App::new(settings);
    let (tx, mut rx) = unbounded_channel::<Message>();

    // The filesystem scan runs on its own thread so the interface stays
    // responsive even on very large trees.
    start_scan(&mut app, &tx);

    install_panic_hook();
    let mut terminal = setup_terminal()?;
    let result = event_loop(&mut terminal, &mut app, &mut rx, tx).await;
    restore_terminal(&mut terminal)?;

    result
}

/// Restore the terminal even when something goes badly wrong.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        previous(info);
    }));
}

/// Put the terminal into raw mode with the alternate screen active.
fn setup_terminal() -> anyhow::Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;
    Ok(terminal)
}

/// Restore the terminal to its original state.
fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> anyhow::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

/// The main loop: draw, then wait for the next event.
async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &mut App,
    rx: &mut UnboundedReceiver<Message>,
    tx: UnboundedSender<Message>,
) -> anyhow::Result<()> {
    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(120));

    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;

        tokio::select! {
            _ = ticker.tick() => {}
            Some(Ok(event)) = events.next() => {
                if let Event::Key(key) = event {
                    if key.kind != KeyEventKind::Release {
                        app.on_key(key);
                    }
                }
            }
            Some(message) = rx.recv() => {
                let scan_finished = matches!(message, Message::ScanFinished);
                app.on_message(message);
                if scan_finished {
                    app.start_duplicate_detection(tx.clone());
                }
            }
        }

        if app.rescan_requested {
            app.rescan_requested = false;
            let rescan_tx = tx.clone();
            start_scan(app, &rescan_tx);
        }

        if app.quit {
            break;
        }
    }

    Ok(())
}

/// Kick off a filesystem scan on a background thread.
fn start_scan(app: &mut App, tx: &UnboundedSender<Message>) {
    let scan_options = app.settings.scan.clone();
    let tree = scour::fs::scanner::new_tree(&scan_options.root);
    app.tree = tree.clone();
    app.rows.clear();
    app.duplicates.clear();
    app.phase = scour::app::Phase::Scanning;

    let progress = Arc::clone(&app.progress);
    let cancel = Arc::clone(&app.cancel);
    let worker_tx = tx.clone();
    std::thread::spawn(move || {
        scour::fs::scanner::run_scan(scan_options, progress, cancel, tree);
        let _ = worker_tx.send(Message::ScanFinished);
    });
}
