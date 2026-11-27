//! The rows shown by every screen.
//!
//! All discovery views share a single row shape so that the table renderer,
//! the detail panel and the cleanup workflow never need to know which screen
//! they are looking at.

use std::cmp::Ordering;
use std::time::SystemTime;

use crate::fs::ftype::{self, Category};
use crate::fs::model::ScanTree;
use crate::util::human::format_bytes_short;

/// A screen of the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Explorer,
    LargestFiles,
    LargestDirs,
    OldFiles,
    RecentFiles,
    EmptyDirs,
    FileTypes,
    Duplicates,
    Treemap,
}

impl View {
    pub fn title(&self) -> &'static str {
        match self {
            View::Explorer => "Explorer",
            View::LargestFiles => "Largest files",
            View::LargestDirs => "Largest directories",
            View::OldFiles => "Oldest files",
            View::RecentFiles => "Recently modified",
            View::EmptyDirs => "Empty directories",
            View::FileTypes => "File types",
            View::Duplicates => "Duplicates",
            View::Treemap => "Treemap",
        }
    }

    /// Single key that jumps straight to this view.
    pub fn hotkey(&self) -> char {
        match self {
            View::Explorer => '1',
            View::LargestFiles => '2',
            View::LargestDirs => '3',
            View::OldFiles => '4',
            View::RecentFiles => '5',
            View::EmptyDirs => '6',
            View::FileTypes => '7',
            View::Duplicates => '8',
            View::Treemap => '9',
        }
    }

    pub fn all() -> &'static [View] {
        &[
            View::Explorer,
            View::LargestFiles,
            View::LargestDirs,
            View::OldFiles,
            View::RecentFiles,
            View::EmptyDirs,
            View::FileTypes,
            View::Duplicates,
            View::Treemap,
        ]
    }

    /// Views that list individual files and therefore support marking.
    pub fn supports_marking(&self) -> bool {
        !matches!(self, View::FileTypes | View::Treemap)
    }
}

/// Column a table is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Size,
    Name,
    Files,
    Modified,
}

impl SortKey {
    pub fn label(&self) -> &'static str {
        match self {
            SortKey::Size => "Size",
            SortKey::Name => "Name",
            SortKey::Files => "File count",
            SortKey::Modified => "Modified",
        }
    }

    pub fn all() -> &'static [SortKey] {
        &[SortKey::Size, SortKey::Name, SortKey::Files, SortKey::Modified]
    }
}

/// Active filters, applied on top of the scan results.
#[derive(Debug, Clone, Default)]
pub struct Filters {
    /// Only show entries at least this large.
    pub min_size: Option<u64>,
    /// Only show entries at most this large.
    pub max_size: Option<u64>,
    /// Only show entries older than this many days.
    pub min_age_days: Option<u64>,
    /// Only show files with one of these extensions.
    pub extensions: Option<Vec<String>>,
    /// Only show entries whose name or path contains this text.
    pub name: Option<String>,
}

impl Filters {
    pub fn is_empty(&self) -> bool {
        self.min_size.is_none()
            && self.max_size.is_none()
            && self.min_age_days.is_none()
            && self.extensions.is_none()
            && self.name.is_none()
    }

    /// Whether a node survives the filters.
    pub fn accepts(&self, name: &str, size: u64, mtime: Option<SystemTime>, now: SystemTime) -> bool {
        if let Some(min) = self.min_size {
            if size < min {
                return false;
            }
        }
        if let Some(max) = self.max_size {
            if size > max {
                return false;
            }
        }
        if let Some(days) = self.min_age_days {
            if let Some(mtime) = mtime {
                if crate::util::time::days_since(mtime, now) < days {
                    return false;
                }
            }
        }
        if let Some(exts) = &self.extensions {
            if !exts.is_empty() {
                let ext = ftype::extension_of(name).unwrap_or_default();
                if !exts.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
                    return false;
                }
            }
        }
        if let Some(needle) = &self.name {
            if !needle.is_empty() && !name.to_lowercase().contains(&needle.to_lowercase()) {
                return false;
            }
        }
        true
    }

    /// Human readable summary for the status bar.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(min) = self.min_size {
            parts.push(format!(">={}", format_bytes_short(min)));
        }
        if let Some(max) = self.max_size {
            parts.push(format!("<={}", format_bytes_short(max)));
        }
        if let Some(days) = self.min_age_days {
            parts.push(format!("age>={days}d"));
        }
        if let Some(exts) = &self.extensions {
            if !exts.is_empty() {
                parts.push(format!("ext={}", exts.join(",")));
            }
        }
        if let Some(name) = &self.name {
            if !name.is_empty() {
                parts.push(format!("name~{name}"));
            }
        }
        parts.join(" ")
    }
}

/// What a row represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// A regular filesystem entry.
    Node,
    /// A file type category.
    Category(usize),
    /// A group of duplicate files.
    DuplicateGroup(usize),
    /// A single member of a duplicate group.
    DuplicateMember { group: usize, member: usize },
}

