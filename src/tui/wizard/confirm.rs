//! The confirmation pop-up shown before anything is written.

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{Frame, layout::Rect, text::Line, widgets::Paragraph};

use super::{
    chrome::{ellipsize_end, ellipsize_start, render_popup, text_width},
    theme,
};

/// Title of the pop-up.
pub const CONFIRM_TITLE: &str = "Erase this drive?";

/// The two buttons of the pop-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmFocus {
    /// Close the pop-up without writing. This is where the focus starts.
    #[default]
    Cancel,
    /// Start writing.
    Burn,
}

/// What the user decided in the pop-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmOutcome {
    /// Nothing decided yet.
    Stay,
    /// Close the pop-up; write nothing.
    Cancel,
    /// Erase the drive and write the image.
    Burn,
}

/// Everything the pop-up shows, already formatted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConfirmInfo {
    /// Model of the drive.
    pub model: String,
    /// Device path of the drive.
    pub path: String,
    /// Size of the drive.
    pub size: String,
    /// File name of the image.
    pub image: String,
    /// Whether the image was verified, and against what.
    pub hash: String,
    /// Whether the image was verified; decides the style of `hash`.
    pub hash_verified: bool,
}

/// State of the confirmation pop-up.
#[derive(Debug, Default)]
pub struct ConfirmModal {
    focus: ConfirmFocus,
    /// Where the buttons were last drawn, for mouse hit-testing.
    cancel_area: Rect,
    burn_area: Rect,
}

impl ConfirmModal {
    /// Which button has the focus.
    #[cfg(test)]
    pub fn focus(&self) -> ConfirmFocus {
        self.focus
    }

    fn press(&self) -> ConfirmOutcome {
        match self.focus {
            ConfirmFocus::Cancel => ConfirmOutcome::Cancel,
            ConfirmFocus::Burn => ConfirmOutcome::Burn,
        }
    }

    /// React to a key press.
    ///
    /// Enter presses the focused button, which is Cancel unless the user
    /// moved the focus. `y` is the one key that burns directly.
    pub fn handle_key(&mut self, key: KeyEvent) -> ConfirmOutcome {
        match key.code {
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                return ConfirmOutcome::Cancel;
            }
            KeyCode::Char('y') | KeyCode::Char('Y') => return ConfirmOutcome::Burn,
            KeyCode::Enter | KeyCode::Char(' ') => return self.press(),
            KeyCode::Left | KeyCode::Char('h') => self.focus = ConfirmFocus::Cancel,
            KeyCode::Right | KeyCode::Char('l') => self.focus = ConfirmFocus::Burn,
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    ConfirmFocus::Cancel => ConfirmFocus::Burn,
                    ConfirmFocus::Burn => ConfirmFocus::Cancel,
                }
            }
            _ => (),
        }
        ConfirmOutcome::Stay
    }

    /// React to a mouse event.
    ///
    /// The first click on "Erase and burn" only moves the focus there; it
    /// takes a second click to press it, so a stray double click cannot start
    /// a write.
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> ConfirmOutcome {
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return ConfirmOutcome::Stay;
        }
        let position = (mouse.column, mouse.row).into();
        if self.cancel_area.contains(position) {
            ConfirmOutcome::Cancel
        } else if self.burn_area.contains(position) {
            if self.focus == ConfirmFocus::Burn {
                ConfirmOutcome::Burn
            } else {
                self.focus = ConfirmFocus::Burn;
                ConfirmOutcome::Stay
            }
        } else {
            ConfirmOutcome::Stay
        }
    }

    /// Key bindings, for the bottom bar.
    pub fn key_hints(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("Esc", "cancel"),
            ("y", "erase and burn"),
            ("←→", "choose"),
            match self.focus {
                ConfirmFocus::Cancel => ("Enter", "cancel"),
                ConfirmFocus::Burn => ("Enter", "ERASE AND BURN"),
            },
        ]
    }

    /// Draw the pop-up over the dimmed screen.
    pub fn render(&mut self, frame: &mut Frame, info: &ConfirmInfo) {
        let width = frame.area().width.saturating_sub(4).min(62);
        let inner = render_popup(
            frame,
            width,
            13,
            CONFIRM_TITLE,
            theme::danger(),
            theme::danger(),
        );
        let room = inner.width as usize;

        let detail = format!("{} · {}", info.path, info.size);
        let hash_style = if info.hash_verified {
            theme::success()
        } else {
            theme::accent()
        };
        let lines = vec![
            Line::default(),
            Line::styled(ellipsize_end(&info.model, room), theme::bold()),
            Line::styled(ellipsize_start(&detail, room), theme::dim()),
            Line::default(),
            Line::raw("All data on it will be replaced by"),
            Line::styled(ellipsize_end(&info.image, room), theme::bold()),
            Line::styled("This cannot be undone.", theme::danger()),
            Line::styled(ellipsize_end(&info.hash, room), hash_style),
        ];
        frame.render_widget(
            Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }),
            inner,
        );

        // Buttons on the last line of the pop-up.
        let cancel = "[ Cancel  Esc ]";
        let burn = "[ Erase and burn  y ]";
        let y = inner.bottom().saturating_sub(1);
        self.cancel_area = Rect {
            x: inner.x,
            y,
            width: text_width(cancel) as u16,
            height: 1,
        }
        .intersection(inner);
        self.burn_area = Rect {
            x: self.cancel_area.right() + 2,
            y,
            width: text_width(burn) as u16,
            height: 1,
        }
        .intersection(inner);

        let cancel_style = match self.focus {
            ConfirmFocus::Cancel => theme::selection(true),
            ConfirmFocus::Burn => theme::plain(),
        };
        let burn_style = match self.focus {
            ConfirmFocus::Cancel => theme::danger(),
            ConfirmFocus::Burn => theme::danger_block(),
        };
        frame.render_widget(
            Paragraph::new(Line::styled(cancel, cancel_style)),
            self.cancel_area,
        );
        frame.render_widget(
            Paragraph::new(Line::styled(burn, burn_style)),
            self.burn_area,
        );
    }
}
