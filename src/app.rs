//! Application state and interaction.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::cleanup;
use crate::cli::Settings;
use crate::fs::dupe::{self, DuplicateGroup, HashProgress};
use crate::fs::model::ScanTree;
use crate::fs::scanner::{self, ScanProgress};
use crate::util::human::format_bytes_short;
use crate::views::{self, Derived, Filters, Row, RowKind, SortKey, View};

/// Maximum number of rows produced by a list view.
const ROW_LIMIT: usize = 5_000;

/// Messages sent from the background workers to the interface.
///
/// Every message carries the generation of the scan it was started for;
/// results from an older scan refer to node ids of a tree that no longer
/// exists and are dropped.
#[derive(Debug)]
pub enum Message {
    /// The filesystem scan finished.
    ScanFinished { generation: u64 },
    /// The duplicate detection pass finished.
    DuplicatesFinished {
        generation: u64,
        groups: Vec<DuplicateGroup>,
    },
    /// A cleanup finished; `targets` are the node ids and paths it acted on.
    CleanupFinished {
        generation: u64,
        targets: Vec<(u32, PathBuf)>,
        permanent: bool,
        outcome: cleanup::CleanupOutcome,
    },
}

impl Message {
    fn generation(&self) -> u64 {
        match self {
            Message::ScanFinished { generation } => *generation,
            Message::DuplicatesFinished { generation, .. } => *generation,
            Message::CleanupFinished { generation, .. } => *generation,
        }
    }
}

/// What the application is currently doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Scanning,
    Hashing,
    Ready,
}

/// Severity of a status line message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Good,
    Warn,
    Error,
}

/// A message shown in the status line.
#[derive(Debug, Clone)]
pub struct Status {
    pub text: String,
    pub kind: StatusKind,
}

impl Status {
    pub fn info(text: impl Into<String>) -> Status {
        Status {
            text: text.into(),
            kind: StatusKind::Info,
        }
    }

    pub fn good(text: impl Into<String>) -> Status {
        Status {
            text: text.into(),
            kind: StatusKind::Good,
        }
    }

    pub fn warn(text: impl Into<String>) -> Status {
        Status {
            text: text.into(),
            kind: StatusKind::Warn,
        }
    }

    pub fn error(text: impl Into<String>) -> Status {
        Status {
            text: text.into(),
            kind: StatusKind::Error,
        }
    }
}

/// One editable field of the filter form.
#[derive(Debug, Clone)]
pub struct FilterField {
    pub label: &'static str,
    pub value: String,
    pub hint: &'static str,
}

/// The filter editor.
#[derive(Debug, Clone)]
pub struct FilterForm {
    pub fields: Vec<FilterField>,
    pub focus: usize,
}

impl FilterForm {
    pub fn from_filters(filters: &Filters) -> FilterForm {
        FilterForm {
            fields: vec![
                FilterField {
                    label: "Min size",
                    value: filters
                        .min_size
                        .map(format_bytes_short)
                        .unwrap_or_default(),
                    hint: "e.g. 50M",
                },
                FilterField {
                    label: "Max size",
                    value: filters
                        .max_size
                        .map(format_bytes_short)
                        .unwrap_or_default(),
                    hint: "e.g. 2G",
                },
                FilterField {
                    label: "Older than",
                    value: filters
                        .min_age_days
                        .map(|d| format!("{d}d"))
                        .unwrap_or_default(),
                    hint: "days",
                },
                FilterField {
                    label: "Extensions",
                    value: filters
                        .extensions
                        .as_ref()
                        .map(|e| e.join(","))
                        .unwrap_or_default(),
                    hint: "mp4,mkv",
                },
                FilterField {
                    label: "Name contains",
                    value: filters.name.clone().unwrap_or_default(),
                    hint: "substring",
                },
            ],
            focus: 0,
        }
    }

    /// Turn the form contents into filters. Invalid values are ignored.
    pub fn to_filters(&self) -> Filters {
        let min_size = crate::util::human::parse_size(&self.fields[0].value);
        let max_size = crate::util::human::parse_size(&self.fields[1].value);
        let min_age_days = self.fields[2]
            .value
            .trim()
            .trim_end_matches('d')
            .trim()
            .parse::<u64>()
            .ok();
        let extensions = {
            let list: Vec<String> = self.fields[3]
                .value
                .split(',')
                .map(|e| e.trim().trim_start_matches('.').to_lowercase())
                .filter(|e| !e.is_empty())
                .collect();
            if list.is_empty() {
                None
            } else {
                Some(list)
            }
        };
        let name = {
            let value = self.fields[4].value.trim().to_string();
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        };
        Filters {
            min_size,
            max_size,
            min_age_days,
            extensions,
            name,
        }
    }
}

