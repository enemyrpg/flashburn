//! The Target step: a live list of disks to burn the image to.

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph, Row, Table, TableState, Wrap},
};

use super::{
    chrome::{
        ellipsize_end, ellipsize_start, format_size, render_summary_line, row_at, selection_style,
        step_selection, text_width,
    },
    state::{Outcome, SourceImage},
};
use crate::{
    tui::targets::{ONLY_REMOVABLE_HINT, SHOW_ALL_WARNING, selectable_whole_disks},
    util::device::WriteTarget,
};

/// Rows moved per mouse wheel notch.
const SCROLL_STEP: isize = 3;

/// Column widths of the disk table; the model column takes what is left.
const DEVICE_WIDTH: u16 = 16;
const SIZE_WIDTH: u16 = 12;
const REMOVABLE_WIDTH: u16 = 9;

/// Label of the "show all disks" checkbox, without the box itself.
const SHOW_ALL_LABEL: &str = "Show all disks";

/// Which field of the Target screen receives key presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetFocus {
    /// The list of disks.
    #[default]
    List,
    /// The "show all disks" checkbox.
    ShowAll,
}

/// State of the Target step.
#[derive(Debug, Default)]
pub struct TargetScreen {
    /// Every disk on the system, or [`None`] until the first enumeration has
    /// come back.
    all_disks: Option<Vec<WriteTarget>>,
    /// Targets that are always listed, whatever the filter says.
    pinned: Vec<WriteTarget>,
    /// The disks that are listed, given `show_all`.
    visible: Vec<WriteTarget>,
    show_all: bool,
    table: TableState,
    focus: TargetFocus,
    /// Where the list rows and the checkbox were last drawn, for mouse
    /// hit-testing.
    /// The row the last mouse click landed on. A row is opened by clicking
    /// it twice; a click on a row that was merely preselected only selects.
    last_clicked: Option<usize>,
    rows_area: Rect,
    toggle_area: Rect,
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

    /// The disks currently listed.
    #[cfg(test)]
    pub fn visible_disks(&self) -> &[WriteTarget] {
        &self.visible
    }

    /// The highlighted disk, if any.
    pub fn selected_disk(&self) -> Option<&WriteTarget> {
        self.visible.get(self.table.selected()?)
    }

    /// Whether non-removable disks are listed too.
    #[cfg(test)]
    pub fn show_all(&self) -> bool {
        self.show_all
    }

    /// Which field has the keyboard focus.
    #[cfg(test)]
    pub fn focus(&self) -> TargetFocus {
        self.focus
    }

    fn refresh_visible(&mut self) {
        self.last_clicked = None;
        let previous = self.selected_disk().map(|d| d.devnode.clone());
        let old_index = self.table.selected().unwrap_or(0);

        self.visible =
            selectable_whole_disks(self.all_disks.iter().flatten().cloned(), self.show_all);
        self.visible.extend(self.pinned.iter().cloned());

        let index = previous
            .and_then(|devnode| self.visible.iter().position(|d| d.devnode == devnode))
            .unwrap_or(old_index.min(self.visible.len().saturating_sub(1)));
        self.table
            .select((!self.visible.is_empty()).then_some(index));
    }

    fn toggle_show_all(&mut self) {
        self.show_all = !self.show_all;
        self.refresh_visible();
    }

