//! The terminal interface.

pub mod theme;
pub mod treemap;
pub mod widgets;

use std::os::unix::fs::MetadataExt;

use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::{App, Mode, Phase, StatusKind};
use crate::fs::model::FLAG_MOUNT;
use crate::fs::scanner::ProgressSnapshot;
use crate::util::human::{format_bytes, format_bytes_short, format_count, format_percent};
use crate::util::time::{age_text, format_datetime, format_datetime_short};
use crate::views::{Row, RowKind, View};

/// Minimum width needed to show the detail panel next to the main panel.
const DETAIL_MIN_WIDTH: u16 = 96;

/// Render the whole interface.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::BG)),
        area,
    );

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(4),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    draw_header(frame, app, chunks[0]);
    draw_body(frame, app, chunks[1]);
    draw_status(frame, app, chunks[2]);
    draw_help(frame, app, chunks[3]);

    match app.mode.clone() {
        Mode::Search(draft) => draw_search(frame, app, &draft),
        Mode::Filter(form) => draw_filter(frame, app, &form),
        Mode::Sort(menu) => draw_sort(frame, app, &menu),
        Mode::Help => draw_help_overlay(frame, app),
        Mode::Cleanup(modal) => draw_cleanup(frame, app, &modal),
        Mode::ConfirmPermanent => draw_confirm_permanent(frame, app),
        Mode::Normal => {}
    }
}

// ---------------------------------------------------------------------------
// Header
// ---------------------------------------------------------------------------

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(theme::border())
        .style(Style::default().bg(theme::BG));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 {
        return;
    }

    let tree = app.tree.lock().expect("tree lock poisoned");
    let root = tree.node(tree.root);

    let title = Line::from(vec![
        Span::styled(
            " SCOUR ",
            Style::default()
                .fg(theme::OLIVE)
                .bg(theme::BG)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "find what's buried",
            Style::default().fg(theme::TEXT_FAINT).bg(theme::BG),
        ),
    ]);

    let path = Line::from(vec![Span::styled(
        format!(" {}", app.settings.scan.root.display()),
        Style::default().fg(theme::AMBER).bg(theme::BG),
    )]);

    let header = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(inner);

    frame.render_widget(Paragraph::new(title), header[0]);
    frame.render_widget(
        Paragraph::new(path).alignment(Alignment::Right),
        header[1],
    );

    let stats = match app.phase {
        Phase::Scanning => {
            let snapshot = app.progress.snapshot();
            format!(
                "scanning · {} directories · {} files · {} read",
                format_count(snapshot.dirs),
                format_count(snapshot.files),
                format_bytes_short(snapshot.bytes)
            )
        }
        Phase::Hashing => "hashing duplicates · comparing file contents".to_string(),
        Phase::Ready => {
            let files = root.map(|n| n.file_count).unwrap_or(0);
            let dirs = root.map(|n| n.dir_count).unwrap_or(0);
            let size = root.map(|n| n.size).unwrap_or(0);
            let mut line = format!(
                "{} total · {} files · {} directories",
                format_bytes_short(size),
                format_count(files),
                format_count(dirs)
            );
            if !tree.issues.is_empty() {
                line.push_str(&format!(" · {} unreadable", tree.issue_count));
            }
            line
        }
    };

    let view_line = Line::from(vec![
        Span::styled(
            format!(" {} ", app.view.title().to_uppercase()),
            Style::default()
                .fg(theme::OLIVE)
                .bg(theme::BG)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{}", app.sort.label().to_lowercase()),
            Style::default().fg(theme::TEXT_FAINT).bg(theme::BG),
        ),
    ]);

    // The second line of the header sits directly below the title line.
    let second_row = Rect {
        x: inner.x,
        y: inner.y + 1,
        width: inner.width,
        height: 1,
    };
    let second = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(second_row);

    frame.render_widget(
        Paragraph::new(Span::styled(
            format!(" {stats}"),
            Style::default().fg(theme::TEXT_DIM).bg(theme::BG),
        )),
        second[0],
    );
    frame.render_widget(
        Paragraph::new(view_line).alignment(Alignment::Right),
        second[1],
    );
}

// ---------------------------------------------------------------------------
// Body
// ---------------------------------------------------------------------------

fn draw_body(frame: &mut Frame, app: &mut App, area: Rect) {
    let show_detail = area.width >= DETAIL_MIN_WIDTH;
    let columns = if show_detail {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(63), Constraint::Percentage(37)])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100)])
            .split(area)
    };

    draw_main(frame, app, columns[0]);
    if show_detail {
        draw_detail(frame, app, columns[1]);
    }
}