/// The sort picker.
#[derive(Debug, Clone)]
pub struct SortMenu {
    pub selected: usize,
    pub descending: bool,
}

/// The cleanup confirmation dialog.
#[derive(Debug, Clone)]
pub struct CleanupModal {
    /// Node ids that are about to be cleaned up.
    pub items: Vec<u32>,
    /// Scroll offset of the path list.
    pub scroll: usize,
    /// Selected action: 0 = trash, 1 = permanent, 2 = cancel.
    pub action: usize,
}

/// The interaction mode.
#[derive(Debug, Clone)]
pub enum Mode {
    Normal,
    /// The search prompt is open; the string is the draft query.
    Search(String),
    Filter(FilterForm),
    Sort(SortMenu),
    Help,
    Cleanup(CleanupModal),
    /// Permanent deletion needs one more explicit confirmation.
    ConfirmPermanent,
}

/// The complete application state.
pub struct App {
    pub settings: Settings,
    pub tree: Arc<Mutex<ScanTree>>,
    pub progress: Arc<ScanProgress>,
    pub hash_progress: Arc<HashProgress>,
    pub cancel: Arc<AtomicBool>,

    pub view: View,
    /// Directory stack used by the explorer.
    pub stack: Vec<u32>,
    /// Directory stack used by the treemap.
    pub treemap_stack: Vec<u32>,
    pub cursor: usize,
    pub offset: usize,
    pub sort: SortKey,
    pub descending: bool,
    pub filters: Filters,
    pub search: String,
    pub marked: BTreeSet<u32>,
    pub rows: Vec<Row>,
    pub rows_dirty: bool,
    pub mode: Mode,
    pub status: Option<Status>,
    pub duplicates: Vec<DuplicateGroup>,
    pub dup_expanded: BTreeSet<usize>,
    /// Derived indexes over the scanned tree.
    pub derived: Derived,
    /// Cursor inside the treemap.
    pub treemap_cursor: usize,
    pub phase: Phase,
    pub quit: bool,
    pub tree_version: u64,
    /// When the current scan started.
    pub scan_started: Instant,
    /// Entries that a destructive confirmation is about to act on.
    pub pending_cleanup: Vec<u32>,
    /// Whether duplicate detection was started for the current scan.
    pub duplicates_started: bool,
    /// Set while a cleanup worker is running.
    pub cleanup_running: bool,
    /// Incremented by every scan; tags the results of background work.
    pub generation: u64,
    /// Sender handed to background workers.
    pub tx: UnboundedSender<Message>,
    /// Receiving end of `tx`; taken once by the event loop.
    pub rx: Option<UnboundedReceiver<Message>>,
}

impl App {
    /// Create the application state for a set of resolved settings.
    pub fn new(settings: Settings) -> App {
        let tree = scanner::new_tree(&settings.scan.root);
        let (tx, rx) = unbounded_channel();
        let mut app = App {
            settings,
            tree,
            progress: Arc::new(ScanProgress::default()),
            hash_progress: Arc::new(HashProgress::default()),
            cancel: Arc::new(AtomicBool::new(false)),
            view: View::Explorer,
            stack: vec![0],
            treemap_stack: vec![0],
            cursor: 0,
            offset: 0,
            sort: SortKey::Size,
            descending: true,
            filters: Filters::default(),
            search: String::new(),
            marked: BTreeSet::new(),
            rows: Vec::new(),
            rows_dirty: true,
            mode: Mode::Normal,
            status: None,
            duplicates: Vec::new(),
            dup_expanded: BTreeSet::new(),
            derived: Derived::default(),
            treemap_cursor: 0,
            phase: Phase::Scanning,
            quit: false,
            tree_version: 0,
            scan_started: Instant::now(),
            pending_cleanup: Vec::new(),
            duplicates_started: false,
            cleanup_running: false,
            generation: 0,
            tx,
            rx: Some(rx),
        };
        if let Some(min_size) = app.settings.initial_min_size {
            app.filters.min_size = Some(min_size);
        }
        if app.settings.initial_view_is_largest {
            app.view = View::LargestFiles;
        }
        app
    }

    /// The directory the explorer is currently showing.
    pub fn current_dir(&self) -> u32 {
        *self.stack.last().unwrap_or(&0)
    }

    /// The directory the treemap is currently showing.
    pub fn current_treemap_dir(&self) -> u32 {
        *self.treemap_stack.last().unwrap_or(&0)
    }

    /// Rebuild the derived indexes and the visible rows.
    pub fn refresh(&mut self) {
        self.rebuild_derived();
        self.rebuild_rows();
    }

