//! The parts of the wizard that are the same whatever section is showing:
//! the top and bottom bars, panels, pop-ups, the help, and small text helpers.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use super::theme;

/// Program name shown in the top bar.
const APP_NAME: &str = "flashburn";

/// The key and mouse reference shown by the help overlay, as `(input, what
/// it does)`. An empty input marks a section heading. Kept short enough to
/// fit the smallest terminal the wizard accepts.
const HELP: &[(&str, &str)] = &[
    ("", "Keyboard"),
    ("Tab  Shift+Tab", "next / previous section"),
    ("1  2  3", "Image, Drive, Options"),
    ("↑ ↓  k j", "move"),
    ("Enter", "open, select, press"),
    ("← →  Space", "change an option"),
    ("Esc  Backspace", "back / up a directory"),
    ("/   .", "filter or type a path / hidden files"),
    ("a", "show internal drives too"),
    ("b", "burn (asks first)"),
    ("?  F1", "help (F1 while typing)"),
    ("q  Ctrl+C", "quit (Ctrl+C while typing)"),
    ("", "Mouse"),
    ("Click", "select, focus, press"),
    ("Second click", "open or choose the selected row"),
    ("Erase and burn", "click twice to burn"),
    ("Wheel", "scroll a list"),
];

/// Display width of `text` in terminal cells.
pub fn text_width(text: &str) -> usize {
    text.width()
}

/// `(key, action)` pairs for the bottom bar.
pub type Hints = Vec<(&'static str, &'static str)>;

/// Which always-available keys the top bar advertises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopKeys {
    /// `?` for help and `q` to quit.
    Normal,
    /// Text is being typed, where `?` and `q` are text: `F1` and `Ctrl+C`.
    Typing,
    /// A write is running or has ended: only `q`.
    Progress,
    /// A password is being asked for: only `Ctrl+C`.
    Password,
}

/// Draw the top bar: program name and version on the left, the always
/// available keys on the right, and a thin rule underneath.
pub fn render_top_bar(frame: &mut Frame, area: Rect, keys: TopKeys) {
    let [bar, rule] = split_rows(area, 1);
    let left = Line::from(vec![
        Span::styled(format!(" {APP_NAME}"), theme::accent()),
        Span::styled(format!(" {}", env!("CARGO_PKG_VERSION")), theme::dim()),
    ]);
    let pairs: &[(&str, &str)] = match keys {
        TopKeys::Normal => &[("?", "help"), ("q", "quit")],
        TopKeys::Typing => &[("F1", "help"), ("Ctrl+C", "quit")],
        TopKeys::Progress => &[("q", "quit")],
        TopKeys::Password => &[("Ctrl+C", "quit")],
    };
    let mut spans = Vec::new();
    for (i, (key, action)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("   "));
        }
        spans.push(Span::styled(*key, theme::key()));
        spans.push(Span::styled(format!(" {action}"), theme::dim()));
    }
    spans.push(Span::raw(" "));
    render_left_right(frame, bar, left, Line::from(spans));
    render_rule(frame, rule);
}

/// Draw the bottom bar: a notice if there is one, otherwise the key hints
/// for what is on screen. Hints that do not fit are left out, last first.
pub fn render_bottom_bar(
    frame: &mut Frame,
    area: Rect,
    hints: &[(&str, &str)],
    notice: Option<&str>,
) {
    if let Some(notice) = notice {
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(
                    " ! {}",
                    ellipsize_end(notice, (area.width as usize).saturating_sub(3))
                ),
                theme::danger(),
            )),
            area,
        );
        return;
    }

    let mut spans = Vec::new();
    let mut used = 0;
    for (key, action) in hints {
        let hint = [
            Span::raw(" "),
            Span::styled((*key).to_owned(), theme::key()),
            Span::styled(format!(" {action}  "), theme::dim()),
        ];
        let width: usize = hint.iter().map(Span::width).sum();
        if used + width > area.width as usize {
            break;
        }
        used += width;
        spans.extend(hint);
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Draw `left` at the left edge of `area` and `right` at its right edge. If
/// they do not both fit, `right` wins and `left` is cut short.
pub fn render_left_right(frame: &mut Frame, area: Rect, left: Line, right: Line) {
    let right_width = (right.width() as u16).min(area.width);
    let left_area = Rect {
        width: area.width - right_width,
        ..area
    };
    let right_area = Rect {
        x: area.x + left_area.width,
        width: right_width,
        ..area
    };
    frame.render_widget(Paragraph::new(left), left_area);
    frame.render_widget(Paragraph::new(right), right_area);
}

/// Draw a thin horizontal rule across `area`.
pub fn render_rule(frame: &mut Frame, area: Rect) {
    frame.render_widget(
        Paragraph::new("─".repeat(area.width as usize)).style(theme::dim()),
        area,
    );
}

/// Split `area` into its first `height` rows and the rest.
pub fn split_rows(area: Rect, height: u16) -> [Rect; 2] {
    let height = height.min(area.height);
    [
        Rect { height, ..area },
        Rect {
            y: area.y + height,
            height: area.height - height,
            ..area
        },
    ]
}

/// Split `area` into everything but its last `height` rows, and those rows.
pub fn split_rows_from_bottom(area: Rect, height: u16) -> [Rect; 2] {
    let height = height.min(area.height);
    let [top, bottom] = split_rows(area, area.height - height);
    [top, bottom]
}

/// Draw the frame of the main panel, with a bold `title` at the left of its
/// first line and a dim `note` at the right. Returns the area for the
/// panel's content.
pub fn render_panel(frame: &mut Frame, area: Rect, title: &str, note: &str, active: bool) -> Rect {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border(active));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    // One column of padding inside the frame.
    let inner = Rect {
        x: inner.x.saturating_add(1),
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let [title_area, content] = split_rows(inner, 1);
    let note_room = (title_area.width as usize).saturating_sub(text_width(title) + 2);
    render_left_right(
        frame,
        title_area,
        Line::styled(title.to_owned(), theme::bold()),
        Line::styled(ellipsize_end(note, note_room), theme::dim()),
    );
    content
}

/// Dim everything drawn so far, to make a pop-up stand out.
pub fn dim_everything(frame: &mut Frame) {
    let area = frame.area();
    let buffer = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buffer[(x, y)];
            cell.modifier.remove(Modifier::BOLD | Modifier::REVERSED);
            cell.modifier.insert(Modifier::DIM);
        }
    }
}

