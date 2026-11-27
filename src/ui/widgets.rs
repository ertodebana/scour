//! Small reusable widgets.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::util::human::truncate_columns;
use crate::ui::theme;

/// A proportional size bar.
///
/// The filled part is drawn with a block character, the remainder as a faint
/// dotted track, so the bar stays readable in a monochrome terminal.
pub fn size_bar(fraction: f64, width: usize, color: ratatui::style::Color) -> Line<'static> {
    let width = width.max(1);
    let filled = ((fraction.clamp(0.0, 1.0)) * width as f64).round() as usize;
    let filled = filled.min(width);
    let mut spans = Vec::with_capacity(2);
    if filled > 0 {
        spans.push(Span::styled(
            "█".repeat(filled),
            Style::default().fg(color),
        ));
    }
    if filled < width {
        spans.push(Span::styled(
            "·".repeat(width - filled),
            Style::default().fg(theme::TEXT_FAINT),
        ));
    }
    Line::from(spans)
}

/// A `label   value` line with the label dimmed and the value in body text.
pub fn key_value(label: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<12}"), theme::faint()),
        Span::styled(value.to_string(), theme::text()),
    ])
}

/// A `label   value` line with a custom value style.
pub fn key_value_styled(label: &str, value: &str, style: Style) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<12}"), theme::faint()),
        Span::styled(value.to_string(), style),
    ])
}

/// A horizontal rule.
pub fn rule(width: usize) -> Line<'static> {
    Line::from(Span::styled(
        "─".repeat(width.max(1)),
        Style::default().fg(theme::BORDER),
    ))
}

/// A section heading inside the detail panel.
pub fn heading(text: &str) -> Line<'static> {
    Line::from(Span::styled(
        text.to_uppercase(),
        Style::default()
            .fg(theme::OLIVE)
            .add_modifier(ratatui::style::Modifier::BOLD),
    ))
}

/// Shorten a text so that it fits into `width` columns.
pub fn fit(text: &str, width: usize) -> String {
    truncate_columns(text, width)
}

/// A rectangle centred inside `area`, with the given percentage size.
pub fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

/// A popup area that keeps a sensible aspect ratio on small terminals.
pub fn popup_area(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let mut rect = centered_rect(percent_x, percent_y, area);
    if rect.width < 30 {
        rect.width = area.width.saturating_sub(2).min(60);
        rect.x = area.x + area.width.saturating_sub(rect.width) / 2;
    }
    if rect.height < 8 {
        rect.height = area.height.saturating_sub(2).min(16);
        rect.y = area.y + area.height.saturating_sub(rect.height) / 2;
    }
    rect
}

/// Format a byte count with a unit suffix.
pub fn size_label(bytes: u64) -> String {
    crate::util::human::format_bytes(bytes)
}