    fn rebuild_derived(&mut self) {
        let tree = self.tree.lock().expect("tree lock poisoned");
        self.derived = views::derive(&tree, self.tree_version);
    }

    /// Rebuild the rows of the active view.
    pub fn rebuild_rows(&mut self) {
        let tree = self.tree.lock().expect("tree lock poisoned");
        let now = SystemTime::now();
        let mut rows = match self.view {
            View::Explorer => {
                if self.search.is_empty() {
                    views::explorer_rows(
                        &tree,
                        self.current_dir(),
                        self.sort,
                        self.descending,
                        &self.filters,
                        &self.search,
                        now,
                    )
                } else {
                    // With an active search the explorer searches the whole
                    // tree instead of the current directory.
                    views::node_rows(
                        &tree,
                        &self.derived.all_entries,
                        &self.filters,
                        &self.search,
                        now,
                        ROW_LIMIT,
                    )
                }
            }
            View::LargestFiles => views::node_rows(
                &tree,
                &self.derived.files_by_size,
                &self.filters,
                &self.search,
                now,
                ROW_LIMIT,
            ),
            View::LargestDirs => views::node_rows(
                &tree,
                &self.derived.dirs_by_size,
                &self.filters,
                &self.search,
                now,
                ROW_LIMIT,
            ),
            View::OldFiles => views::node_rows(
                &tree,
                &self.derived.files_oldest,
                &self.filters,
                &self.search,
                now,
                ROW_LIMIT,
            ),
            View::RecentFiles => views::node_rows(
                &tree,
                &self.derived.files_newest,
                &self.filters,
                &self.search,
                now,
                ROW_LIMIT,
            ),
            View::EmptyDirs => views::node_rows(
                &tree,
                &self.derived.empty_dirs,
                &self.filters,
                &self.search,
                now,
                ROW_LIMIT,
            ),
            View::FileTypes => views::category_rows(&self.derived.categories),
            View::Duplicates => self.duplicate_rows(&tree),
            View::Treemap => Vec::new(),
        };

        if matches!(
            self.view,
            View::LargestFiles
                | View::LargestDirs
                | View::OldFiles
                | View::RecentFiles
                | View::EmptyDirs
        ) {
            rows.sort_by(|a, b| views::compare_rows(a, b, self.sort, self.descending));
        }

        drop(tree);
        self.rows = rows;
        self.rows_dirty = false;
        self.clamp_cursor();
    }

    fn duplicate_rows(&self, tree: &ScanTree) -> Vec<Row> {
        let mut rows = Vec::new();
        for (index, group) in self.duplicates.iter().enumerate() {
            let copies = group.members.len();
            rows.push(Row {
                node: None,
                label: format!("{copies} identical copies"),
                secondary: short_hash(&group.hash),
                size: group.size * copies as u64,
                file_count: copies as u64,
                mtime: None,
                is_dir: false,
                kind: RowKind::DuplicateGroup(index),
                depth: 0,
                note: format!("wastes {}", format_bytes_short(group.wasted())),
            });
            if self.dup_expanded.contains(&index) {
                for (member, id) in group.members.iter().enumerate() {
                    let Some(node) = tree.node(*id) else {
                        continue;
                    };
                    rows.push(Row {
                        node: Some(*id),
                        label: node.name.clone(),
                        secondary: tree.relative_path_of(*id),
                        size: node.size,
                        file_count: 1,
                        mtime: node.mtime,
                        is_dir: false,
                        kind: RowKind::DuplicateMember { group: index, member },
                        depth: 1,
                        note: String::new(),
                    });
                }
            }
        }
        rows
    }

    /// Keep the cursor inside the row range.
    pub fn clamp_cursor(&mut self) {
        if self.rows.is_empty() {
            self.cursor = 0;
            self.offset = 0;
            return;
        }
        if self.cursor >= self.rows.len() {
            self.cursor = self.rows.len() - 1;
        }
    }

    /// Keep the cursor inside the visible window of `height` rows.
    pub fn scroll_to(&mut self, height: usize) {
        if height == 0 {
            return;
        }
        if self.cursor < self.offset {
            self.offset = self.cursor;
        }
        if self.cursor >= self.offset + height {
            self.offset = self.cursor + 1 - height;
        }
        let max_offset = self.rows.len().saturating_sub(height);
        if self.offset > max_offset {
            self.offset = max_offset;
        }
    }

    /// The row the cursor is on.
    pub fn selected_row(&self) -> Option<&Row> {
        self.rows.get(self.cursor)
    }

    /// Total number of marked entries.
    pub fn marked_count(&self) -> usize {
        self.marked.len()
    }