fn draw_main(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = match app.view {
        View::Explorer => {
            let tree = app.tree.lock().expect("tree lock poisoned");
            if !app.search.is_empty() {
                format!("search “{}”", app.search)
            } else {
                let dir = app.current_dir();
                tree.node(dir)
                    .map(|n| n.name.clone())
                    .unwrap_or_else(|| tree.root_path.display().to_string())
            }
        }
        _ => app.view.title().to_string(),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_active())
        .style(Style::default().bg(theme::PANEL))
        .title(Span::styled(
            format!(" {title} "),
            theme::title_active(),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    if app.phase == Phase::Scanning && app.rows.is_empty() {
        draw_scanning(frame, app, inner);
        return;
    }

    match app.view {
        View::Treemap => draw_treemap(frame, app, inner),
        _ => draw_table(frame, app, inner),
    }
}

/// The dashboard shown while the filesystem is being walked.
fn draw_scanning(frame: &mut Frame, app: &App, area: Rect) {
    let snapshot: ProgressSnapshot = app.progress.snapshot();
    let elapsed = app.scan_started.elapsed();
    let spinner = spinner(elapsed);

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {spinner} "),
                Style::default()
                    .fg(theme::AMBER)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "scanning",
                Style::default()
                    .fg(theme::OLIVE)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}", elapsed.as_secs_f32().round() as u64),
                Style::default().fg(theme::TEXT_FAINT),
            ),
        ]),
        Line::from(Span::styled(
            " ".repeat(area.width.min(60) as usize),
            Style::default().bg(theme::BG),
        )),
        widgets::key_value("Directories", &format_count(snapshot.dirs)),
        widgets::key_value("Files", &format_count(snapshot.files)),
        widgets::key_value("Bytes read", &format_bytes(snapshot.bytes)),
        widgets::key_value("Errors", &format_count(snapshot.errors)),
    ];

    if !snapshot.current.is_empty() {
        lines.push(Line::from(Span::styled(
            String::new(),
            theme::faint(),
        )));
        lines.push(widgets::heading("current"));
        lines.push(Line::from(Span::styled(
            format!("  {}", snapshot.current),
            Style::default().fg(theme::TEXT_DIM),
        )));
    }

    lines.push(Line::from(Span::styled(
        String::new(),
        theme::faint(),
    )));
    lines.push(Line::from(Span::styled(
        "  press esc to cancel the scan",
        Style::default().fg(theme::TEXT_FAINT),
    )));

    frame.render_widget(Paragraph::new(lines), area);
}

fn spinner(elapsed: std::time::Duration) -> &'static str {
    const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
    let index = (elapsed.as_millis() / 90) as usize % FRAMES.len();
    FRAMES[index]
}

// ---------------------------------------------------------------------------
// Table
// ---------------------------------------------------------------------------

/// Which columns a table shows.
#[derive(Clone, Copy)]
enum Columns {
    Explorer,
    Files,
    Dirs,
    Empty,
    Categories,
    Duplicates,
}

fn columns_for(view: View) -> Columns {
    match view {
        View::Explorer => Columns::Explorer,
        View::LargestFiles | View::OldFiles | View::RecentFiles => Columns::Files,
        View::LargestDirs => Columns::Dirs,
        View::EmptyDirs => Columns::Empty,
        View::FileTypes => Columns::Categories,
        View::Duplicates => Columns::Duplicates,
        View::Treemap => Columns::Files,
    }
}

fn draw_table(frame: &mut Frame, app: &mut App, area: Rect) {
    let layout = columns_for(app.view);
    let width = area.width as usize;

    let size_width = 9usize;
    let bar_width = 16usize;
    let files_width = 8usize;
    let time_width = 16usize;
    let count_width = 9usize;
    // Room for the trailing annotation ("symlink", "mount", ...).
    let note_width = 12usize;

    let mut show_bar = width >= 56;
    let mut show_files = matches!(layout, Columns::Explorer | Columns::Dirs) && width >= 74;
    let mut show_time = width >= 68;
    let mut show_count = matches!(layout, Columns::Categories);

    // Drop columns until the name column stays comfortably readable. The file
    // count goes first, the modification time next: a name is more useful
    // than either of them.
    let name_width = loop {
        let fixed = 2
            + size_width
            + 1
            + if show_bar { bar_width + 1 } else { 0 }
            + if show_count { count_width + 1 } else { 0 }
            + if show_files { files_width + 1 } else { 0 }
            + if show_time { time_width + 1 } else { 0 };
        let available = width.saturating_sub(fixed);
        if available >= 24 || (!show_time && !show_files && !show_bar && !show_count) {
            break available.saturating_sub(note_width.min(available / 3));
        }
        if show_files {
            show_files = false;
        } else if show_time {
            show_time = false;
        } else if show_count {
            show_count = false;
        } else if show_bar {
            show_bar = false;
        }
    };

    let mut widths: Vec<Constraint> = Vec::new();
    widths.push(Constraint::Length(name_width as u16));
    widths.push(Constraint::Length(size_width as u16));
    if show_bar {
        widths.push(Constraint::Length(bar_width as u16));
    }
    if show_count {
        widths.push(Constraint::Length(count_width as u16));
    }
    if show_files {
        widths.push(Constraint::Length(files_width as u16));
    }
    if show_time {
        widths.push(Constraint::Length(time_width as u16));
    }
    widths.push(Constraint::Length(1));

    // Header line. The columns are laid out exactly like a data row so that
    // the two always line up.
    let mut header_text = format!("  {:<name_width$}", "Name");
    header_text.push_str(&format!("{:>size_width$} ", "Size"));
    if show_bar {
        header_text.push_str(&" ".repeat(bar_width));
        header_text.push(' ');
    }
    if show_count {
        header_text.push_str(&format!("{:>count_width$} ", "Files"));
    }
    if show_files {
        header_text.push_str(&format!("{:>files_width$} ", "Files"));
    }
    if show_time {
        header_text.push_str(&format!("{:>time_width$} ", "Modified"));
    }
    let header_line = Line::from(Span::styled(
        header_text,
        Style::default().fg(theme::TEXT_FAINT),
    ));
    let table_area = Rect {
        x: area.x,
        y: area.y + 1,
        width: area.width,
        height: area.height.saturating_sub(1),
    };
    frame.render_widget(
        Paragraph::new(header_line),
        Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        },
    );

    let height = table_area.height as usize;
    if height == 0 {
        return;
    }
    app.scroll_to(height);

    let tree = app.tree.lock().expect("tree lock poisoned");
    let total = tree.node(tree.root).map(|n| n.size).unwrap_or(0);
    let parent_total = match app.view {
        View::Explorer => tree
            .node(app.current_dir())
            .map(|n| n.size)
            .unwrap_or(total),
        _ => total,
    };

    let start = app.offset.min(app.rows.len());
    let end = (start + height).min(app.rows.len());
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(end - start);

    for (index, row) in app.rows[start..end].iter().enumerate() {
        let absolute = start + index;
        let selected = absolute == app.cursor;
        let marked = row
            .node
            .map(|id| app.marked.contains(&id))
            .unwrap_or(false);
        lines.push(render_row(
            row,
            layout,
            selected,
            marked,
            parent_total,
            name_width,
            size_width,
            bar_width,
            files_width,
            time_width,
            count_width,
            show_bar,
            show_files,
            show_time,
            show_count,
        ));
    }

    if app.rows.is_empty() {
        lines.push(Line::from(Span::styled(
            "  nothing to show",
            Style::default().fg(theme::TEXT_FAINT),
        )));
    }

    frame.render_widget(Paragraph::new(lines), table_area);
}

