//! The Drive section: a live list of drives to burn the image to.

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph, Wrap},
};

use super::{
    chrome::{
        Hints, bar_spans, ellipsize_end, ellipsize_start, format_size, render_left_right,
        render_rule, scroll_offset, split_rows, split_rows_from_bottom, step_selection, text_width,
    },
    state::{Outcome, SourceImage},
    theme,
};
use crate::{
    tui::targets::{is_whole_physical_disk, selectable_whole_disks},
    util::device::{Removable, Type, WriteTarget},
};

/// Height of one drive in the list: three lines inside a border.
const CARD_HEIGHT: u16 = 5;

/// Cards moved per mouse wheel notch.
const SCROLL_STEP: isize = 1;

/// The warning at the bottom of the section.
pub const ERASE_WARNING: &str = "Burning erases everything on the chosen drive.";

/// State of the Drive section.
#[derive(Debug, Default)]
pub struct TargetScreen {
    /// Every disk on the system, or [`None`] until the first enumeration has
    /// come back.
    all_disks: Option<Vec<WriteTarget>>,
    /// Targets that are always listed, whatever the filter says.
    pinned: Vec<WriteTarget>,
    /// The drives that are listed, given `show_all`.
    visible: Vec<WriteTarget>,
    show_all: bool,
    /// The highlighted drive, as an index into `visible`.
    selected: Option<usize>,
    /// The first drive drawn, as an index into `visible`.
    offset: usize,
    /// The drive the last mouse click landed on. A drive is chosen by
    /// clicking it twice; a click on one that was merely preselected only
    /// selects.
    last_clicked: Option<usize>,
    /// Where each drive and the "hidden drives" box were last drawn, for
    /// mouse hit-testing.
    card_areas: Vec<(Rect, usize)>,
    toggle_area: Rect,
}

/// The size of `target` as shown everywhere in the wizard.
pub fn target_size_label(target: &WriteTarget) -> String {
    match target.size.bytes() {
        Some(bytes) => format_size(bytes),
        None => "unknown size".into(),
    }
}

/// One word for how `target` is attached, as far as the system tells us.
pub fn target_kind_label(target: &WriteTarget) -> &'static str {
    match (&target.removable, target.target_type) {
        (_, Type::File) => "file",
        (Removable::Yes, _) => "removable",
        (Removable::No, _) => "internal",
        (Removable::Unknown, _) => "unknown",
    }
}

impl TargetScreen {
    /// Replace the list of disks on the system, e.g. after one was plugged in
    /// or removed.
    ///
    /// The highlight stays on the same device if it is still there.
    pub fn set_disks(&mut self, disks: Vec<WriteTarget>) {
        if self.all_disks.as_ref() == Some(&disks) {
            return;
        }
        self.all_disks = Some(disks);
        self.refresh_visible();
    }

    /// Always list `targets` after the disks, regardless of the removable
    /// filter. Used to offer a plain file as a target during development.
    pub fn set_pinned_targets(&mut self, targets: Vec<WriteTarget>) {
        self.pinned = targets;
        self.refresh_visible();
    }

    /// The drives currently listed.
    pub fn visible_disks(&self) -> &[WriteTarget] {
        &self.visible
    }

    /// The highlighted drive, if any.
    pub fn selected_disk(&self) -> Option<&WriteTarget> {
        self.visible.get(self.selected?)
    }

    /// Whether non-removable drives are listed too.
    #[cfg(test)]
    pub fn show_all(&self) -> bool {
        self.show_all
    }

    /// Whether the first enumeration of disks has come back.
    pub fn is_loaded(&self) -> bool {
        self.all_disks.is_some()
    }

    /// How many whole drives are not removable, and so are listed only on
    /// request.
    fn internal_count(&self) -> usize {
        self.all_disks
            .iter()
            .flatten()
            .filter(|d| is_whole_physical_disk(d) && d.removable != Removable::Yes)
            .count()
    }