/// One line in a table.
#[derive(Debug, Clone)]
pub struct Row {
    /// Node id of the underlying entry, when there is one.
    pub node: Option<u32>,
    /// Primary label.
    pub label: String,
    /// Secondary label (parent directory, group hash, ...).
    pub secondary: String,
    /// Size in bytes.
    pub size: u64,
    /// Number of files in this entry.
    pub file_count: u64,
    /// Last modification time.
    pub mtime: Option<SystemTime>,
    /// Whether the row points at a directory.
    pub is_dir: bool,
    /// What the row represents.
    pub kind: RowKind,
    /// Indentation level for grouped rows.
    pub depth: usize,
    /// Short annotation rendered at the end of the row.
    pub note: String,
}

/// Aggregate size of one file category.
#[derive(Debug, Clone)]
pub struct CategoryStat {
    pub category: Category,
    pub count: u64,
    pub size: u64,
}

/// Derived, sorted indexes over a scanned tree.
///
/// Building these once per scan keeps every view cheap: switching screens or
/// changing a filter never re-walks the tree.
#[derive(Debug, Default)]
pub struct Derived {
    /// Tree version this index was built from.
    pub version: u64,
    /// File ids sorted by size, largest first.
    pub files_by_size: Vec<u32>,
    /// Directory ids (excluding the root) sorted by size, largest first.
    pub dirs_by_size: Vec<u32>,
    /// File ids sorted oldest first.
    pub files_oldest: Vec<u32>,
    /// File ids sorted newest first.
    pub files_newest: Vec<u32>,
    /// Directories without any children.
    pub empty_dirs: Vec<u32>,
    /// Every entry of the tree, largest first.
    pub all_entries: Vec<u32>,
    /// Per-category totals.
    pub categories: Vec<CategoryStat>,
}

/// Build the derived indexes for a tree.
pub fn derive(tree: &ScanTree, version: u64) -> Derived {
    let mut derived = Derived {
        version,
        ..Default::default()
    };
    let mut category_map: Vec<CategoryStat> = Category::all()
        .iter()
        .map(|c| CategoryStat {
            category: *c,
            count: 0,
            size: 0,
        })
        .collect();

    for (index, node) in tree.nodes.iter().enumerate() {
        let id = index as u32;
        if node.is_removed() {
            continue;
        }
        if node.is_dir {
            if id != tree.root && node.children.is_empty() {
                derived.empty_dirs.push(id);
            }
            continue;
        }
        derived.files_by_size.push(id);
        if node.mtime.is_some() {
            derived.files_oldest.push(id);
            derived.files_newest.push(id);
        }
        let category = ftype::classify(&node.name);
        if let Some(slot) = category_map
            .iter_mut()
            .find(|stat| stat.category == category)
        {
            slot.count += 1;
            slot.size += node.size;
        }
    }

    let sizes = &tree.nodes;
    derived
        .files_by_size
        .sort_by(|a, b| sizes[*b as usize].size.cmp(&sizes[*a as usize].size));
    derived.dirs_by_size = (0..tree.nodes.len() as u32)
        .filter(|id| *id != tree.root && sizes[*id as usize].is_dir)
        .collect();
    derived
        .dirs_by_size
        .sort_by(|a, b| sizes[*b as usize].size.cmp(&sizes[*a as usize].size));
    derived.files_oldest.sort_by(|a, b| {
        sizes[*a as usize]
            .mtime
            .cmp(&sizes[*b as usize].mtime)
            .then_with(|| sizes[*b as usize].size.cmp(&sizes[*a as usize].size))
    });
    derived
        .files_newest
        .sort_by(|a, b| sizes[*b as usize].mtime.cmp(&sizes[*a as usize].mtime));
    derived
        .empty_dirs
        .sort_by(|a, b| sizes[*a as usize].name.cmp(&sizes[*b as usize].name));
    derived.all_entries = (0..tree.nodes.len() as u32)
        .filter(|id| {
            *id != tree.root && !sizes[*id as usize].is_removed()
        })
        .collect();
    derived
        .all_entries
        .sort_by(|a, b| sizes[*b as usize].size.cmp(&sizes[*a as usize].size));
    derived.categories = category_map;
    derived.categories.retain(|stat| stat.count > 0);
    derived
        .categories
        .sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.category.cmp(&b.category)));
    derived
}

/// Rows for the explorer screen: the direct children of a directory.
pub fn explorer_rows(
    tree: &ScanTree,
    directory: u32,
    sort: SortKey,
    descending: bool,
    filters: &Filters,
    search: &str,
    now: SystemTime,
) -> Vec<Row> {
    let Some(node) = tree.node(directory) else {
        return Vec::new();
    };
    let mut ids: Vec<u32> = node
        .children
        .iter()
        .copied()
        .filter(|id| tree.node(*id).map(|n| !n.is_removed()).unwrap_or(false))
        .collect();
    sort_ids(tree, &mut ids, sort, descending);
    let needle = search.to_lowercase();

    ids.into_iter()
        .filter_map(|id| {
            let child = tree.node(id)?;
            if !filters.accepts(&child.name, child.size, child.mtime, now) {
                return None;
            }
            if !needle.is_empty() {
                let path = tree.relative_path_of(id).to_lowercase();
                if !child.name.to_lowercase().contains(&needle)
                    && !path.contains(&needle)
                {
                    return None;
                }
            }
            Some(row_for_node(tree, id, child))
        })
        .collect()
}

