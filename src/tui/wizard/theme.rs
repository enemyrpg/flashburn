//! Every colour and text attribute the wizard uses, in one place.
//!
//! The wizard only ever uses the terminal's own palette: the default
//! foreground and background, the named ANSI colours, and the bold, dim,
//! reversed and underlined attributes. It never uses RGB or 256-colour values
//! and never paints a fixed background, so it follows the terminal's theme,
//! light or dark. Solid blocks are made with reversed video, which lets the
//! terminal pick a readable contrast.
//!
//! If the `NO_COLOR` environment variable is set to a non-empty value, no
//! colour is used at all and the attributes carry the meaning.

use std::cell::Cell;

use ratatui::style::{Color, Modifier, Style};

/// Highlights: the active section, the focused control, the Burn button.
const ACCENT: Color = Color::Yellow;
/// Things that are done or good.
const SUCCESS: Color = Color::Green;
/// Destructive actions and errors.
const DANGER: Color = Color::Red;
/// Folders and usage bars.
const INFO: Color = Color::Blue;

thread_local! {
    /// Whether colours are in use on this thread. [`None`] until first asked,
    /// then decided by the environment.
    static COLOR: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether colours are in use, per the `NO_COLOR` convention.
pub fn color_enabled() -> bool {
    COLOR.with(|c| {
        c.get().unwrap_or_else(|| {
            let enabled = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
            c.set(Some(enabled));
            enabled
        })
    })
}

/// Force colours on or off for the current thread, regardless of the
/// environment.
#[cfg(test)]
pub fn set_color_enabled(enabled: bool) {
    COLOR.with(|c| c.set(Some(enabled)));
}

/// `color` as a foreground, or nothing when colours are off.
fn fg(color: Color) -> Style {
    if color_enabled() {
        Style::new().fg(color)
    } else {
        Style::new()
    }
}

/// Ordinary text.
pub fn plain() -> Style {
    Style::new()
}

/// Emphasised text.
pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// Secondary text: details, hints, inactive borders.
pub fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

/// Accent-coloured text.
pub fn accent() -> Style {
    fg(ACCENT).add_modifier(Modifier::BOLD)
}

/// A solid accent block, for the chosen value of a control and the Burn
/// button.
pub fn accent_block() -> Style {
    fg(ACCENT)
        .add_modifier(Modifier::REVERSED)
        .add_modifier(Modifier::BOLD)
}

/// The inside of the ready Burn button: a solid accent fill.
///
/// Not bold, unlike [`accent_block`]: some terminals brighten bold text and
/// some brighten its reversed background too, and the fill has to be the
/// very same colour as the half blocks of [`button_edge`] around it.
pub fn button_fill() -> Style {
    fg(ACCENT).add_modifier(Modifier::REVERSED)
}

/// The half-block characters that form the edge of the ready Burn button.
/// Their foreground is the colour that [`button_fill`] shows as background.
pub fn button_edge() -> Style {
    fg(ACCENT)
}

/// Text for things that are done or verified.
pub fn success() -> Style {
    fg(SUCCESS)
}

/// Text for warnings about destruction and for errors.
pub fn danger() -> Style {
    fg(DANGER).add_modifier(Modifier::BOLD)
}

/// A solid block for the destructive button.
pub fn danger_block() -> Style {
    fg(DANGER)
        .add_modifier(Modifier::REVERSED)
        .add_modifier(Modifier::BOLD)
}

/// Folder names.
pub fn folder() -> Style {
    fg(INFO).add_modifier(Modifier::BOLD)
}

/// Names of files of the kind being looked for (disk images, hash files).
pub fn wanted_file() -> Style {
    fg(SUCCESS)
}

/// The filled part of a usage bar.
pub fn bar() -> Style {
    fg(INFO)
}

/// The selected row of a list. Solid while the list has the focus, merely
/// emphasised otherwise.
pub fn selection(focused: bool) -> Style {
    if focused {
        Style::new()
            .add_modifier(Modifier::REVERSED)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    }
}

/// The border of a card or panel.
pub fn border(active: bool) -> Style {
    if active { accent() } else { dim() }
}

/// A key name in the bottom bar or the help.
pub fn key() -> Style {
    bold()
}

/// Whether `color` belongs to the terminal's own palette: the default colour
/// or one of the sixteen named ANSI colours.
#[cfg(test)]
pub fn is_terminal_palette(color: Color) -> bool {
    matches!(
        color,
        Color::Reset
            | Color::Black
            | Color::Red
            | Color::Green
            | Color::Yellow
            | Color::Blue
            | Color::Magenta
            | Color::Cyan
            | Color::Gray
            | Color::DarkGray
            | Color::LightRed
            | Color::LightGreen
            | Color::LightYellow
            | Color::LightBlue
            | Color::LightMagenta
            | Color::LightCyan
            | Color::White
    )
}