/// Draw an empty pop-up of at most `width` by `height` in the middle of the
/// dimmed screen and return the area inside its border.
pub fn render_popup(
    frame: &mut Frame,
    width: u16,
    height: u16,
    title: &str,
    title_style: Style,
    border_style: Style,
) -> Rect {
    dim_everything(frame);
    let popup = centered(frame.area(), width, height);
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border_style)
        .title(Span::styled(format!(" {title} "), title_style));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    Rect {
        x: inner.x.saturating_add(1),
        width: inner.width.saturating_sub(2),
        ..inner
    }
}

/// Draw the key and mouse reference on top of the dimmed screen.
pub fn render_help(frame: &mut Frame) {
    let key_width = HELP.iter().map(|(k, _)| text_width(k)).max().unwrap_or(0);
    let lines: Vec<Line> = HELP
        .iter()
        .map(|(input, action)| {
            if input.is_empty() {
                Line::styled(*action, theme::accent())
            } else {
                Line::from(vec![
                    Span::styled(
                        format!("{input}{}  ", " ".repeat(key_width - text_width(input))),
                        theme::key(),
                    ),
                    Span::raw(*action),
                ])
            }
        })
        .collect();

    let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 4;
    let height = lines.len() as u16 + 2;
    let inner = render_popup(
        frame,
        width,
        height,
        "Help",
        theme::bold(),
        theme::border(true),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

/// A rectangle of at most `width` by `height`, centred in `area`.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// A horizontal bar `width` cells wide with `ratio` of it filled.
pub fn bar_spans(ratio: f64, width: usize, filled: Style) -> Vec<Span<'static>> {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cells = (ratio * width as f64).round() as usize;
    vec![
        Span::styled("█".repeat(cells), filled),
        Span::styled("░".repeat(width - cells), theme::dim()),
    ]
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

/// Pad `text` with spaces to exactly `width` terminal cells, shortening it
/// from the end first if it is too long.
pub fn fit(text: &str, width: usize) -> String {
    let text = ellipsize_end(text, width);
    let pad = width - text_width(&text);
    format!("{text}{}", " ".repeat(pad))
}

/// Format a byte count the same way everywhere in the wizard: decimal units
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

/// Format a number of seconds as `m:ss`, or `h:mm:ss` from an hour up.
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "–".into();
    }
    let total = seconds.round() as u64;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Move a list selection by `delta` rows, clamped to the list.
pub fn step_selection(selected: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let current = selected.unwrap_or(0) as isize;
    Some((current + delta).clamp(0, len as isize - 1) as usize)
}

/// The first index to draw so that `selected` is among `visible` rows,
/// moving as little as possible from the current `offset`.
pub fn scroll_offset(offset: usize, selected: Option<usize>, visible: usize, len: usize) -> usize {
    if visible == 0 {
        return 0;
    }
    let mut offset = offset.min(len.saturating_sub(visible));
    if let Some(selected) = selected {
        if selected < offset {
            offset = selected;
        } else if selected >= offset + visible {
            offset = selected + 1 - visible;
        }
    }
    offset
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
            assert_eq!(text_width(&fit(wide, max)), max, "{max}");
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
    fn durations_are_compact() {
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(65.4), "1:05");
        assert_eq!(format_duration(3725.0), "1:02:05");
        assert_eq!(format_duration(f64::INFINITY), "–");
        assert_eq!(format_duration(f64::NAN), "–");
    }

    #[test]
    fn step_selection_clamps() {
        assert_eq!(step_selection(None, 0, 1), None);
        assert_eq!(step_selection(Some(0), 3, -1), Some(0));
        assert_eq!(step_selection(Some(1), 3, 5), Some(2));
        assert_eq!(step_selection(None, 3, 1), Some(1));
    }

    #[test]
    fn scroll_offset_keeps_the_selection_visible() {
        assert_eq!(scroll_offset(0, Some(0), 5, 20), 0);
        assert_eq!(scroll_offset(0, Some(7), 5, 20), 3);
        assert_eq!(scroll_offset(10, Some(2), 5, 20), 2);
        assert_eq!(scroll_offset(10, Some(12), 5, 20), 10);
        // The list shrank: do not leave blank space at the bottom.
        assert_eq!(scroll_offset(18, None, 5, 6), 1);
        assert_eq!(scroll_offset(3, Some(1), 0, 6), 0);
    }

    #[test]
    fn bars_fill_in_proportion_and_survive_nonsense() {
        let width = |ratio| {
            bar_spans(ratio, 10, Style::new())[0]
                .content
                .chars()
                .count()
        };
        assert_eq!(width(0.0), 0);
        assert_eq!(width(0.5), 5);
        assert_eq!(width(1.0), 10);
        assert_eq!(width(7.3), 10);
        assert_eq!(width(-1.0), 0);
        assert_eq!(width(f64::NAN), 0);
    }
}