#[allow(clippy::too_many_arguments)]
fn render_row(
    row: &Row,
    layout: Columns,
    selected: bool,
    marked: bool,
    parent_total: u64,
    name_width: usize,
    size_width: usize,
    bar_width: usize,
    files_width: usize,
    time_width: usize,
    count_width: usize,
    show_bar: bool,
    show_files: bool,
    show_time: bool,
    show_count: bool,
) -> Line<'static> {
    let base = if selected {
        Style::default().fg(theme::AMBER).bg(theme::RAISED)
    } else {
        Style::default().fg(theme::TEXT).bg(theme::PANEL)
    };
    let dim = if selected {
        Style::default().fg(theme::AMBER).bg(theme::RAISED)
    } else {
        Style::default().fg(theme::TEXT_DIM).bg(theme::PANEL)
    };
    let faint = if selected {
        Style::default().fg(theme::AMBER).bg(theme::RAISED)
    } else {
        Style::default().fg(theme::TEXT_FAINT).bg(theme::PANEL)
    };

    let mut spans: Vec<Span<'static>> = Vec::new();

    // Marker column.
    let marker = if marked { "◉" } else { " " };
    spans.push(Span::styled(
        format!("{marker} "),
        if marked && !selected {
            Style::default().fg(theme::RUST).bg(theme::PANEL)
        } else if marked {
            Style::default().fg(theme::RUST).bg(theme::RAISED)
        } else {
            base
        },
    ));

    let indent = "  ".repeat(row.depth);
    let name_style = if row.is_dir {
        if selected {
            Style::default()
                .fg(theme::AMBER)
                .bg(theme::RAISED)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(theme::OLIVE)
                .bg(theme::PANEL)
                .add_modifier(Modifier::BOLD)
        }
    } else {
        base
    };

    let name_text = match layout {
        Columns::Files => {
            let parent = if row.secondary.is_empty() {
                String::new()
            } else {
                format!("{}/", row.secondary)
            };
            format!("{indent}{parent}{}", row.label)
        }
        _ => format!("{indent}{}", row.label),
    };
    let name_text = widgets::fit(&name_text, name_width);
    spans.push(Span::styled(
        format!("{name_text:<name_width$}"),
        name_style,
    ));

    // Size.
    let size_text = format_bytes_short(row.size);
    spans.push(Span::styled(
        format!("{size_text:>size_width$} "),
        if selected { base } else { dim },
    ));


    // Bar.
    if show_bar {
        let fraction = if parent_total == 0 {
            0.0
        } else {
            row.size as f64 / parent_total as f64
        };
        let color = theme::share_color(fraction);
        let bar = widgets::size_bar(fraction, bar_width, color);
        for span in bar.spans {
            spans.push(span);
        }
        spans.push(Span::styled(" ", base));
    }

    if show_count {
        spans.push(Span::styled(
            format!("{:>count_width$} ", format_count(row.file_count)),
            dim,
        ));
    }

    if show_files {
        spans.push(Span::styled(
            format!("{:>files_width$} ", format_count(row.file_count)),
            dim,
        ));
    }

    if show_time {
        let time = row
            .mtime
            .map(format_datetime_short)
            .unwrap_or_else(|| "—".to_string());
        spans.push(Span::styled(format!("{time:>time_width$} "), faint));
    }

    if !row.note.is_empty() {
        spans.push(Span::styled(
            format!("{} ", row.note),
            Style::default().fg(theme::RUST).bg(if selected {
                theme::RAISED
            } else {
                theme::PANEL
            }),
        ));
    }

    Line::from(spans)
}

// ---------------------------------------------------------------------------
// Treemap
// ---------------------------------------------------------------------------

