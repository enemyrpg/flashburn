//! The parts of the wizard that are the same on every screen: the step header,
//! the key-binding footer, the help overlay, and a few small drawing helpers.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use super::state::Screen;

/// Program name shown at the left of the header when there is room for it.
const APP_NAME: &str = " flashburn ";

/// Separator drawn between two steps in the header.
const STEP_SEPARATOR: &str = "›";

/// The key and mouse reference shown by the help overlay, as `(input, what
/// it does)`. An empty input marks a section heading. Kept short enough to
/// fit the smallest terminal the wizard accepts.
const HELP: &[(&str, &str)] = &[
    ("", "Keyboard"),
    ("↑ ↓  k j", "move"),
    ("Enter", "open, select, press"),
    ("Esc  Backspace", "back / up a directory"),
    ("Tab  Shift+Tab", "next / previous field"),
    ("← →  Space", "change a choice"),
    ("/", "filter files or type a path"),
    (".", "show hidden files"),
    ("a", "show all disks"),
    ("?  F1", "help (F1 while typing)"),
    ("q  Ctrl+C", "quit (Ctrl+C while typing)"),
    ("", "Mouse"),
    ("Click", "select, focus, press"),
    ("Second click", "open the selected row"),
    ("Burn button", "click twice to burn"),
    ("Step in header", "go back to that step"),
    ("Wheel", "scroll a list"),
];

/// Display width of `text` in terminal cells.
pub fn text_width(text: &str) -> usize {
    text.width()
}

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
    let step_label = |i: usize, step: Screen| format!(" {} {} ", i + 1, step.title());
    let steps_width: usize = Screen::ALL
        .into_iter()
        .enumerate()
        .map(|(i, step)| text_width(&step_label(i, step)))
        .sum::<usize>()
        + Screen::ALL.len()
        - 1;

    // The program name is the first thing to go when space is tight.
    let mut spans = Vec::new();
    let mut x = area.x;
    if steps_width + APP_NAME.len() <= area.width as usize {
        spans.push(Span::styled(
            APP_NAME,
            Style::new().add_modifier(Modifier::BOLD),
        ));
        x += APP_NAME.len() as u16;
    }

    let mut step_areas = Vec::new();
    for (i, step) in Screen::ALL.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(
                STEP_SEPARATOR,
                Style::new().fg(Color::DarkGray),
            ));
            x = x.saturating_add(1);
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

        let span = Span::styled(step_label(i, step), style);
        let width = span.width() as u16;
        if x < area.right() {
            let visible = width.min(area.right() - x);
            step_areas.push((Rect::new(x, area.y, visible, 1), step));
        }
        x = x.saturating_add(width);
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

/// The spans of one footer hint and their total width.
fn hint_spans(key: &str, action: &str) -> (Vec<Span<'static>>, usize) {
    let spans = vec![
        Span::raw(" "),
        Span::styled(key.to_owned(), Style::new().add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {action} "), Style::new().fg(Color::DarkGray)),
    ];
    let width = spans.iter().map(Span::width).sum();
    (spans, width)
}

/// Draw the footer listing `(key, action)` bindings.
///
/// The `global` bindings are always shown, at the right edge. The `hints` for
/// the current screen fill the rest from the left; the ones that do not fit
/// are left out, last first.
pub fn render_footer(
    frame: &mut Frame,
    area: Rect,
    hints: &[(&str, &str)],
    global: &[(&str, &str)],
) {
    let (global_spans, global_width): (Vec<_>, Vec<_>) =
        global.iter().map(|(k, a)| hint_spans(k, a)).unzip();
    let global_width: usize = global_width.iter().sum();
    let global_width = global_width.min(area.width as usize) as u16;

    let left_area = Rect {
        width: area.width - global_width,
        ..area
    };
    let right_area = Rect {
        x: area.x + left_area.width,
        width: global_width,
        ..area
    };

    let mut spans = Vec::new();
    let mut used = 0;
    for (key, action) in hints {
        let (hint, width) = hint_spans(key, action);
        if used + width > left_area.width as usize {
            break;
        }
        used += width;
        spans.extend(hint);
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), left_area);
    frame.render_widget(
        Paragraph::new(Line::from(
            global_spans.into_iter().flatten().collect::<Vec<_>>(),
        )),
        right_area,
    );
}

