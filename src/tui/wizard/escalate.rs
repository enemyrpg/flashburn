//! The pop-up that asks for the administrator password when `sudo` needs it
//! to write to the drive.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{
    chrome::{ellipsize_start, render_popup, text_width},
    theme,
};
use crate::facade::askpass::Password;

/// Title of the pop-up.
pub const PASSWORD_TITLE: &str = "Administrator password";

/// Shown after `sudo` asked again, which means the last password was wrong.
pub const WRONG_PASSWORD: &str = "Incorrect password, try again.";

/// What is drawn in place of each typed character.
const MASK: &str = "•";

/// How many ticks `sudo` gets to start the write without a password before
/// the pop-up says that it is being waited for. With passwordless sudo, or a
/// recent authentication, nothing is shown at all.
const QUIET_TICKS: usize = 4;

/// Frames of the "working" indicator, advanced on every tick.
const SPINNER: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠴", "⠦", "⠧", "⠇"];

/// Where the pop-up is in getting root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// `sudo` has been started; it has not said yet whether it needs a
    /// password.
    Starting,
    /// `sudo` is waiting for a password to be typed.
    Asking,
    /// A password was handed over; `sudo` is checking it.
    Checking,
}

/// What the user decided in the pop-up.
#[derive(Debug, PartialEq, Eq)]
pub enum PasswordOutcome {
    /// Nothing decided yet.
    Stay,
    /// Hand this password to `sudo`.
    Submit(Password),
    /// Give up; write nothing.
    Cancel,
}

/// State of the password pop-up.
#[derive(Debug)]
pub struct PasswordModal {
    /// The device that is to be written, for the explanation.
    device: String,
    phase: Phase,
    /// What has been typed so far. Never drawn; only its length is.
    input: Password,
    /// How many passwords have been handed to `sudo` so far.
    attempts: u32,
    /// Position in [`SPINNER`].
    tick: usize,
}

impl PasswordModal {
    /// A pop-up for becoming root in order to write to `device`.
    pub fn new(device: String) -> Self {
        Self {
            device,
            phase: Phase::Starting,
            input: Password::new(),
            attempts: 0,
            tick: 0,
        }
    }

    /// Where the pop-up is in getting root.
    #[cfg(test)]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// How many passwords have been handed to `sudo` so far.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// `sudo` is asking for a password. If one was already handed over, that
    /// one was wrong.
    pub fn password_requested(&mut self) {
        self.input.clear();
        self.phase = Phase::Asking;
    }

    /// Advance the "working" indicator.
    pub fn tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
    }

    /// React to a key press. Keys only do something while a password is
    /// being asked for.
    pub fn handle_key(&mut self, key: KeyEvent) -> PasswordOutcome {
        if self.phase != Phase::Asking {
            return PasswordOutcome::Stay;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.input.clear();
                return PasswordOutcome::Cancel;
            }
            KeyCode::Enter if !self.input.is_empty() => {
                self.phase = Phase::Checking;
                self.attempts += 1;
                return PasswordOutcome::Submit(std::mem::take(&mut self.input));
            }
            KeyCode::Backspace => self.input.pop(),
            KeyCode::Char('u') if ctrl => self.input.clear(),
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.input.push(c)
            }
            _ => (),
        }
        PasswordOutcome::Stay
    }

    /// Key bindings, for the bottom bar.
    pub fn key_hints(&self) -> Vec<(&'static str, &'static str)> {
        match self.phase {
            Phase::Asking => vec![("Enter", "continue"), ("Esc", "cancel")],
            Phase::Starting | Phase::Checking => vec![("", "please wait")],
        }
    }

    /// Whether there is anything to show yet.
    pub fn is_visible(&self) -> bool {
        self.phase != Phase::Starting || self.tick >= QUIET_TICKS
    }

    /// Draw the pop-up over the dimmed screen.
    pub fn render(&self, frame: &mut Frame) {
        if !self.is_visible() {
            return;
        }
        let width = frame.area().width.saturating_sub(4).min(60);
        if self.phase == Phase::Starting {
            // No password has been asked for, so no field is shown.
            let inner = render_popup(
                frame,
                width,
                5,
                "Starting",
                theme::bold(),
                theme::border(true),
            );
            let spinner = SPINNER[self.tick % SPINNER.len()];
            frame.render_widget(
                Paragraph::new(vec![
                    Line::default(),
                    Line::raw(format!("{spinner} Waiting for sudo…")),
                ]),
                inner,
            );
            return;
        }
        let inner = render_popup(
            frame,
            width,
            9,
            PASSWORD_TITLE,
            theme::bold(),
            theme::border(true),
        );
        let room = inner.width as usize;
        let spinner = SPINNER[self.tick % SPINNER.len()];

        let explanation = format!(
            "sudo needs your password to write to {}.",
            ellipsize_start(&self.device, room.saturating_sub(40).max(12))
        );
        let status = match (self.phase, self.attempts) {
            (Phase::Asking, 0) => Line::default(),
            (Phase::Asking, _) => Line::styled(WRONG_PASSWORD, theme::danger()),
            (Phase::Starting, _) => Line::default(),
            (Phase::Checking, _) => Line::styled(format!("{spinner} Checking…"), theme::dim()),
        };

        // The field shows one mark per character typed, and never the
        // characters themselves.
        let label = "Password: ";
        let field_room = room.saturating_sub(text_width(label) + 1);
        let marks = self.input.char_count().min(field_room);
        let field = Line::from(vec![
            Span::styled(label, theme::dim()),
            Span::styled(MASK.repeat(marks), theme::bold()),
        ]);

        let hints = match self.phase {
            Phase::Asking => Line::from(vec![
                Span::styled("Enter", theme::key()),
                Span::styled(" continue    ", theme::dim()),
                Span::styled("Esc", theme::key()),
                Span::styled(" cancel, nothing is written", theme::dim()),
            ]),
            Phase::Starting | Phase::Checking => Line::default(),
        };

        frame.render_widget(
            Paragraph::new(vec![
                Line::default(),
                Line::raw(explanation),
                Line::default(),
                field,
                status,
                Line::default(),
                hints,
            ])
            .wrap(Wrap { trim: false }),
            inner,
        );

        if self.phase == Phase::Asking {
            let cursor_x = inner.x + (text_width(label) + marks) as u16;
            if cursor_x < inner.right() {
                frame.set_cursor_position((cursor_x, inner.y + 3));
            }
        }
    }
}