fn draw_treemap(frame: &mut Frame, app: &mut App, area: Rect) {
    let tree = app.tree.lock().expect("tree lock poisoned");
    let dir = app.current_treemap_dir();
    if tree.node(dir).is_none() {
        return;
    }

    let children: Vec<(u32, u64, bool, String)> = crate::views::treemap_children(&tree, dir)
        .into_iter()
        .filter_map(|id| {
            let child = tree.node(id)?;
            Some((id, child.size, child.is_dir, child.name.clone()))
        })
        .collect();

    if children.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "  this directory is empty",
                Style::default().fg(theme::TEXT_FAINT),
            ))),
            area,
        );
        return;
    }

    if area.width < 24 || area.height < 8 {
        draw_treemap_fallback(frame, &children, area, app.treemap_cursor);
        return;
    }

    let items: Vec<(usize, f64)> = children
        .iter()
        .enumerate()
        .map(|(index, (_, size, _, _))| (index, *size as f64))
        .collect();
    let rects = treemap::squarify(&items, area.width as f64, area.height as f64);

    let buffer = frame.buffer_mut();
    for rect in &rects {
        let (id, size, is_dir, name) = &children[rect.index];
        let x0 = area.x + rect.x as u16;
        let y0 = area.y + rect.y as u16;
        let x1 = area.x + (rect.x + rect.w) as u16;
        let y1 = area.y + (rect.y + rect.h) as u16;
        let x1 = x1.min(area.x + area.width);
        let y1 = y1.min(area.y + area.height);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let selected = rect.index == app.treemap_cursor;

        let fill = if selected {
            Style::default().bg(theme::CELL_FILL_ACTIVE)
        } else {
            Style::default().bg(theme::CELL_FILL)
        };
        fill_area(buffer, x0, y0, x1, y1, ' ', fill);

        let border_style = if selected {
            Style::default().fg(theme::AMBER)
        } else if *is_dir {
            Style::default().fg(theme::OLIVE_DIM)
        } else {
            Style::default().fg(theme::BORDER)
        };
        draw_rect_border(buffer, x0, y0, x1, y1, border_style);

        // Label.
        let inner_w = (x1 - x0).saturating_sub(2) as usize;
        let inner_h = (y1 - y0).saturating_sub(2) as usize;
        if inner_w >= 4 && inner_h >= 1 {
            let label_style = if selected {
                Style::default()
                    .fg(theme::AMBER)
                    .bg(theme::CELL_FILL_ACTIVE)
                    .add_modifier(Modifier::BOLD)
            } else if *is_dir {
                Style::default()
                    .fg(theme::OLIVE)
                    .bg(theme::CELL_FILL)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme::TEXT).bg(theme::CELL_FILL)
            };
            let label = if selected {
                format!("▸ {name}")
            } else {
                name.clone()
            };
            let text = widgets::fit(&label, inner_w);
            buffer.set_stringn(x0 + 1, y0 + 1, &text, inner_w, label_style);
            if inner_h >= 2 {
                let size_style = if selected {
                    Style::default().fg(theme::AMBER).bg(theme::CELL_FILL_ACTIVE)
                } else {
                    Style::default().fg(theme::TEXT_FAINT).bg(theme::CELL_FILL)
                };
                let size_text = widgets::fit(&format_bytes_short(*size), inner_w);
                buffer.set_stringn(x0 + 1, y0 + 2, &size_text, inner_w, size_style);
            }
        }
        let _ = id;
    }
}

