//! The parts of the wizard that are the same on every screen: the step header,
//! the key-binding footer, and a few small drawing helpers.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use super::state::Screen;

/// Program name shown at the left of the header.
const APP_NAME: &str = " flashburn ";

/// Separator drawn between two steps in the header.
const STEP_SEPARATOR: &str = "›";

/// Draw the header listing every step with `current` highlighted.
///
/// Steps for which `can_visit` is false are dimmed. Returns where each step
/// was drawn so mouse clicks can be mapped back to a step.
pub fn render_header(
    frame: &mut Frame,
    area: Rect,
    current: Screen,
    can_visit: &dyn Fn(Screen) -> bool,
) -> Vec<(Rect, Screen)> {
    let mut spans = vec![Span::styled(
        APP_NAME,
        Style::new().add_modifier(Modifier::BOLD),
    )];
    let mut step_areas = Vec::new();
    let mut x = area.x + APP_NAME.len() as u16;

    for (i, step) in Screen::ALL.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(
                STEP_SEPARATOR,
                Style::new().fg(Color::DarkGray),
            ));
            x += 1;
        }

        let style = if step == current {
            Style::new()
                .add_modifier(Modifier::BOLD)
                .add_modifier(Modifier::REVERSED)
        } else if can_visit(step) {
            Style::new()
        } else {
            Style::new().fg(Color::DarkGray)
        };

        let span = Span::styled(format!(" {} {} ", i + 1, step.title()), style);
        let width = span.width() as u16;
        if x < area.right() {
            let visible = width.min(area.right() - x);
            step_areas.push((Rect::new(x, area.y, visible, 1), step));
        }
        x += width;
        spans.push(span);
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(Block::new().borders(Borders::BOTTOM)),
        area,
    );

    step_areas
}

/// A push button, highlighted when it has the focus.
pub fn button(label: &str, focused: bool) -> Span<'static> {
    let style = if focused {
        Style::new()
            .add_modifier(Modifier::BOLD)
            .add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
    };
    Span::styled(format!("[ {label} ]"), style)
}

/// Draw the footer listing the given `(key, action)` bindings.
pub fn render_footer(frame: &mut Frame, area: Rect, hints: &[(&str, &str)]) {
    let mut spans = Vec::new();
    for (key, action) in hints {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            *key,
            Style::new().add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {action} "),
            Style::new().fg(Color::DarkGray),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Style of the highlighted row in a list. Dimmer when the list is not the
/// focused field.
pub fn selection_style(focused: bool) -> Style {
    if focused {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new().add_modifier(Modifier::UNDERLINED)
    }
}

/// Shorten `text` to at most `max` characters by dropping its beginning,
/// which for paths keeps the most specific part visible.
pub fn ellipsize_start(text: &str, max: usize) -> String {
    let len = text.chars().count();
    if len <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let tail: String = text.chars().skip(len - (max - 1)).collect();
    format!("…{tail}")
}

/// Map a mouse row to an index into a scrolled list.
///
/// `rows` is where the list rows are drawn, `offset` the index of the first
/// row drawn there, and `len` the number of items in the list.
pub fn row_at(rows: Rect, offset: usize, len: usize, column: u16, row: u16) -> Option<usize> {
    if !rows.contains((column, row).into()) {
        return None;
    }
    let index = offset + (row - rows.y) as usize;
    (index < len).then_some(index)
}

/// Move a list selection by `delta` rows, clamped to the list.
pub fn step_selection(selected: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let current = selected.unwrap_or(0) as isize;
    Some((current + delta).clamp(0, len as isize - 1) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipsize_keeps_the_end() {
        assert_eq!(
            ellipsize_start("/home/user/image.iso", 40),
            "/home/user/image.iso"
        );
        assert_eq!(ellipsize_start("/home/user/image.iso", 10), "…image.iso");
        assert_eq!(ellipsize_start("abc", 0), "");
    }

    #[test]
    fn step_selection_clamps() {
        assert_eq!(step_selection(None, 0, 1), None);
        assert_eq!(step_selection(Some(0), 3, -1), Some(0));
        assert_eq!(step_selection(Some(1), 3, 5), Some(2));
        assert_eq!(step_selection(None, 3, 1), Some(1));
    }

    #[test]
    fn row_at_accounts_for_scroll_offset() {
        let rows = Rect::new(2, 5, 20, 4);
        assert_eq!(row_at(rows, 10, 100, 3, 5), Some(10));
        assert_eq!(row_at(rows, 10, 100, 3, 8), Some(13));
        assert_eq!(row_at(rows, 10, 12, 3, 8), None);
        assert_eq!(row_at(rows, 0, 100, 3, 9), None);
        assert_eq!(row_at(rows, 0, 100, 0, 5), None);
    }
}