    /// Combined size of the marked entries.
    pub fn marked_bytes(&self) -> u64 {
        let tree = self.tree.lock().expect("tree lock poisoned");
        self.marked
            .iter()
            .filter_map(|id| tree.node(*id))
            .map(|node| node.size)
            .sum()
    }

    /// Switch to another view.
    pub fn set_view(&mut self, view: View) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.cursor = 0;
        self.offset = 0;
        self.rows_dirty = true;
        self.rebuild_rows();
        // Hashing is expensive, so without --duplicates it only starts once
        // the user asks for the duplicates view.
        if view == View::Duplicates && self.phase == Phase::Ready && !self.duplicates_started {
            self.start_duplicate_detection();
        }
    }

    /// Step to the next or previous view.
    pub fn cycle_view(&mut self, forward: bool) {
        let views = View::all();
        let index = views.iter().position(|v| *v == self.view).unwrap_or(0);
        let next = if forward {
            (index + 1) % views.len()
        } else {
            (index + views.len() - 1) % views.len()
        };
        self.set_view(views[next]);
    }

    /// Move the selection, which is a row in every view but the treemap.
    pub fn move_selection(&mut self, delta: isize) {
        if self.view == View::Treemap {
            self.move_treemap_cursor(delta);
        } else {
            self.move_cursor(delta);
        }
    }

    /// Move the cursor by `delta` rows.
    pub fn move_cursor(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        let max = self.rows.len() as isize - 1;
        let next = (self.cursor as isize + delta).clamp(0, max);
        self.cursor = next as usize;
    }

    /// Open the selected directory in the explorer.
    pub fn open_selected(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        match row.kind {
            RowKind::Node => {
                let Some(id) = row.node else { return };
                let is_dir = self
                    .tree
                    .lock()
                    .ok()
                    .and_then(|tree| tree.node(id).map(|n| n.is_dir))
                    .unwrap_or(false);
                if is_dir {
                    self.stack.push(id);
                    self.cursor = 0;
                    self.offset = 0;
                    self.rows_dirty = true;
                    self.rebuild_rows();
                }
            }
            RowKind::DuplicateGroup(index) => {
                if self.dup_expanded.contains(&index) {
                    self.dup_expanded.remove(&index);
                } else {
                    self.dup_expanded.insert(index);
                }
                self.rows_dirty = true;
                self.rebuild_rows();
            }
            RowKind::DuplicateMember { .. } => {}
            RowKind::Category(_) => {}
        }
    }

    /// Go one level up in the explorer.
    pub fn go_to_parent(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
            self.cursor = 0;
            self.offset = 0;
            self.rows_dirty = true;
            self.rebuild_rows();
        } else if !self.search.is_empty() {
            self.search.clear();
            self.rows_dirty = true;
            self.rebuild_rows();
        }
    }

    /// Toggle the mark state of the selected row.
    pub fn toggle_mark(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let targets: Vec<u32> = match row.kind {
            RowKind::Node => row.node.into_iter().collect(),
            // Marking a whole group marks every copy but one: the oldest
            // member is kept so a cleanup can never remove the last copy.
            RowKind::DuplicateGroup(index) => match self.duplicates.get(index) {
                Some(group) => {
                    let keep = self.keeper_of(group);
                    group.members.iter().copied().filter(|id| Some(*id) != keep).collect()
                }
                None => Vec::new(),
            },
            RowKind::DuplicateMember { group, member } => self
                .duplicates
                .get(group)
                .and_then(|g| g.members.get(member).copied())
                .into_iter()
                .collect(),
            RowKind::Category(_) => Vec::new(),
        };
        if targets.is_empty() {
            self.status = Some(Status::warn("nothing to mark here"));
            return;
        }
        let all_marked = targets.iter().all(|id| self.marked.contains(id));
        for id in targets {
            if all_marked {
                self.marked.remove(&id);
            } else {
                self.marked.insert(id);
            }
        }
        let count = self.marked_count();
        let bytes = self.marked_bytes();
        self.status = Some(Status::info(format!(
            "{count} marked · {}",
            format_bytes_short(bytes)
        )));
    }

    /// The member of a duplicate group that a group mark keeps: the oldest
    /// one, or the first when modification times are unknown or equal.
    fn keeper_of(&self, group: &DuplicateGroup) -> Option<u32> {
        let tree = self.tree.lock().expect("tree lock poisoned");
        group
            .members
            .iter()
            .copied()
            .min_by_key(|id| tree.node(*id).and_then(|n| n.mtime).unwrap_or(SystemTime::UNIX_EPOCH))
    }

    /// True when cleaning up `items` would remove every copy of a duplicate
    /// group. A member counts as removed when it, or one of its ancestors, is
    /// in `items`; groups where no member was picked directly are ignored so
    /// deleting a directory that merely contains duplicates stays possible.
    pub fn removes_every_copy(&self, items: &[u32]) -> bool {
        let items: BTreeSet<u32> = items.iter().copied().collect();
        let tree = self.tree.lock().expect("tree lock poisoned");
        let covered = |id: u32| {
            let mut current = Some(id);
            while let Some(node) = current {
                if items.contains(&node) {
                    return true;
                }
                current = tree.node(node).and_then(|n| n.parent);
            }
            false
        };
        self.duplicates.iter().any(|group| {
            group.members.len() > 1
                && group.members.iter().any(|id| items.contains(id))
                && group.members.iter().all(|id| covered(*id))
        })
    }

    /// Ask for a fresh scan of the same root.
    pub fn request_rescan(&mut self) {
        self.start_scan();
        self.status = Some(Status::info("rescanning…"));
    }

    /// Remove every mark.
    pub fn clear_marks(&mut self) {
        self.marked.clear();
        self.status = Some(Status::info("marks cleared"));
    }

    /// Open the cleanup dialog for the marked entries.
    pub fn open_cleanup(&mut self) {
        if self.marked.is_empty() {
            self.status = Some(Status::warn("nothing marked — press space to mark entries"));
            return;
        }
        let items: Vec<u32> = self.marked.iter().copied().collect();
        if self.removes_every_copy(&items) {
            self.status = Some(Status::error(
                "refusing: the marks would remove every copy of a duplicate group",
            ));
            return;
        }
        self.mode = Mode::Cleanup(CleanupModal {
            items,
            scroll: 0,
            action: 0,
        });
    }

    /// Apply the chosen cleanup action.
    ///
    /// `items` holds the node ids to act on and `permanent` selects between
    /// the reversible trash action and the irreversible one.
    pub fn run_cleanup(&mut self, items: &[u32], permanent: bool) {
        if self.removes_every_copy(items) {
            self.mode = Mode::Normal;
            self.status = Some(Status::error(
                "refusing: the cleanup would remove every copy of a duplicate group",
            ));
            return;
        }
        if self.cleanup_running {
            self.mode = Mode::Normal;
            self.status = Some(Status::warn("a cleanup is already running"));
            return;
        }
        let tree = self.tree.lock().expect("tree lock poisoned");
        let targets: Vec<(u32, PathBuf)> = items
            .iter()
            .filter_map(|id| tree.node(*id).map(|_| (*id, tree.path_of(*id))))
            .collect();
        drop(tree);

        self.marked.clear();
        self.pending_cleanup.clear();
        self.mode = Mode::Normal;
        self.cleanup_running = true;
        self.status = Some(Status::info(format!("cleaning up {} entries…", targets.len())));

        // Moving across filesystems or deleting large trees can take a long
        // time, so the I/O runs on a worker; the tree is updated in
        // `on_message` once the result arrives.
        let trash_dir = self.settings.trash_dir.clone();
        let generation = self.generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let paths: Vec<PathBuf> = targets.iter().map(|(_, p)| p.clone()).collect();
            let outcome = if permanent {
                cleanup::delete_permanently(&paths)
            } else {
                cleanup::move_to_trash(&paths, &trash_dir)
            };
            let _ = tx.send(Message::CleanupFinished {
                generation,
                targets,
                permanent,
                outcome,
            });
        });
    }

    /// Apply the result of a background cleanup to the tree and the views.
    fn finish_cleanup(
        &mut self,
        targets: Vec<(u32, PathBuf)>,
        permanent: bool,
        outcome: cleanup::CleanupOutcome,
    ) {
        self.cleanup_running = false;
        // Drop the removed entries from the tree so that every view and the
        // totals reflect the state of the disk again.
        {
            let handled: std::collections::HashSet<&PathBuf> = outcome.handled.iter().collect();
            let mut tree = self.tree.lock().expect("tree lock poisoned");
            for (id, path) in &targets {
                if handled.contains(path) {
                    tree.remove_entry(*id);
                }
            }
            tree.recompute();
            // Duplicate groups lose the members that no longer exist.
            for group in self.duplicates.iter_mut() {
                group.members.retain(|id| {
                    tree.node(*id).map(|node| !node.is_removed()).unwrap_or(false)
                });
            }
        }
        self.duplicates.retain(|group| group.members.len() > 1);
        self.dup_expanded.clear();
        self.tree_version += 1;
        self.rows_dirty = true;
        self.refresh();

        if outcome.failed_count() == 0 {
            let noun = if outcome.ok_count() == 1 {
                "entry"
            } else {
                "entries"
            };
            self.status = Some(if permanent {
                Status::good(format!(
                    "{} {noun} deleted · {} reclaimed",
                    outcome.ok_count(),
                    format_bytes_short(outcome.bytes)
                ))
            } else {
                Status::good(format!(
                    "{} {noun} moved to {} · {} reclaimed (reversible)",
                    outcome.ok_count(),
                    self.settings.trash_dir.display(),
                    format_bytes_short(outcome.bytes)
                ))
            });
        } else {
            self.status = Some(Status::error(format!(
                "{} done, {} failed: {}",
                outcome.ok_count(),
                outcome.failed_count(),
                outcome
                    .failures
                    .first()
                    .map(|(p, e)| format!("{}: {e}", p.display()))
                    .unwrap_or_default()
            )));
        }
    }

    /// Handle a key press.
    pub fn on_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        // Ctrl+C always quits, except while a destructive confirmation is
        // pending, where it must cancel that confirmation instead.
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            if matches!(self.mode, Mode::ConfirmPermanent) {
                self.mode = Mode::Normal;
                self.status = Some(Status::info("permanent deletion cancelled"));
            } else {
                self.quit = true;
            }
            return;
        }

        match self.mode.clone() {
            Mode::Normal => self.on_key_normal(key),
            Mode::Search(draft) => self.on_key_search(key, draft),
            Mode::Filter(form) => self.on_key_filter(key, form),
            Mode::Sort(menu) => self.on_key_sort(key, menu),
            Mode::Help => self.mode = Mode::Normal,
            Mode::Cleanup(modal) => self.on_key_cleanup(key, modal),
            Mode::ConfirmPermanent => match key.code {
                KeyCode::Char('D') => {
                    let items = self.pending_cleanup.clone();
                    self.run_cleanup(&items, true);
                }
                KeyCode::Esc => {
                    self.mode = Mode::Normal;
                    self.status = Some(Status::info("permanent deletion cancelled"));
                }
                _ => {}
            },
        }
    }

    fn on_key_normal(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::PageUp => self.move_selection(-20),
            KeyCode::PageDown => self.move_selection(20),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.rows.len().saturating_sub(1),
            KeyCode::Enter => {
                if self.view == View::Treemap {
                    self.open_treemap_selection();
                } else {
                    self.open_selected();
                }
            }
            KeyCode::Backspace | KeyCode::Char('h') | KeyCode::Left => {
                if self.view == View::Treemap {
                    self.treemap_stack.pop();
                    if self.treemap_stack.is_empty() {
                        self.treemap_stack.push(0);
                    }
                    self.treemap_cursor = 0;
                } else {
                    self.go_to_parent();
                }
            }
            KeyCode::Right => {
                if self.view == View::Treemap {
                    self.open_treemap_selection();
                }
            }
            KeyCode::Tab => self.cycle_view(!key.modifiers.contains(KeyModifiers::SHIFT)),
            KeyCode::Char('/') => {
                self.mode = Mode::Search(self.search.clone());
            }
            KeyCode::Char('s') => {
                let selected = SortKey::all()
                    .iter()
                    .position(|s| *s == self.sort)
                    .unwrap_or(0);
                self.mode = Mode::Sort(SortMenu {
                    selected,
                    descending: self.descending,
                });
            }
            KeyCode::Char('f') => {
                self.mode = Mode::Filter(FilterForm::from_filters(&self.filters));
            }
            KeyCode::Char('d') => self.set_view(View::Duplicates),
            KeyCode::Char('t') => self.set_view(View::Treemap),
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char(' ') => self.toggle_mark(),
            KeyCode::Char('x') => self.open_cleanup(),
            KeyCode::Char('c') => self.clear_marks(),
            KeyCode::Char('r') => self.request_rescan(),
            KeyCode::Esc => {
                if self.phase != Phase::Ready {
                    // Escape stops the running scan or hashing pass.
                    self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.status = Some(Status::warn("cancelling…"));
                } else if !self.search.is_empty() {
                    self.search.clear();
                    self.rows_dirty = true;
                    self.rebuild_rows();
                } else if !self.marked.is_empty() {
                    self.clear_marks();
                }
            }
            KeyCode::Char(c) => {
                if let Some(view) = View::all().iter().find(|v| v.hotkey() == c) {
                    self.set_view(*view);
                }
            }
            _ => {}
        }
    }

    fn on_key_search(&mut self, key: KeyEvent, mut draft: String) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.search.clear();
                self.rows_dirty = true;
                self.rebuild_rows();
            }
            KeyCode::Enter => {
                self.search = draft.clone();
                self.mode = Mode::Normal;
                self.cursor = 0;
                self.offset = 0;
                self.rows_dirty = true;
                self.rebuild_rows();
                if self.rows.is_empty() {
                    self.status = Some(Status::warn(format!("nothing matches “{draft}”")));
                }
            }
            KeyCode::Backspace => {
                draft.pop();
                self.mode = Mode::Search(draft);
            }
            KeyCode::Char(c) => {
                draft.push(c);
                self.mode = Mode::Search(draft);
            }
            _ => {}
        }
    }

    fn on_key_filter(&mut self, key: KeyEvent, mut form: FilterForm) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => {
                self.filters = form.to_filters();
                self.mode = Mode::Normal;
                self.cursor = 0;
                self.offset = 0;
                self.rows_dirty = true;
                self.rebuild_rows();
                let summary = self.filters.summary();
                self.status = Some(Status::info(if summary.is_empty() {
                    "filters cleared".to_string()
                } else {
                    format!("filter: {summary}")
                }));
            }
            KeyCode::Tab | KeyCode::Down => {
                form.focus = (form.focus + 1) % form.fields.len();
                self.mode = Mode::Filter(form);
            }
            KeyCode::BackTab | KeyCode::Up => {
                form.focus = (form.focus + form.fields.len() - 1) % form.fields.len();
                self.mode = Mode::Filter(form);
            }
            KeyCode::Backspace => {
                form.fields[form.focus].value.pop();
                self.mode = Mode::Filter(form);
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                form.fields[form.focus].value.clear();
                self.mode = Mode::Filter(form);
            }
            KeyCode::Char(c) => {
                form.fields[form.focus].value.push(c);
                self.mode = Mode::Filter(form);
            }
            _ => {}
        }
    }

    fn on_key_sort(&mut self, key: KeyEvent, mut menu: SortMenu) {
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Enter => {
                self.sort = SortKey::all()[menu.selected];
                self.descending = menu.descending;
                self.mode = Mode::Normal;
                self.cursor = 0;
                self.offset = 0;
                self.rows_dirty = true;
                self.rebuild_rows();
            }
            KeyCode::Up | KeyCode::Char('k') => {
                menu.selected = (menu.selected + SortKey::all().len() - 1) % SortKey::all().len();
                self.mode = Mode::Sort(menu);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                menu.selected = (menu.selected + 1) % SortKey::all().len();
                self.mode = Mode::Sort(menu);
            }
            KeyCode::Char('d') | KeyCode::Char('D') => {
                menu.descending = !menu.descending;
                self.mode = Mode::Sort(menu);
            }
            _ => {}
        }
    }

    fn on_key_cleanup(&mut self, key: KeyEvent, mut modal: CleanupModal) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = Some(Status::info("cleanup cancelled"));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                modal.scroll = modal.scroll.saturating_sub(1);
                self.mode = Mode::Cleanup(modal);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                modal.scroll += 1;
                self.mode = Mode::Cleanup(modal);
            }
            KeyCode::Left | KeyCode::Char('h') => {
                modal.action = modal.action.saturating_sub(1);
                self.mode = Mode::Cleanup(modal);
            }
            KeyCode::Right | KeyCode::Char('l') => {
                modal.action = (modal.action + 1).min(2);
                self.mode = Mode::Cleanup(modal);
            }
            KeyCode::Char('1') => {
                modal.action = 0;
                self.mode = Mode::Cleanup(modal);
            }
            KeyCode::Char('2') => {
                modal.action = 1;
                self.mode = Mode::Cleanup(modal);
            }
            KeyCode::Char('3') | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                self.status = Some(Status::info("cleanup cancelled"));
            }
            KeyCode::Enter => {
                match modal.action {
                    0 => self.run_cleanup(&modal.items, false),
                    1 => {
                        self.pending_cleanup = modal.items.clone();
                        self.mode = Mode::ConfirmPermanent;
                    }
                    _ => {
                        self.mode = Mode::Normal;
                        self.status = Some(Status::info("cleanup cancelled"));
                    }
                }
            }
            _ => {}
        }
    }

    /// Drill into the selected treemap cell.
    pub fn open_treemap_selection(&mut self) {
        let Some(id) = self.selected_treemap_id() else {
            return;
        };
        let is_dir = self
            .tree
            .lock()
            .ok()
            .and_then(|tree| tree.node(id).map(|n| n.is_dir))
            .unwrap_or(false);
        if is_dir {
            self.treemap_stack.push(id);
            self.treemap_cursor = 0;
        }
    }

    /// The node id the treemap cursor points at.
    pub fn selected_treemap_id(&self) -> Option<u32> {
        let tree = self.tree.lock().ok()?;
        let children = views::treemap_children(&tree, self.current_treemap_dir());
        children.get(self.treemap_cursor).copied()
    }

    /// How many cells the treemap currently shows.
    pub fn treemap_len(&self) -> usize {
        let Ok(tree) = self.tree.lock() else {
            return 0;
        };
        views::treemap_children(&tree, self.current_treemap_dir()).len()
    }

    /// Move the treemap cursor.
    pub fn move_treemap_cursor(&mut self, delta: isize) {
        let len = self.treemap_len() as isize;
        if len == 0 {
            return;
        }
        let next = (self.treemap_cursor as isize + delta).clamp(0, len - 1);
        self.treemap_cursor = next as usize;
    }

    /// Handle a background message.
    pub fn on_message(&mut self, message: Message) {
        if message.generation() != self.generation {
            return;
        }
        match message {
            Message::ScanFinished { .. } => {
                self.phase = Phase::Ready;
                self.tree_version += 1;
                self.refresh();
                let tree = self.tree.lock().expect("tree lock poisoned");
                let root = tree.node(tree.root).cloned();
                let issues = tree.issue_count;
                let duration = tree.duration;
                drop(tree);
                let size = root.as_ref().map(|n| n.size).unwrap_or(0);
                let files = root.as_ref().map(|n| n.file_count).unwrap_or(0);
                self.status = Some(Status::good(format!(
                    "scanned {} across {} files in {}",
                    format_bytes_short(size),
                    files,
                    crate::util::time::humanize_duration(duration)
                )));
                if issues > 0 {
                    self.status = Some(Status::warn(format!(
                        "scanned {} across {} files · {} unreadable entries skipped",
                        format_bytes_short(size),
                        files,
                        issues
                    )));
                }
                if self.settings.detect_duplicates || self.view == View::Duplicates {
                    self.start_duplicate_detection();
                }
            }
            Message::DuplicatesFinished { groups, .. } => {
                self.phase = Phase::Ready;
                self.duplicates = groups;
                let groups = self.duplicates.len();
                let wasted: u64 = self.duplicates.iter().map(|g| g.wasted()).sum();
                self.status = Some(Status::good(format!(
                    "{groups} duplicate groups · {} reclaimable",
                    format_bytes_short(wasted)
                )));
                self.rows_dirty = true;
                self.rebuild_rows();
            }
            Message::CleanupFinished {
                targets,
                permanent,
                outcome,
                ..
            } => self.finish_cleanup(targets, permanent, outcome),
        }
    }

    /// Start a filesystem scan of the configured root on a background thread.
    ///
    /// Every scan gets its own cancel flag and progress counters; the ones of
    /// a previous scan are cancelled and dropped.
    pub fn start_scan(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.progress = Arc::new(ScanProgress::default());
        self.hash_progress = Arc::new(HashProgress::default());
        self.generation += 1;
        let generation = self.generation;
        // A running cleanup's result belongs to the old tree and is dropped.
        self.cleanup_running = false;

        let scan_options = self.settings.scan.clone();
        let tree = scanner::new_tree(&scan_options.root);
        self.tree = tree.clone();
        self.rows.clear();
        self.duplicates.clear();
        self.dup_expanded.clear();
        self.marked.clear();
        self.stack = vec![0];
        self.treemap_stack = vec![0];
        self.cursor = 0;
        self.offset = 0;
        self.treemap_cursor = 0;
        self.phase = Phase::Scanning;
        self.scan_started = Instant::now();

        let progress = Arc::clone(&self.progress);
        let cancel = Arc::clone(&self.cancel);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            scanner::run_scan(scan_options, progress, cancel, tree);
            let _ = tx.send(Message::ScanFinished { generation });
        });
    }

    /// Start the duplicate detection pass over the current tree.
    pub fn start_duplicate_detection(&mut self) {
        self.duplicates_started = true;
        let tx = self.tx.clone();
        let tree = self.tree.lock().expect("tree lock poisoned");
        let candidates = dupe::collect_candidates(&tree);
        let paths = dupe::build_candidate_paths(&tree, &candidates);
        drop(tree);

        if candidates.is_empty() {
            return;
        }
        self.phase = Phase::Hashing;

        let cancel = Arc::clone(&self.cancel);
        let progress = Arc::clone(&self.hash_progress);
        let quick = self.settings.quick_hash;
        let generation = self.generation;
        std::thread::spawn(move || {
            let groups = dupe::hash_candidates(&paths, &candidates, &cancel, &progress, quick);
            let _ = tx.send(Message::DuplicatesFinished { generation, groups });
        });
    }
}

/// Number of cells drawn in the treemap.
pub const TREEMAP_ITEMS: usize = 60;

/// Short form of a content hash.
pub fn short_hash(hash: &str) -> String {
    if hash.len() <= 12 {
        hash.to_string()
    } else {
        format!("{}…", &hash[..12])
    }
}