/// Fallback rendering for terminals that are too small for a treemap.
fn draw_treemap_fallback(
    frame: &mut Frame,
    children: &[(u32, u64, bool, String)],
    area: Rect,
    cursor: usize,
) {
    let total: u64 = children.iter().map(|c| c.1).sum();
    let mut lines = Vec::new();
    lines.push(Line::from(Span::styled(
        "  treemap needs a larger terminal — showing a proportional list",
        Style::default().fg(theme::TEXT_FAINT),
    )));
    for (index, (_, size, is_dir, name)) in children.iter().enumerate() {
        let fraction = if total == 0 {
            0.0
        } else {
            *size as f64 / total as f64
        };
        let style = if index == cursor {
            Style::default().fg(theme::AMBER).bg(theme::RAISED)
        } else {
            Style::default().fg(theme::TEXT).bg(theme::PANEL)
        };
        let bar = widgets::size_bar(fraction, 12, theme::share_color(fraction));
        let mut spans = vec![
            Span::styled(format!("  {}", widgets::fit(name, 22)), style),
            Span::styled(format!(" {:>8} ", format_bytes_short(*size)), style),
        ];
        for span in bar.spans {
            spans.push(span);
        }
        if *is_dir {
            spans.push(Span::styled(" dir", style));
        }
        lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn fill_area(buffer: &mut Buffer, x0: u16, y0: u16, x1: u16, y1: u16, ch: char, style: Style) {
    for y in y0..y1 {
        for x in x0..x1 {
            if let Some(cell) = buffer.cell_mut((x, y)) {
                cell.set_symbol(&ch.to_string());
                cell.set_style(style);
            }
        }
    }
}

fn draw_rect_border(buffer: &mut Buffer, x0: u16, y0: u16, x1: u16, y1: u16, style: Style) {
    let width = x1.saturating_sub(x0);
    let height = y1.saturating_sub(y0);
    if width == 0 || height == 0 {
        return;
    }
    if height == 1 {
        buffer.set_stringn(x0, y0, &"─".repeat(width as usize), width as usize, style);
        return;
    }
    buffer.set_stringn(x0, y0, "┌", 1usize, style);
    buffer.set_stringn(x1 - 1, y0, "┐", 1usize, style);
    buffer.set_stringn(x0, y1 - 1, "└", 1usize, style);
    buffer.set_stringn(x1 - 1, y1 - 1, "┘", 1usize, style);
    if width > 2 {
        buffer.set_stringn(
            x0 + 1,
            y0,
            &"─".repeat(width as usize - 2),
            width as usize - 2,
            style,
        );
        buffer.set_stringn(
            x0 + 1,
            y1 - 1,
            &"─".repeat(width as usize - 2),
            width as usize - 2,
            style,
        );
    }
    for y in (y0 + 1)..(y1 - 1) {
        buffer.set_stringn(x0, y, "│", 1usize, style);
        if width > 1 {
            buffer.set_stringn(x1 - 1, y, "│", 1usize, style);
        }
    }
}

// ---------------------------------------------------------------------------
// Detail panel
// ---------------------------------------------------------------------------

fn draw_detail(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border())
        .style(Style::default().bg(theme::PANEL))
        .title(Span::styled(" Detail ", theme::title()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 {
        return;
    }

    let tree = app.tree.lock().expect("tree lock poisoned");
    let mut lines: Vec<Line<'static>> = Vec::new();

    if app.view == View::Treemap {
        // The tree lock is already held here, so the selection is resolved
        // from the tree instead of asking the application for it.
        let children = crate::views::treemap_children(&tree, app.current_treemap_dir());
        let selected = children.get(app.treemap_cursor).copied();
        draw_treemap_detail(frame, app, &tree, inner, selected);
        return;
    }

    let Some(row) = app.selected_row() else {
        lines.push(Line::from(Span::styled(
            "  nothing selected",
            Style::default().fg(theme::TEXT_FAINT),
        )));
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    };

    match row.kind {
        RowKind::Category(index) => {
            let Some(stat) = app.derived.categories.get(index) else {
                return;
            };
            let total = tree.node(tree.root).map(|n| n.size).unwrap_or(0);
            lines.push(widgets::heading(&stat.category.label()));
            lines.push(Line::from(Span::styled(
                stat.category.label().to_string(),
                Style::default()
                    .fg(theme::TEXT)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                String::new(),
                theme::faint(),
            )));
            lines.push(widgets::key_value("Files", &format_count(stat.count)));
            lines.push(widgets::key_value("Size", &format_bytes(stat.size)));
            lines.push(widgets::key_value(
                "Share",
                &format_percent(stat.size, total),
            ));
            lines.push(Line::from(Span::styled(
                String::new(),
                theme::faint(),
            )));
            lines.push(widgets::size_bar(
                if total == 0 {
                    0.0
                } else {
                    stat.size as f64 / total as f64
                },
                inner.width.saturating_sub(2) as usize,
                theme::OLIVE,
            ));
        }
        RowKind::DuplicateGroup(index) => {
            let Some(group) = app.duplicates.get(index) else {
                return;
            };
            lines.push(widgets::heading("duplicate group"));
            lines.push(Line::from(Span::styled(
                format!("{} identical copies", group.members.len()),
                Style::default()
                    .fg(theme::TEXT)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                String::new(),
                theme::faint(),
            )));
            lines.push(widgets::key_value(
                "Each",
                &format_bytes(group.size),
            ));
            lines.push(widgets::key_value(
                "Total",
                &format_bytes(group.size * group.members.len() as u64),
            ));
            lines.push(widgets::key_value_styled(
                "Reclaimable",
                &format_bytes(group.wasted()),
                Style::default().fg(theme::AMBER),
            ));
            lines.push(widgets::key_value(
                "Hash",
                &crate::app::short_hash(&group.hash),
            ));
            lines.push(Line::from(Span::styled(
                String::new(),
                theme::faint(),
            )));
            lines.push(widgets::heading("members"));
            for id in group.members.iter().take(12) {
                let Some(node) = tree.node(*id) else {
                    continue;
                };
                lines.push(Line::from(Span::styled(
                    format!("  {}", widgets::fit(&node.name, inner.width as usize - 2)),
                    Style::default().fg(theme::TEXT_DIM),
                )));
            }
        }
        RowKind::DuplicateMember { group, .. } => {
            if let Some(node_id) = row.node {
                if let Some(node) = tree.node(node_id) {
                    let path = tree.path_of(node_id);
                    lines.push(widgets::heading("duplicate member"));
                    lines.push(Line::from(Span::styled(
                        node.name.clone(),
                        Style::default()
                            .fg(theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    )));
                    lines.push(Line::from(Span::styled(
                        widgets::fit(&path.display().to_string(), inner.width as usize),
                        Style::default().fg(theme::TEXT_FAINT),
                    )));
                    lines.push(Line::from(Span::styled(
                        String::new(),
                        theme::faint(),
                    )));
                    lines.push(widgets::key_value("Size", &format_bytes(node.size)));
                    lines.push(widgets::key_value(
                        "Modified",
                        &node
                            .mtime
                            .map(format_datetime)
                            .unwrap_or_else(|| "—".into()),
                    ));
                    if let Some(group) = app.duplicates.get(group) {
                        lines.push(widgets::key_value(
                            "Hash",
                            &crate::app::short_hash(&group.hash),
                        ));
                    }
                }
            }
        }
        RowKind::Node => {
            let Some(node_id) = row.node else { return };
            let Some(node) = tree.node(node_id) else {
                return;
            };
            let path = tree.path_of(node_id);
            let parent_total = node
                .parent
                .and_then(|p| tree.node(p))
                .map(|n| n.size)
                .unwrap_or(0);

            lines.push(Line::from(Span::styled(
                widgets::fit(&node.name, inner.width as usize),
                Style::default()
                    .fg(if node.is_dir { theme::OLIVE } else { theme::TEXT })
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                widgets::fit(&path.display().to_string(), inner.width as usize),
                Style::default().fg(theme::TEXT_FAINT),
            )));
            lines.push(Line::from(Span::styled(
                String::new(),
                theme::faint(),
            )));
            lines.push(widgets::key_value(
                "Type",
                if node.is_dir { "directory" } else { "file" },
            ));
            lines.push(widgets::key_value("Size", &format_bytes(node.size)));
            if node.parent.is_some() {
                lines.push(widgets::key_value(
                    "Of parent",
                    &format_percent(node.size, parent_total),
                ));
            }
            lines.push(widgets::key_value(
                "Files",
                &format_count(node.file_count),
            ));
            if node.is_dir {
                lines.push(widgets::key_value(
                    "Dirs",
                    &format_count(node.dir_count),
                ));
            }
            lines.push(widgets::key_value(
                "Modified",
                &node
                    .mtime
                    .map(format_datetime)
                    .unwrap_or_else(|| "—".into()),
            ));
            if let Some(mtime) = node.mtime {
                lines.push(Line::from(Span::styled(
                    format!("            {}", age_text(mtime, std::time::SystemTime::now())),
                    Style::default().fg(theme::TEXT_FAINT),
                )));
            }

            // Live metadata of the entry on disk.
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                use std::os::unix::fs::PermissionsExt;
                lines.push(widgets::key_value(
                    "Mode",
                    &format!("{:o}", meta.permissions().mode() & 0o7777),
                ));
                lines.push(widgets::key_value(
                    "Owner",
                    &format!("uid {} · gid {}", meta.uid(), meta.gid()),
                ));
            }

            if node.is_dir {
                lines.push(Line::from(Span::styled(
                    String::new(),
                    theme::faint(),
                )));
                lines.push(widgets::heading("largest children"));
                let mut children = node.children.clone();
                children.sort_by_key(|id| {
                    std::cmp::Reverse(tree.node(*id).map(|n| n.size).unwrap_or(0))
                });
                let mut shown = 0usize;
                for id in children {
                    let Some(child) = tree.node(id) else {
                        continue;
                    };
                    if child.size == 0 {
                        continue;
                    }
                    if shown >= 8 {
                        break;
                    }
                    shown += 1;
                    let fraction = if node.size == 0 {
                        0.0
                    } else {
                        child.size as f64 / node.size as f64
                    };
                    let bar = widgets::size_bar(fraction, 10, theme::share_color(fraction));
                    let mut spans = vec![Span::styled(
                        format!("  {:<20} ", widgets::fit(&child.name, 20)),
                        Style::default().fg(theme::TEXT_DIM),
                    )];
                    for span in bar.spans {
                        spans.push(span);
                    }
                    spans.push(Span::styled(
                        format!(" {}", format_bytes_short(child.size)),
                        Style::default().fg(theme::TEXT_FAINT),
                    ));
                    lines.push(Line::from(spans));
                }
                if shown == 0 {
                    lines.push(Line::from(Span::styled(
                        "  no content",
                        Style::default().fg(theme::TEXT_FAINT),
                    )));
                }
            }

            if node.flags & FLAG_MOUNT != 0 {
                lines.push(Line::from(Span::styled(
                    "  mount point — not scanned",
                    Style::default().fg(theme::RUST),
                )));
            }
        }
    }

    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        inner,
    );
}

/// The detail panel of the treemap screen.
fn draw_treemap_detail(
    frame: &mut Frame,
    app: &App,
    tree: &crate::fs::model::ScanTree,
    inner: Rect,
    selected_id: Option<u32>,
) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let dir = app.current_treemap_dir();
    let current = tree.node(dir);

    lines.push(widgets::heading("treemap"));
    if let Some(node) = current {
        lines.push(Line::from(Span::styled(
            widgets::fit(&node.name, inner.width as usize),
            Style::default()
                .fg(theme::OLIVE)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            widgets::fit(
                &tree.path_of(dir).display().to_string(),
                inner.width as usize,
            ),
            Style::default().fg(theme::TEXT_FAINT),
        )));
        lines.push(Line::from(Span::styled(
            String::new(),
            theme::faint(),
        )));
        lines.push(widgets::key_value("Size", &format_bytes(node.size)));
        lines.push(widgets::key_value(
            "Files",
            &format_count(node.file_count),
        ));
    }

    if let Some(id) = selected_id {
        if let Some(node) = tree.node(id) {
            lines.push(Line::from(Span::styled(
                String::new(),
                theme::faint(),
            )));
            lines.push(widgets::heading("selected"));
            lines.push(Line::from(Span::styled(
                widgets::fit(&node.name, inner.width as usize),
                Style::default()
                    .fg(theme::AMBER)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(widgets::key_value("Size", &format_bytes(node.size)));
            lines.push(widgets::key_value(
                "Type",
                if node.is_dir { "directory" } else { "file" },
            ));
            lines.push(widgets::key_value(
                "Modified",
                &node
                    .mtime
                    .map(format_datetime)
                    .unwrap_or_else(|| "—".into()),
            ));
        }
    }

    lines.push(Line::from(Span::styled(
        String::new(),
        theme::faint(),
    )));
    lines.push(Line::from(Span::styled(
        "  jk move · ⏎ drill in · ⌫ up",
        Style::default().fg(theme::TEXT_FAINT),
    )));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

// ---------------------------------------------------------------------------
// Footer
// ---------------------------------------------------------------------------

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let (text, style) = match &app.status {
        Some(status) => {
            let color = match status.kind {
                StatusKind::Info => theme::TEXT_DIM,
                StatusKind::Good => theme::OLIVE,
                StatusKind::Warn => theme::AMBER,
                StatusKind::Error => theme::RUST,
            };
            (status.text.clone(), Style::default().fg(color).bg(theme::BG))
        }
        None => (String::new(), Style::default().bg(theme::BG)),
    };

    let right = {
        let mut parts: Vec<String> = Vec::new();
        if !app.filters.is_empty() {
            parts.push(format!("filter: {}", app.filters.summary()));
        }
        if !app.search.is_empty() {
            parts.push(format!("search: {}", app.search));
        }
        parts.join("  ·  ")
    };

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" ", Style::default().bg(theme::BG)),
            Span::styled(text, style),
        ])),
        chunks[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("{right} "),
            Style::default().fg(theme::TEXT_FAINT).bg(theme::BG),
        )))
        .alignment(Alignment::Right),
        chunks[1],
    );
}

