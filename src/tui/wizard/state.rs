//! Wizard state shared by every screen, plus the reducer that turns terminal
//! events into state changes.

use std::path::{Path, PathBuf};

use bytesize::ByteSize;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    text::Line,
    widgets::Paragraph,
};

use super::{chrome, settings, source::SourceScreen, target::TargetScreen};
use crate::{codec::compression::CompressionFormat, util::device::WriteTarget};

/// Smallest terminal the wizard will try to lay itself out in.
const MIN_SIZE: (u16, u16) = (40, 10);

/// The steps of the wizard, in the order the user walks through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Pick the image file to burn.
    Source,
    /// Pick the disk to burn it to.
    Target,
    /// Adjust compression, hashing and other options.
    Settings,
    /// Review everything before the destructive step.
    Confirm,
    /// Watch the write and verification.
    Progress,
}

impl Screen {
    /// Every step, in display order.
    pub const ALL: [Screen; 5] = [
        Screen::Source,
        Screen::Target,
        Screen::Settings,
        Screen::Confirm,
        Screen::Progress,
    ];

    /// Short name shown in the header.
    pub fn title(self) -> &'static str {
        match self {
            Screen::Source => "Source",
            Screen::Target => "Target",
            Screen::Settings => "Settings",
            Screen::Confirm => "Confirm",
            Screen::Progress => "Progress",
        }
    }
}

/// An image file the user picked as the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceImage {
    /// Absolute path of the image.
    pub path: PathBuf,
    /// Size of the file on disk (the compressed size for compressed images).
    pub size: ByteSize,
    /// Compression guessed from the file extension, or [`None`] if the file
    /// has no extension to guess from.
    pub compression: Option<CompressionFormat>,
}

impl SourceImage {
    /// Inspect `path` and describe it as a source image.
    ///
    /// Fails if the path cannot be read or is not a regular file.
    pub fn from_path(path: &Path) -> std::io::Result<Self> {
        let path = std::path::absolute(path)?;
        let meta = std::fs::metadata(&path)?;
        if !meta.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Ok(Self {
            compression: CompressionFormat::detect_from_path(&path),
            size: ByteSize::b(meta.len()),
            path,
        })
    }

    /// Human-readable size and compression, e.g. `1.2 GB, gzip compressed`.
    pub fn describe(&self) -> String {
        match self.compression {
            Some(cf) if !cf.is_identity() => format!("{}, {cf} compressed", self.size),
            _ => self.size.to_string(),
        }
    }
}

/// Options adjusted on the Settings screen.
///
/// The Settings screen is not built yet, so this carries nothing so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {}

/// What a screen did with an input event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The screen handled the event; nothing else should react to it.
    Consumed,
    /// The screen has no use for the event; global bindings may apply.
    Ignored,
    /// The user picked a source image.
    SourceChosen(SourceImage),
    /// The user picked a target disk.
    TargetChosen(WriteTarget),
}

/// Complete state of the wizard.
#[derive(Debug)]
pub struct WizardState {
    /// The step currently on screen.
    pub screen: Screen,
    /// State of the Source step (the file browser).
    pub source: SourceScreen,
    /// State of the Target step (the disk list).
    pub target: TargetScreen,
    /// Options from the Settings step.
    #[expect(
        dead_code,
        reason = "Filled in and read once the Settings step exists."
    )]
    pub settings: Settings,
    /// The image picked on the Source step, once there is one.
    pub chosen_source: Option<SourceImage>,
    /// The disk picked on the Target step, once there is one.
    pub chosen_target: Option<WriteTarget>,
    quit: bool,
    /// Where each header step was last drawn, for mouse hit-testing.
    step_areas: Vec<(Rect, Screen)>,
}

impl WizardState {
    /// Start on the Source step with the file browser in `start_dir`.
    pub fn new(start_dir: PathBuf) -> Self {
        Self {
            screen: Screen::Source,
            source: SourceScreen::new(start_dir),
            target: TargetScreen::default(),
            settings: Settings::default(),
            chosen_source: None,
            chosen_target: None,
            quit: false,
            step_areas: Vec::new(),
        }
    }

