//! The Confirm step: a last look at what is about to happen, and the Burn
//! button.

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};

use super::{
    chrome::{button, ellipsize_end, ellipsize_start},
    state::Outcome,
};

/// The warning shown above the buttons.
pub const ERASE_WARNING: &str = "ALL DATA ON THE TARGET WILL BE ERASED!";

/// The two buttons of the Confirm step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmFocus {
    /// Return to Settings. This is where the focus starts.
    #[default]
    Back,
    /// Start writing.
    Burn,
}

/// Everything the Confirm step shows, already formatted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    /// Path of the image.
    pub source: String,
    /// Size of the image file.
    pub size: String,
    /// How the image will be decompressed.
    pub compression: String,
    /// Whether and how the image was verified.
    pub hash: String,
    /// Whether the image was verified; decides the colour of `hash`.
    pub hash_verified: bool,
    /// Device path of the target.
    pub target: String,
    /// Model of the target.
    pub model: String,
    /// Size of the target.
    pub target_size: String,
    /// If set, writing cannot go ahead, and this says why.
    pub blocker: Option<String>,
}

/// State of the Confirm step.
#[derive(Debug, Default)]
pub struct ConfirmScreen {
    focus: ConfirmFocus,
    /// Why the last attempt to start writing failed, if it did.
    error: Option<String>,
    /// Where the buttons were last drawn, for mouse hit-testing.
    back_area: Rect,
    burn_area: Rect,
}

impl ConfirmScreen {
    /// Put the focus back on the safe default and forget any old error.
    /// Called every time the step is entered.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Show `message` as the reason writing could not be started.
    pub fn set_error(&mut self, message: String) {
        self.error = Some(message);
        self.focus = ConfirmFocus::Back;
    }

    /// Which button has the focus.
    #[cfg(test)]
    pub fn focus(&self) -> ConfirmFocus {
        self.focus
    }

    fn toggle_focus(&mut self) {
        self.focus = match self.focus {
            ConfirmFocus::Back => ConfirmFocus::Burn,
            ConfirmFocus::Burn => ConfirmFocus::Back,
        };
    }

    /// Press the focused button. Burn does nothing while `blocked`.
    fn press(&mut self, blocked: bool) -> Outcome {
        match self.focus {
            ConfirmFocus::Back => Outcome::Back,
            ConfirmFocus::Burn if blocked => Outcome::Consumed,
            ConfirmFocus::Burn => Outcome::Burn,
        }
    }

    /// React to a key press. `blocked` says whether writing is ruled out.
    pub fn handle_key(&mut self, key: KeyEvent, blocked: bool) -> Outcome {
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => self.toggle_focus(),
            KeyCode::Left | KeyCode::Char('h') => self.focus = ConfirmFocus::Back,
            KeyCode::Right | KeyCode::Char('l') => self.focus = ConfirmFocus::Burn,
            KeyCode::Enter | KeyCode::Char(' ') => return self.press(blocked),
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    /// React to a mouse event. `blocked` says whether writing is ruled out.
    ///
    /// The first click on Burn only moves the focus there; it takes a second
    /// click to press it, so a stray double click on the previous screen
    /// cannot start a write.
    pub fn handle_mouse(&mut self, mouse: MouseEvent, blocked: bool) -> Outcome {
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return Outcome::Ignored;
        }
        let position = (mouse.column, mouse.row).into();
        if self.back_area.contains(position) {
            self.focus = ConfirmFocus::Back;
            Outcome::Back
        } else if self.burn_area.contains(position) {
            if self.focus == ConfirmFocus::Burn {
                self.press(blocked)
            } else {
                self.focus = ConfirmFocus::Burn;
                Outcome::Consumed
            }
        } else {
            Outcome::Ignored
        }
    }

    /// Key bindings that currently do something, for the footer.
    pub fn key_hints(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("←→", "choose"),
            match self.focus {
                ConfirmFocus::Back => ("Enter", "go back"),
                ConfirmFocus::Burn => ("Enter", "BURN"),
            },
            ("Esc", "back"),
        ]
    }

    /// Draw the summary, the warning and the buttons into `area`.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, summary: &Summary) {
        let block = Block::bordered().title(" Confirm ");
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let [summary_area, warning_area, _, button_area, message_area] = Layout::vertical([
            Constraint::Length(9),
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(inner);

        let dim = Style::new().fg(Color::DarkGray);
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let room = (inner.width as usize).saturating_sub(16);
        // Paths keep their end when shortened, everything else its start.
        let line = |label: &str, value: String, style: Style| {
            Line::from(vec![
                Span::styled(format!("  {label:<13}"), dim),
                Span::styled(value, style),
            ])
        };
        let path = |value: &str| ellipsize_start(value, room);
        let text = |value: &str| ellipsize_end(value, room);
        let hash_style = if summary.hash_verified {
            Style::new().fg(Color::Green)
        } else {
            Style::new().fg(Color::Yellow)
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled("Image", bold),
                line("File", path(&summary.source), bold),
                line("Size", text(&summary.size), Style::new()),
                line("Compression", text(&summary.compression), Style::new()),
                line("Hash", text(&summary.hash), hash_style),
                Line::styled("Target", bold),
                line("Device", path(&summary.target), bold),
                line("Model", text(&summary.model), Style::new()),
                line("Size", text(&summary.target_size), Style::new()),
            ]),
            summary_area,
        );

        let warning = match &summary.blocker {
            Some(blocker) => Line::styled(
                blocker.clone(),
                Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            None => Line::styled(
                format!("⚠ {ERASE_WARNING}"),
                Style::new()
                    .fg(Color::White)
                    .bg(Color::Red)
                    .add_modifier(Modifier::BOLD),
            ),
        };
        frame.render_widget(
            Paragraph::new(vec![Line::default(), warning]).wrap(Wrap { trim: false }),
            warning_area,
        );

        let back = button("Back", self.focus == ConfirmFocus::Back);
        let mut burn = button("Burn", self.focus == ConfirmFocus::Burn);
        if summary.blocker.is_some() {
            burn = burn.style(dim);
        } else if self.focus == ConfirmFocus::Burn {
            burn = burn.style(
                Style::new()
                    .fg(Color::White)
                    .bg(Color::Red)
                    .add_modifier(Modifier::BOLD),
            );
        }
        self.back_area = Rect {
            x: button_area.x + 2,
            width: back.width() as u16,
            ..button_area
        }
        .intersection(button_area);
        self.burn_area = Rect {
            x: self.back_area.right() + 2,
            width: burn.width() as u16,
            ..button_area
        }
        .intersection(button_area);
        frame.render_widget(Paragraph::new(Line::from(back)), self.back_area);
        frame.render_widget(Paragraph::new(Line::from(burn)), self.burn_area);

        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(Line::styled(
                    format!("Could not start writing: {error}"),
                    Style::new().fg(Color::Red),
                ))
                .wrap(Wrap { trim: false }),
                message_area,
            );
        }
    }
}