    /// Title of the panel.
    pub fn title(&self) -> &'static str {
        "Drive"
    }

    /// Note shown next to the title.
    pub fn note(&self) -> String {
        match (self.is_loaded(), self.visible.len()) {
            (false, _) => "looking for drives…".into(),
            (true, 0) => "updates when you plug a drive in".into(),
            (true, 1) => "1 drive".into(),
            (true, n) => format!("{n} drives"),
        }
    }

    fn refresh_visible(&mut self) {
        self.last_clicked = None;
        let previous = self.selected_disk().map(|d| d.devnode.clone());
        let old_index = self.selected.unwrap_or(0);

        self.visible =
            selectable_whole_disks(self.all_disks.iter().flatten().cloned(), self.show_all);
        self.visible.extend(self.pinned.iter().cloned());

        let index = previous
            .and_then(|devnode| self.visible.iter().position(|d| d.devnode == devnode))
            .unwrap_or(old_index.min(self.visible.len().saturating_sub(1)));
        self.selected = (!self.visible.is_empty()).then_some(index);
    }

    fn toggle_show_all(&mut self) {
        self.show_all = !self.show_all;
        self.refresh_visible();
    }

    fn move_by(&mut self, delta: isize) {
        self.selected = step_selection(self.selected, self.visible.len(), delta);
    }

    fn choose(&self) -> Outcome {
        match self.selected_disk() {
            Some(disk) => Outcome::TargetChosen(disk.clone()),
            None => Outcome::Consumed,
        }
    }

    /// React to a key press.
    pub fn handle_key(&mut self, key: KeyEvent) -> Outcome {
        self.last_clicked = None;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Home => self.move_by(isize::MIN / 2),
            KeyCode::End => self.move_by(isize::MAX / 2),
            KeyCode::Char('a') => self.toggle_show_all(),
            KeyCode::Enter => return self.choose(),
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    /// React to a mouse event.
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Outcome {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.last_clicked = None;
                self.move_by(-SCROLL_STEP)
            }
            MouseEventKind::ScrollDown => {
                self.last_clicked = None;
                self.move_by(SCROLL_STEP)
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let position = (mouse.column, mouse.row).into();
                if self.toggle_area.contains(position) {
                    self.toggle_show_all();
                    return Outcome::Consumed;
                }
                let Some((_, index)) = self
                    .card_areas
                    .iter()
                    .find(|(area, _)| area.contains(position))
                    .copied()
                else {
                    return Outcome::Ignored;
                };
                if self.last_clicked == Some(index) && self.selected == Some(index) {
                    self.last_clicked = None;
                    return self.choose();
                }
                self.selected = Some(index);
                self.last_clicked = Some(index);
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    /// Key bindings that currently do something, for the bottom bar.
    pub fn key_hints(&self) -> Hints {
        vec![
            ("↑↓", "move"),
            ("Enter", "choose"),
            (
                "a",
                if self.show_all {
                    "removable only"
                } else {
                    "all drives"
                },
            ),
        ]
    }

    /// Draw the section into the content area of its panel.
    ///
    /// `source` is the chosen image and `image_bytes` its size once written,
    /// if that is known (it is not for compressed images). `chosen` is the
    /// drive picked earlier, if any.
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        focused: bool,
        source: Option<&SourceImage>,
        image_bytes: Option<u64>,
        chosen: Option<&WriteTarget>,
    ) {
        let [rest, warning_area] = split_rows_from_bottom(area, 2);
        let [rule, warning] = split_rows(warning_area, 1);
        render_rule(frame, rule);
        frame.render_widget(
            Paragraph::new(Line::styled(
                ellipsize_end(&format!("! {ERASE_WARNING}"), warning.width as usize),
                theme::danger(),
            )),
            warning,
        );

        // The box about internal drives is only there when there are any.
        let internal = self.internal_count();
        let toggle_height = if internal > 0 { 3 } else { 0 };
        let [list_area, toggle_area] = split_rows_from_bottom(rest, toggle_height);
        self.render_toggle(frame, toggle_area, internal);

        self.card_areas.clear();
        if self.visible.is_empty() {
            let text = if !self.is_loaded() {
                "Looking for drives…"
            } else if self.show_all || internal == 0 {
                "No drives found. Plug one in; it will appear here."
            } else {
                "No removable drives found. Plug one in; it will appear here."
            };
            frame.render_widget(
                Paragraph::new(text)
                    .style(theme::dim())
                    .wrap(Wrap { trim: true }),
                list_area,
            );
            return;
        }

        let per_page = (list_area.height / CARD_HEIGHT).max(1) as usize;
        self.offset = scroll_offset(self.offset, self.selected, per_page, self.visible.len());
        for (slot, index) in (self.offset..self.visible.len()).take(per_page).enumerate() {
            let card = Rect {
                y: list_area.y + slot as u16 * CARD_HEIGHT,
                height: CARD_HEIGHT,
                ..list_area
            }
            .intersection(list_area);
            self.card_areas.push((card, index));
            let drive = &self.visible[index];
            render_drive(
                frame,
                card,
                drive,
                self.selected == Some(index),
                focused,
                chosen.is_some_and(|c| c.devnode == drive.devnode),
                source.is_some(),
                image_bytes,
            );
        }
    }

    /// Draw the dim box that says how many internal drives are hidden. It
    /// has the same rounded outline as the drive cards above it.
    fn render_toggle(&mut self, frame: &mut Frame, area: Rect, internal: usize) {
        self.toggle_area = area;
        if area.height == 0 {
            return;
        }
        let noun = if internal == 1 { "drive" } else { "drives" };
        let (text, style) = if self.show_all {
            (
                format!("Showing {internal} internal {noun} too · press a to hide"),
                theme::danger(),
            )
        } else {
            (
                format!("{internal} internal {noun} hidden · press a to show"),
                theme::dim(),
            )
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::dim());
        let inner = block.inner(area);
        frame.render_widget(block, area);
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(
                    " {}",
                    ellipsize_end(&text, (inner.width as usize).saturating_sub(2))
                ),
                style,
            )),
            inner,
        );
    }
}