fn draw_help(frame: &mut Frame, app: &App, area: Rect) {
    // The bar has to fit into the available width: the most important hints
    // are kept, the rest is dropped when the terminal is narrow.
    let (primary, secondary): (Vec<(&str, &str)>, Vec<(&str, &str)>) = match &app.mode {
        Mode::Normal => (
            vec![
                ("↑↓ jk", "navigate"),
                ("⏎", "open"),
                ("⌫", "parent"),
                ("q", "quit"),
            ],
            vec![
                ("tab", "next view"),
                ("/", "search"),
                ("f", "filter"),
                ("s", "sort"),
                ("space", "mark"),
                ("x", "cleanup"),
                ("?", "help"),
                ("r", "rescan"),
                ("t", "treemap"),
                ("d", "duplicates"),
                ("1-9", "view"),
            ],
        ),
        Mode::Search(_) => (vec![("type", "query"), ("⏎", "apply"), ("esc", "cancel")], vec![]),
        Mode::Filter(_) => (
            vec![("tab", "next field"), ("⏎", "apply"), ("esc", "cancel")],
            vec![],
        ),
        Mode::Sort(_) => (
            vec![
                ("↑↓", "select"),
                ("d", "direction"),
                ("⏎", "apply"),
                ("esc", "cancel"),
            ],
            vec![],
        ),
        Mode::Cleanup(_) => (
            vec![("←→", "choose"), ("⏎", "confirm"), ("esc", "cancel")],
            vec![],
        ),
        Mode::ConfirmPermanent => (
            vec![("D", "delete permanently"), ("esc", "cancel")],
            vec![],
        ),
        Mode::Help => (vec![("any key", "close")], vec![]),
    };

    let width = area.width as usize;
    let entry_width = |entries: &[(&str, &str)]| -> usize {
        entries
            .iter()
            .map(|(key, action)| key.len() + action.len() + 5)
            .sum()
    };

    let mut kept = primary.clone();
    let mut extras = secondary.clone();
    while !extras.is_empty() && entry_width(&kept) + entry_width(&extras) > width {
        extras.pop();
    }
    kept.extend(extras);

    let mut spans: Vec<Span<'static>> = Vec::new();
    for (index, (key, action)) in kept.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(
                "  ·  ",
                Style::default().fg(theme::BORDER).bg(theme::BG),
            ));
        }
        spans.push(Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(theme::OLIVE)
                .bg(theme::BG)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {action}"),
            Style::default().fg(theme::TEXT_FAINT).bg(theme::BG),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

// ---------------------------------------------------------------------------
// Modals
// ---------------------------------------------------------------------------

fn draw_search(frame: &mut Frame, app: &App, draft: &str) {
    let area = widgets::popup_area(frame.area(), 70, 16);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::BORDER_ACTIVE))
        .style(Style::default().bg(theme::RAISED))
        .title(Span::styled(
            " Search ",
            Style::default()
                .fg(theme::OLIVE)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut line = Line::from(vec![
        Span::styled(
            "  query  ",
            Style::default().fg(theme::TEXT_FAINT),
        ),
        Span::styled(
            draft.to_string(),
            Style::default().fg(theme::TEXT),
        ),
        Span::styled(
            "▏",
            Style::default().fg(theme::AMBER),
        ),
    ]);
    if draft.is_empty() {
        line = Line::from(vec![
            Span::styled("  query  ", Style::default().fg(theme::TEXT_FAINT)),
            Span::styled(
                "name or path",
                Style::default().fg(theme::TEXT_FAINT),
            ),
            Span::styled("▏", Style::default().fg(theme::AMBER)),
        ]);
    }
    frame.render_widget(Paragraph::new(line), inner);
    let _ = app;
}

fn draw_filter(frame: &mut Frame, app: &App, form: &crate::app::FilterForm) {
    let area = widgets::popup_area(frame.area(), 60, 46);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::BORDER_ACTIVE))
        .style(Style::default().bg(theme::RAISED))
        .title(Span::styled(
            " Filter ",
            Style::default()
                .fg(theme::OLIVE)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(Span::styled(
        "  applied to the scan results, no rescan needed",
        Style::default().fg(theme::TEXT_FAINT),
    )));
    lines.push(Line::from(Span::styled(
        String::new(),
        Style::default().bg(theme::RAISED),
    )));
    for (index, field) in form.fields.iter().enumerate() {
        let focused = index == form.focus;
        let label_style = if focused {
            Style::default()
                .fg(theme::AMBER)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme::TEXT_DIM)
        };
        let value_style = if focused {
            Style::default().fg(theme::TEXT)
        } else {
            Style::default().fg(theme::TEXT_FAINT)
        };
        let mut value = field.value.clone();
        if focused {
            value.push('▏');
        }
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:<14}", field.label),
                label_style,
            ),
            Span::styled(format!("{value:<18}"), value_style),
            Span::styled(
                format!("  {}", field.hint),
                Style::default().fg(theme::TEXT_FAINT),
            ),
        ]));
    }
    lines.push(Line::from(Span::styled(
        String::new(),
        Style::default().bg(theme::RAISED),
    )));
    lines.push(Line::from(Span::styled(
        "  tab next field · enter apply · esc cancel",
        Style::default().fg(theme::TEXT_FAINT),
    )));
    frame.render_widget(Paragraph::new(lines), inner);
    let _ = app;
}