    fn move_by(&mut self, delta: isize) {
        self.table.select(step_selection(
            self.table.selected(),
            self.visible.len(),
            delta,
        ));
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
        match (key.code, self.focus) {
            (KeyCode::Up | KeyCode::Char('k'), _) => {
                self.focus = TargetFocus::List;
                self.move_by(-1);
            }
            (KeyCode::Down | KeyCode::Char('j'), _) => {
                self.focus = TargetFocus::List;
                self.move_by(1);
            }
            (KeyCode::Home, _) => self.move_by(isize::MIN / 2),
            (KeyCode::End, _) => self.move_by(isize::MAX / 2),
            (KeyCode::Tab | KeyCode::BackTab, TargetFocus::List) => {
                self.focus = TargetFocus::ShowAll
            }
            (KeyCode::Tab | KeyCode::BackTab, TargetFocus::ShowAll) => {
                self.focus = TargetFocus::List
            }
            (KeyCode::Char('a'), _) => self.toggle_show_all(),
            (KeyCode::Char(' ') | KeyCode::Enter, TargetFocus::ShowAll) => self.toggle_show_all(),
            (KeyCode::Enter, TargetFocus::List) => return self.choose(),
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
                if self.toggle_area.contains((mouse.column, mouse.row).into()) {
                    self.focus = TargetFocus::ShowAll;
                    self.toggle_show_all();
                    return Outcome::Consumed;
                }
                let Some(index) = row_at(
                    self.rows_area,
                    self.table.offset(),
                    self.visible.len(),
                    mouse.column,
                    mouse.row,
                ) else {
                    return Outcome::Ignored;
                };
                self.focus = TargetFocus::List;
                if self.last_clicked == Some(index) && self.table.selected() == Some(index) {
                    self.last_clicked = None;
                    return self.choose();
                }
                self.table.select(Some(index));
                self.last_clicked = Some(index);
                return Outcome::Consumed;
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    /// Key bindings that currently do something, for the footer.
    pub fn key_hints(&self) -> Vec<(&'static str, &'static str)> {
        let mut hints = vec![("↑↓", "move")];
        match self.focus {
            TargetFocus::List => hints.push(("Enter", "select")),
            TargetFocus::ShowAll => hints.push(("Space", "toggle")),
        }
        hints.extend([("a", "all disks"), ("Tab", "next field"), ("Esc", "back")]);
        hints
    }

    /// Draw the disk list into `area`. `source` is the image picked on the
    /// previous step.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, source: Option<&SourceImage>) {
        let block = Block::bordered().title(" Select the disk to write to ");
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let [source_area, _, table_area, toggle_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(inner);

        render_summary_line(
            frame,
            source_area,
            "Source: ",
            source.map(|s| (s.path.to_string_lossy().into_owned(), s.describe())),
        );

        let model_width = (table_area.width as usize)
            .saturating_sub((DEVICE_WIDTH + SIZE_WIDTH + REMOVABLE_WIDTH + 3) as usize);
        let rows = self.visible.iter().map(|d| {
            Row::new([
                ellipsize_start(&d.devnode.to_string_lossy(), DEVICE_WIDTH as usize),
                ellipsize_end(&d.model.to_string(), model_width),
                target_size_label(d),
                d.removable.to_string(),
            ])
        });
        let table = Table::new(
            rows,
            [
                Constraint::Length(DEVICE_WIDTH),
                Constraint::Fill(1),
                Constraint::Length(SIZE_WIDTH),
                Constraint::Length(REMOVABLE_WIDTH),
            ],
        )
        .header(
            Row::new(["Device", "Model", "Size", "Removable"])
                .style(Style::new().fg(Color::DarkGray)),
        )
        .row_highlight_style(selection_style(self.focus == TargetFocus::List));

        frame.render_stateful_widget(table, table_area, &mut self.table);
        self.rows_area = Rect {
            y: table_area.y.saturating_add(1),
            height: table_area.height.saturating_sub(1),
            ..table_area
        };

        if self.visible.is_empty() {
            let text = if self.all_disks.is_none() {
                "Looking for disks…"
            } else if self.show_all {
                "No disks found."
            } else {
                "No removable disks found. Plug one in, or press a to show all disks."
            };
            frame.render_widget(
                Paragraph::new(text)
                    .style(Style::new().fg(Color::DarkGray))
                    .wrap(Wrap { trim: true }),
                self.rows_area,
            );
        }

        self.render_toggle(frame, toggle_area);
    }

    /// Draw the "show all disks" checkbox and the hint next to it.
    fn render_toggle(&mut self, frame: &mut Frame, area: Rect) {
        let checkbox = format!(
            "[{}] {SHOW_ALL_LABEL}",
            if self.show_all { 'x' } else { ' ' }
        );
        let width = (text_width(&checkbox) as u16).min(area.width);
        self.toggle_area = Rect { width, ..area };

        let checkbox_style = if self.focus == TargetFocus::ShowAll {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new()
        };
        let hint = if self.show_all {
            Span::styled(SHOW_ALL_WARNING, Style::new().fg(Color::Yellow))
        } else {
            Span::styled(ONLY_REMOVABLE_HINT, Style::new().fg(Color::DarkGray))
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(checkbox, checkbox_style),
                Span::raw("  "),
                hint,
            ])),
            area,
        );
    }
}

/// The size of `target` as shown on every wizard screen.
pub fn target_size_label(target: &WriteTarget) -> String {
    match target.size.bytes() {
        Some(bytes) => format_size(bytes),
        None => "unknown size".into(),
    }
}
