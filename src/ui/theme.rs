//! Visual language of SCOUR: a dark, low-glare palette borrowed from
//! oscilloscopes, field notebooks and forensic toolkits.

use ratatui::style::{Color, Modifier, Style};

/// Page background.
pub const BG: Color = Color::Rgb(13, 16, 20);
/// Panel background, one step above the page.
pub const PANEL: Color = Color::Rgb(18, 22, 28);
/// Panel background used for raised elements (popups, selected rows).
pub const RAISED: Color = Color::Rgb(26, 31, 38);
/// Inactive border.
pub const BORDER: Color = Color::Rgb(42, 50, 58);
/// Active border.
pub const BORDER_ACTIVE: Color = Color::Rgb(122, 139, 79);
/// Primary body text.
pub const TEXT: Color = Color::Rgb(198, 204, 211);
/// Secondary text.
pub const TEXT_DIM: Color = Color::Rgb(122, 132, 144);
/// Tertiary text, used for units and hints.
pub const TEXT_FAINT: Color = Color::Rgb(82, 91, 102);
/// Muted olive, the primary accent.
pub const OLIVE: Color = Color::Rgb(143, 163, 92);
/// Dimmer olive for tracks and separators.
pub const OLIVE_DIM: Color = Color::Rgb(78, 91, 55);
/// Amber, used for the active selection.
pub const AMBER: Color = Color::Rgb(214, 170, 74);
/// Rust, used for warnings.
pub const RUST: Color = Color::Rgb(196, 106, 62);
/// Restrained red, used only for destructive actions.
pub const RED: Color = Color::Rgb(181, 74, 64);
/// Cool slate, used for informational notes.
pub const SLATE: Color = Color::Rgb(104, 138, 158);
/// Faint fill used inside treemap cells.
pub const CELL_FILL: Color = Color::Rgb(30, 36, 43);
/// Faint fill used inside the selected treemap cell.
pub const CELL_FILL_ACTIVE: Color = Color::Rgb(58, 50, 28);

/// Standard body style.
pub fn text() -> Style {
    Style::default().fg(TEXT).bg(PANEL)
}

/// Dimmed body style.
pub fn dim() -> Style {
    Style::default().fg(TEXT_DIM).bg(PANEL)
}

/// Faint body style.
pub fn faint() -> Style {
    Style::default().fg(TEXT_FAINT).bg(PANEL)
}

/// The accent used for headings and titles.
pub fn accent() -> Style {
    Style::default().fg(OLIVE).bg(PANEL)
}

/// The style used for the highlighted row.
pub fn selection() -> Style {
    Style::default()
        .fg(AMBER)
        .bg(RAISED)
        .add_modifier(Modifier::BOLD)
}

/// Border style for an inactive panel.
pub fn border() -> Style {
    Style::default().fg(BORDER).bg(PANEL)
}

/// Border style for the focused panel.
pub fn border_active() -> Style {
    Style::default().fg(BORDER_ACTIVE).bg(PANEL)
}

/// Title style for an inactive panel.
pub fn title() -> Style {
    Style::default()
        .fg(TEXT_DIM)
        .bg(PANEL)
        .add_modifier(Modifier::BOLD)
}

/// Title style for the focused panel.
pub fn title_active() -> Style {
    Style::default()
        .fg(OLIVE)
        .bg(PANEL)
        .add_modifier(Modifier::BOLD)
}

/// A style that reads well on the raised background of popups.
pub fn popup() -> Style {
    Style::default().fg(TEXT).bg(RAISED)
}

/// Destructive action style.
pub fn destructive() -> Style {
    Style::default()
        .fg(RED)
        .bg(PANEL)
        .add_modifier(Modifier::BOLD)
}

/// Reversible action style.
pub fn reversible() -> Style {
    Style::default()
        .fg(OLIVE)
        .bg(PANEL)
        .add_modifier(Modifier::BOLD)
}

/// Pick an accent colour for a share of the parent (0.0 ..= 1.0).
pub fn share_color(share: f64) -> Color {
    if share >= 0.5 {
        AMBER
    } else if share >= 0.1 {
        OLIVE
    } else if share >= 0.01 {
        SLATE
    } else {
        TEXT_FAINT
    }
}