fn draw_sort(frame: &mut Frame, app: &App, menu: &crate::app::SortMenu) {
    let area = widgets::popup_area(frame.area(), 40, 40);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::BORDER_ACTIVE))
        .style(Style::default().bg(theme::RAISED))
        .title(Span::styled(
            " Sort ",
            Style::default()
                .fg(theme::OLIVE)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line<'static>> = Vec::new();
    for (index, key) in crate::views::SortKey::all().iter().enumerate() {
        let selected = index == menu.selected;
        let marker = if selected { "●" } else { "○" };
        let style = if selected {
            Style::default()
                .fg(theme::AMBER)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme::TEXT_DIM)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {marker} "), style),
            Span::styled(key.label().to_string(), style),
        ]));
    }
    lines.push(Line::from(Span::styled(
        String::new(),
        Style::default().bg(theme::RAISED),
    )));
    lines.push(Line::from(vec![
        Span::styled("  direction  ", Style::default().fg(theme::TEXT_FAINT)),
        Span::styled(
            if menu.descending {
                "descending"
            } else {
                "ascending"
            },
            Style::default().fg(theme::OLIVE),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        "  ↑↓ select · d direction · enter apply · esc cancel",
        Style::default().fg(theme::TEXT_FAINT),
    )));
    frame.render_widget(Paragraph::new(lines), inner);
    let _ = app;
}