/// Rows for a list of node ids, filtered and sorted.
pub fn node_rows(
    tree: &ScanTree,
    ids: &[u32],
    filters: &Filters,
    search: &str,
    now: SystemTime,
    limit: usize,
) -> Vec<Row> {
    let needle = search.to_lowercase();
    let mut rows = Vec::new();
    for id in ids {
        if rows.len() >= limit {
            break;
        }
        let Some(node) = tree.node(*id) else {
            continue;
        };
        if node.is_removed() {
            continue;
        }
        if !filters.accepts(&node.name, node.size, node.mtime, now) {
            continue;
        }
        if !needle.is_empty() {
            let path = tree.relative_path_of(*id).to_lowercase();
            if !node.name.to_lowercase().contains(&needle) && !path.contains(&needle) {
                continue;
            }
        }
        rows.push(row_for_node(tree, *id, node));
    }
    rows
}

/// Build a row for a node.
pub fn row_for_node(tree: &ScanTree, id: u32, node: &crate::fs::model::Node) -> Row {
    let parent_name = node
        .parent
        .filter(|p| *p != tree.root)
        .map(|p| tree.relative_path_of(p))
        .unwrap_or_default();
    let mut note = String::new();
    if node.is_symlink() {
        note.push_str("symlink");
    }
    if node.is_mount() {
        if !note.is_empty() {
            note.push_str(" · ");
        }
        note.push_str("mount");
    }
    if node.is_partial() && !node.is_mount() {
        if !note.is_empty() {
            note.push_str(" · ");
        }
        note.push_str("not scanned");
    }
    Row {
        node: Some(id),
        label: node.name.clone(),
        secondary: parent_name,
        size: node.size,
        file_count: node.file_count,
        mtime: node.mtime,
        is_dir: node.is_dir,
        kind: RowKind::Node,
        depth: 0,
        note,
    }
}

/// Rows for the file type breakdown.
pub fn category_rows(stats: &[CategoryStat]) -> Vec<Row> {
    stats
        .iter()
        .enumerate()
        .map(|(index, stat)| Row {
            node: None,
            label: stat.category.label().to_string(),
            secondary: format!("{} files", stat.count),
            size: stat.size,
            file_count: stat.count,
            mtime: None,
            is_dir: false,
            kind: RowKind::Category(index),
            depth: 0,
            note: String::new(),
        })
        .collect()
}

/// The children shown in the treemap, largest first.
///
/// Zero byte files are skipped; empty directories are kept so that the
/// structure of the tree stays visible.
pub fn treemap_children(tree: &ScanTree, directory: u32) -> Vec<u32> {
    let Some(node) = tree.node(directory) else {
        return Vec::new();
    };
    let mut children: Vec<u32> = node
        .children
        .iter()
        .copied()
        .filter(|id| {
            tree.node(*id)
                .map(|n| !n.is_removed() && (n.size > 0 || n.is_dir))
                .unwrap_or(false)
        })
        .collect();
    children.sort_by(|a, b| {
        let left = tree.node(*a);
        let right = tree.node(*b);
        match (left, right) {
            (Some(l), Some(r)) => r.size.cmp(&l.size).then_with(|| l.name.cmp(&r.name)),
            _ => std::cmp::Ordering::Equal,
        }
    });
    children.truncate(crate::app::TREEMAP_ITEMS);
    children
}

/// Sort a list of node ids in place.
pub fn sort_ids(tree: &ScanTree, ids: &mut [u32], sort: SortKey, descending: bool) {
    let nodes = &tree.nodes;
    ids.sort_by(|a, b| {
        let left = &nodes[*a as usize];
        let right = &nodes[*b as usize];
        let ordering = match sort {
            SortKey::Size => right.size.cmp(&left.size),
            SortKey::Name => left.name.cmp(&right.name),
            SortKey::Files => right.file_count.cmp(&left.file_count),
            SortKey::Modified => right.mtime.cmp(&left.mtime),
        };
        // Directories always sort before files so that the tree stays legible.
        let dir_order = right.is_dir.cmp(&left.is_dir);
        let ordering = if descending { ordering } else { ordering.reverse() };
        dir_order.then(ordering).then_with(|| left.name.cmp(&right.name))
    });
}

/// Compare two rows for sorting inside the table renderer.
pub fn compare_rows(a: &Row, b: &Row, sort: SortKey, descending: bool) -> Ordering {
    let ordering = match sort {
        SortKey::Size => b.size.cmp(&a.size),
        SortKey::Name => a.label.cmp(&b.label),
        SortKey::Files => b.file_count.cmp(&a.file_count),
        SortKey::Modified => b.mtime.cmp(&a.mtime),
    };
    if descending {
        ordering
    } else {
        ordering.reverse()
    }
}