/// Draw the key and mouse reference on top of whatever is in `area`.
pub fn render_help(frame: &mut Frame, area: Rect) {
    let key_width = HELP.iter().map(|(k, _)| text_width(k)).max().unwrap_or(0);
    let lines: Vec<Line> = HELP
        .iter()
        .map(|(input, action)| {
            if input.is_empty() {
                Line::styled(
                    *action,
                    Style::new()
                        .add_modifier(Modifier::BOLD)
                        .add_modifier(Modifier::UNDERLINED),
                )
            } else {
                Line::from(vec![
                    Span::styled(
                        format!(" {input}{} ", " ".repeat(key_width - text_width(input) + 1)),
                        Style::new().add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(*action),
                ])
            }
        })
        .collect();

    let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 4;
    let height = lines.len() as u16 + 2;
    let popup = centered(area, width, height);

    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .title(" Help ")
                .title_bottom(" any key closes "),
        ),
        popup,
    );
}

/// A rectangle of at most `width` by `height`, centred in `area`.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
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

/// Shorten `text` to at most `max` terminal cells by dropping its beginning,
/// which for paths keeps the most specific part visible.
pub fn ellipsize_start(text: &str, max: usize) -> String {
    if text_width(text) <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut width = 1; // the ellipsis
    let mut tail: Vec<char> = Vec::new();
    for c in text.chars().rev() {
        let w = c.width().unwrap_or(0);
        if width + w > max {
            break;
        }
        width += w;
        tail.push(c);
    }
    std::iter::once('…').chain(tail.into_iter().rev()).collect()
}

/// Shorten `text` to at most `max` terminal cells by dropping its end.
pub fn ellipsize_end(text: &str, max: usize) -> String {
    if text_width(text) <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut width = 1; // the ellipsis
    let mut head = String::new();
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if width + w > max {
            break;
        }
        width += w;
        head.push(c);
    }
    head.push('…');
    head
}

/// Format a byte count the same way on every wizard screen: decimal units
/// with one decimal place, such as `3 B`, `41.9 MB` or `1.0 TB`.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    // Step up while the value would print as 1000.0 or more.
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Draw a `label path  (details)` line, shortening the path to fit.
pub fn render_summary_line(
    frame: &mut Frame,
    area: Rect,
    label: &str,
    value: Option<(String, String)>,
) {
    let mut spans = vec![Span::styled(
        label.to_owned(),
        Style::new().fg(Color::DarkGray),
    )];
    match value {
        Some((path, details)) => {
            // The path may use at least half the line; the details get the
            // rest and are shortened first.
            let available = (area.width as usize).saturating_sub(text_width(label));
            let path_share = text_width(&path).min(available / 2);
            let details_room = (available - path_share).saturating_sub(4);
            let details = format!("  ({})", ellipsize_end(&details, details_room));
            let room = available.saturating_sub(text_width(&details));
            spans.push(Span::styled(
                ellipsize_start(&path, room),
                Style::new().add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::raw(details));
        }
        None => spans.push(Span::raw("none selected")),
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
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
    fn ellipsize_start_keeps_the_end() {
        assert_eq!(
            ellipsize_start("/home/user/image.iso", 40),
            "/home/user/image.iso"
        );
        assert_eq!(ellipsize_start("/home/user/image.iso", 10), "…image.iso");
        assert_eq!(ellipsize_start("abc", 0), "");
        assert_eq!(ellipsize_start("abc", 1), "…");
    }

    #[test]
    fn ellipsize_end_keeps_the_start() {
        assert_eq!(ellipsize_end("debian.iso", 40), "debian.iso");
        assert_eq!(ellipsize_end("debian-13-netinst.iso", 10), "debian-13…");
        assert_eq!(ellipsize_end("abc", 0), "");
    }

    #[test]
    fn ellipsize_counts_terminal_cells_not_chars() {
        // Each of these characters is two cells wide.
        let wide = "日本語のファイル名.iso";
        for max in 0..30 {
            assert!(text_width(&ellipsize_start(wide, max)) <= max, "{max}");
            assert!(text_width(&ellipsize_end(wide, max)) <= max, "{max}");
        }
        assert_eq!(ellipsize_end(wide, 7), "日本語…");
        assert_eq!(ellipsize_start(wide, 7), "…名.iso");
    }

    #[test]
    fn sizes_use_one_decimal_and_decimal_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(999), "999 B");
        assert_eq!(format_size(1000), "1.0 KB");
        assert_eq!(format_size(1_048_576), "1.0 MB");
        assert_eq!(format_size(41_943_040), "41.9 MB");
        assert_eq!(format_size(999_949), "999.9 KB");
        assert_eq!(format_size(999_950), "1.0 MB");
        assert_eq!(format_size(1_000_204_886_016), "1.0 TB");
        assert_eq!(format_size(u64::MAX), "18.4 EB");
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