    /// Start on the Target step with `image` already picked as the source.
    ///
    /// The file browser is pointed at the image's directory, so going back
    /// shows the image in context.
    pub fn with_source(image: &Path) -> std::io::Result<Self> {
        let image = SourceImage::from_path(image)?;
        let dir = image
            .path
            .parent()
            .map(Path::to_owned)
            .unwrap_or_else(|| PathBuf::from("/"));

        let mut state = Self::new(dir);
        state.source.select_by_name(image.path.file_name());
        state.chosen_source = Some(image);
        state.screen = Screen::Target;
        Ok(state)
    }

    /// Whether the user asked to leave the wizard.
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Whether `screen` can be shown given what has been picked so far.
    pub fn can_visit(&self, screen: Screen) -> bool {
        match screen {
            Screen::Source => true,
            Screen::Target => self.chosen_source.is_some(),
            Screen::Settings => self.chosen_source.is_some() && self.chosen_target.is_some(),
            // Not built yet. Nothing in the wizard can start a write.
            Screen::Confirm | Screen::Progress => false,
        }
    }

    /// Feed one terminal event into the wizard.
    pub fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle_key(key),
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            _ => (),
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }

        let outcome = match self.screen {
            Screen::Source => self.source.handle_key(key),
            Screen::Target => self.target.handle_key(key),
            Screen::Settings | Screen::Confirm | Screen::Progress => Outcome::Ignored,
        };

        if self.apply(outcome) == Outcome::Ignored {
            match key.code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Esc | KeyCode::Backspace => self.go_back(),
                _ => (),
            }
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        let position = Position::new(mouse.column, mouse.row);

        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((_, step)) = self.step_areas.iter().find(|(r, _)| r.contains(position))
        {
            if self.can_visit(*step) {
                self.screen = *step;
            }
            return;
        }

        let outcome = match self.screen {
            Screen::Source => self.source.handle_mouse(mouse),
            Screen::Target => self.target.handle_mouse(mouse),
            Screen::Settings | Screen::Confirm | Screen::Progress => Outcome::Ignored,
        };
        self.apply(outcome);
    }

    /// Act on the navigation outcomes; hand everything else back.
    fn apply(&mut self, outcome: Outcome) -> Outcome {
        match outcome {
            Outcome::SourceChosen(image) => {
                self.chosen_source = Some(image);
                self.screen = Screen::Target;
            }
            Outcome::TargetChosen(target) => {
                self.chosen_target = Some(target);
                self.screen = Screen::Settings;
            }
            other => return other,
        }
        Outcome::Consumed
    }

    fn go_back(&mut self) {
        self.screen = match self.screen {
            Screen::Source | Screen::Target => Screen::Source,
            Screen::Settings => Screen::Target,
            Screen::Confirm => Screen::Settings,
            Screen::Progress => Screen::Progress,
        };
    }

    /// Draw the whole wizard: header, the current screen and the footer.
    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
            self.step_areas.clear();
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from("Terminal too small."),
                    Line::from(format!("Need at least {}x{}.", MIN_SIZE.0, MIN_SIZE.1)),
                ]),
                area,
            );
            return;
        }

        let [header, body, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(area);

        self.step_areas = chrome::render_header(frame, header, self);

        match self.screen {
            Screen::Source => self.source.render(frame, body),
            Screen::Target => self.target.render(frame, body, self.chosen_source.as_ref()),
            Screen::Settings | Screen::Confirm | Screen::Progress => settings::render_placeholder(
                frame,
                body,
                self.chosen_source.as_ref(),
                self.chosen_target.as_ref(),
            ),
        }

        chrome::render_footer(frame, footer, &self.key_hints());
    }

    /// Key bindings that currently do something, for the footer.
    pub fn key_hints(&self) -> Vec<(&'static str, &'static str)> {
        let mut hints = match self.screen {
            Screen::Source => self.source.key_hints(),
            Screen::Target => self.target.key_hints(),
            Screen::Settings | Screen::Confirm | Screen::Progress => vec![("Esc", "back")],
        };
        if !(self.screen == Screen::Source && self.source.is_typing()) {
            hints.push(("q", "quit"));
        }
        hints
    }
}