fn draw_cleanup(frame: &mut Frame, app: &App, modal: &crate::app::CleanupModal) {
    let area = widgets::popup_area(frame.area(), 74, 62);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::BORDER_ACTIVE))
        .style(Style::default().bg(theme::RAISED))
        .title(Span::styled(
            " Cleanup ",
            Style::default()
                .fg(theme::OLIVE)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let tree = app.tree.lock().expect("tree lock poisoned");
    let mut total = 0u64;
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            format!("  {} entries", modal.items.len()),
            Style::default()
                .fg(theme::TEXT)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let list_height = inner.height.saturating_sub(8) as usize;
    for (index, id) in modal.items.iter().enumerate() {
        if index >= list_height {
            break;
        }
        let Some(node) = tree.node(*id) else {
            continue;
        };
        total += node.size;
        let path = tree.path_of(*id);
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:>9}  ", format_bytes_short(node.size)),
                Style::default().fg(theme::TEXT_DIM),
            ),
            Span::styled(
                widgets::fit(&path.display().to_string(), inner.width as usize - 14),
                Style::default().fg(theme::TEXT),
            ),
        ]));
    }

    lines.push(Line::from(Span::styled(
        String::new(),
        Style::default().bg(theme::RAISED),
    )));
    lines.push(Line::from(vec![
        Span::styled("  total  ", Style::default().fg(theme::TEXT_FAINT)),
        Span::styled(
            format_bytes(total),
            Style::default()
                .fg(theme::AMBER)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        String::new(),
        Style::default().bg(theme::RAISED),
    )));

    let actions = [
        (
            "Move to trash",
            format!("{}", app.settings.trash_dir.display()),
            true,
        ),
        (
            "Delete permanently",
            "irreversible, cannot be undone".to_string(),
            false,
        ),
        ("Cancel", "keep everything".to_string(), false),
    ];
    for (index, (name, hint, reversible)) in actions.iter().enumerate() {
        let selected = index == modal.action;
        let style = if selected {
            if *reversible {
                Style::default()
                    .fg(theme::OLIVE)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme::RED).add_modifier(Modifier::BOLD)
            }
        } else {
            Style::default().fg(theme::TEXT_DIM)
        };
        let marker = if selected { "▶" } else { " " };
        lines.push(Line::from(vec![
            Span::styled(format!(" {marker} "), style),
            Span::styled(format!("{name:<20}"), style),
            Span::styled(
                format!(" {hint}"),
                Style::default().fg(theme::TEXT_FAINT),
            ),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_confirm_permanent(frame: &mut Frame, app: &App) {
    let area = widgets::popup_area(frame.area(), 56, 30);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::RED))
        .style(Style::default().bg(theme::RAISED))
        .title(Span::styled(
            " Permanent deletion ",
            Style::default().fg(theme::RED).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let count = app.pending_cleanup.len();
    let bytes = app.marked_bytes();

    let lines = vec![
        Line::from(Span::styled(
            "  This cannot be undone.",
            Style::default()
                .fg(theme::RED)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            String::new(),
            Style::default().bg(theme::RAISED),
        )),
        Line::from(Span::styled(
            format!(
                "  {count} {} · {}",
                if count == 1 { "entry" } else { "entries" },
                format_bytes(bytes)
            ),
            Style::default().fg(theme::TEXT),
        )),
        Line::from(Span::styled(
            String::new(),
            Style::default().bg(theme::RAISED),
        )),
        Line::from(vec![
            Span::styled(
                "  press D to delete permanently",
                Style::default().fg(theme::AMBER),
            ),
        ]),
        Line::from(Span::styled(
            "  esc to cancel",
            Style::default().fg(theme::TEXT_FAINT),
        )),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_help_overlay(frame: &mut Frame, app: &App) {
    let area = widgets::popup_area(frame.area(), 70, 80);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme::BORDER_ACTIVE))
        .style(Style::default().bg(theme::RAISED))
        .title(Span::styled(
            " SCOUR — find what's buried ",
            Style::default()
                .fg(theme::OLIVE)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let sections: Vec<(&str, Vec<(&str, &str)>)> = vec![
        (
            "navigation",
            vec![
                ("↑ ↓ / j k", "move the selection"),
                ("enter", "open a directory"),
                ("backspace / h", "go to the parent"),
                ("tab / shift+tab", "next / previous view"),
                ("1 … 9", "jump to a view"),
                ("home / end", "first / last row"),
            ],
        ),
        (
            "discovery",
            vec![
                ("2", "largest files"),
                ("3", "largest directories"),
                ("4", "oldest files"),
                ("5", "recently modified"),
                ("6", "empty directories"),
                ("7", "file types"),
                ("8 / d", "duplicates"),
                ("9 / t", "treemap"),
            ],
        ),
        (
            "analysis",
            vec![
                ("/", "search by name or path"),
                ("f", "filter by size, age, extension"),
                ("s", "sort options"),
            ],
        ),
        (
            "cleanup",
            vec![
                ("space", "mark an entry"),
                ("x", "open the cleanup dialog"),
                ("c", "clear all marks"),
            ],
        ),
        (
            "general",
            vec![
                ("esc", "cancel / clear"),
                ("ctrl+c", "quit"),
                ("q", "quit"),
            ],
        ),
    ];

    let mut lines: Vec<Line<'static>> = Vec::new();
    for (title, entries) in sections {
        lines.push(widgets::heading(title));
        for (key, action) in entries {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {key:<16}"),
                    Style::default().fg(theme::OLIVE),
                ),
                Span::styled(action.to_string(), Style::default().fg(theme::TEXT_DIM)),
            ]));
        }
        lines.push(Line::from(Span::styled(
            String::new(),
            Style::default().bg(theme::RAISED),
        )));
    }
    lines.push(Line::from(Span::styled(
        "  press any key to close",
        Style::default().fg(theme::TEXT_FAINT),
    )));

    frame.render_widget(
        Paragraph::new(lines).scroll((0, 0)),
        inner,
    );
    let _ = app;
}