/// Draw one drive as a bordered three-line card.
#[allow(clippy::too_many_arguments)]
fn render_drive(
    frame: &mut Frame,
    area: Rect,
    drive: &WriteTarget,
    selected: bool,
    focused: bool,
    chosen: bool,
    have_image: bool,
    image_bytes: Option<u64>,
) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border(selected && focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let inner = Rect {
        x: inner.x.saturating_add(1),
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let width = inner.width as usize;
    let row = |n: u16| {
        Rect {
            y: inner.y + n,
            height: 1,
            ..inner
        }
        .intersection(inner)
    };

    // Line 1: model and size. The marker makes the selection visible even
    // without colour.
    let marker = if selected { "> " } else { "  " };
    let size = target_size_label(drive);
    let model_room = width.saturating_sub(marker.len() + text_width(&size) + 2);
    let name_style = if selected {
        theme::selection(false)
    } else {
        theme::plain()
    };
    render_left_right(
        frame,
        row(0),
        Line::from(vec![
            Span::styled(marker, theme::accent()),
            Span::styled(
                ellipsize_end(&drive.model.to_string(), model_room),
                name_style,
            ),
        ]),
        Line::styled(size, theme::bold()),
    );

    // Line 2: device path and how it is attached.
    let kind = target_kind_label(drive);
    let mut right = vec![Span::styled(kind, theme::dim())];
    if chosen {
        right.insert(0, Span::styled("✓ chosen · ", theme::success()));
    }
    let right = Line::from(right);
    let path_room = width.saturating_sub(2 + right.width() + 2);
    render_left_right(
        frame,
        row(1),
        Line::styled(
            format!(
                "  {}",
                ellipsize_start(&drive.devnode.to_string_lossy(), path_room)
            ),
            theme::dim(),
        ),
        right,
    );

    // Line 3: how much of the drive the image takes.
    let usage = match (have_image, image_bytes, drive.size.bytes()) {
        (false, _, _) => Line::styled("  choose an image to see how much it uses", theme::dim()),
        (true, None, _) => Line::styled(
            "  compressed image · size on the drive not known yet",
            theme::dim(),
        ),
        (true, Some(_), None) => Line::styled("  drive size unknown", theme::dim()),
        (true, Some(image), Some(total)) if image > total => Line::styled(
            format!("  ! image does not fit: it needs {}", format_size(image)),
            theme::danger(),
        ),
        (true, Some(image), Some(total)) => {
            let ratio = if total == 0 {
                0.0
            } else {
                image as f64 / total as f64
            };
            let label = if ratio < 0.01 {
                " image uses <1%".to_owned()
            } else {
                format!(" image uses {:.0}%", ratio * 100.0)
            };
            let bar_width = width.saturating_sub(2 + text_width(&label)).min(40);
            let mut spans = vec![Span::raw("  ")];
            spans.extend(bar_spans(ratio, bar_width, theme::bar()));
            spans.push(Span::styled(label, theme::dim()));
            Line::from(spans)
        }
    };
    frame.render_widget(Paragraph::new(usage), row(2));
}
