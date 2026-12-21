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
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Gauge, Paragraph, Wrap},
};

use super::{
    chrome::{self, format_size},
    confirm::{ConfirmScreen, Summary},
    settings::{HashPlan, SettingsScreen},
    source::SourceScreen,
    target::{TargetScreen, target_size_label},
};
use crate::{
    codec::{compression::CompressionFormat, hash::HashAlg},
    facade::{WriteVerifyWorkflow, workflow::hash::HashWorkflow},
    tui::{
        cli::UseSudo,
        hashing::{HashCheck, HashVerdict},
    },
    util::device::WriteTarget,
};

/// Smallest terminal the wizard will try to lay itself out in.
///
/// Every screen fits in this without dropping anything; 80 by 24 is roomy.
pub const MIN_SIZE: (u16, u16) = (60, 20);

/// Height of the step header, including its rule.
pub const HEADER_HEIGHT: u16 = 2;

/// `(key, action)` pairs for the footer.
pub type Hints = Vec<(&'static str, &'static str)>;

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
            Some(cf) if !cf.is_identity() => {
                format!("{}, {cf} compressed", format_size(self.size.as_u64()))
            }
            _ => format_size(self.size.as_u64()),
        }
    }
}

/// What a screen did with an input event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The screen handled the event; nothing else should react to it.
    Consumed,
    /// The screen has no use for the event; global bindings may apply.
    Ignored,
    /// The user asked to go to the previous step.
    Back,
    /// The user is done with the current step.
    Next,
    /// The user pressed the Burn button.
    Burn,
    /// The user picked a source image.
    SourceChosen(SourceImage),
    /// The user picked a target disk.
    TargetChosen(WriteTarget),
}

/// Work the wizard needs done outside of its own state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Start computing the hash of the image.
    StartHash(HashWorkflow),
    /// Stop caring about the hash computation that is running.
    CancelHash,
}

/// News about the running hash computation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashUpdate {
    /// Still hashing; `done` of `total` bytes of the file have been read.
    Progress {
        /// Bytes read so far.
        done: u64,
        /// Size of the file.
        total: u64,
    },
    /// Hashing ended, with the digest or with an error message.
    Finished(Result<Vec<u8>, String>),
}

/// Where the check of the image against its expected hash stands. Shown in
/// place of the Settings form while it is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verification {
    /// The image is being hashed.
    Running {
        /// What the result will be compared against.
        check: HashCheck,
        /// Bytes read so far.
        done: u64,
        /// Size of the file.
        total: u64,
    },
    /// The image does not have the expected hash.
    Mismatch {
        /// The algorithm used.
        alg: HashAlg,
        /// The expected digest, in hex.
        expected: String,
        /// The digest of the image, in hex.
        actual: String,
    },
    /// The image could not be hashed.
    Failed(String),
}

/// How the image stands with respect to hash verification once the Settings
/// step is passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashStatus {
    /// The user chose not to verify.
    Skipped,
    /// The image matched the expected hash.
    Verified(HashAlg),
}

/// Everything needed to start writing, produced when Burn is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnPlan {
    /// What to write where.
    pub workflow: WriteVerifyWorkflow,
    /// Whether to become root if the target is not writable.
    pub root: UseSudo,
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
    /// State of the Settings step (the options form).
    pub settings: SettingsScreen,
    /// State of the Confirm step.
    pub confirm: ConfirmScreen,
    /// The image picked on the Source step, once there is one.
    pub chosen_source: Option<SourceImage>,
    /// The disk picked on the Target step, once there is one.
    pub chosen_target: Option<WriteTarget>,
    /// The hash check in progress or its failure, if any.
    pub verification: Option<Verification>,
    /// Outcome of hash verification for what the Confirm step shows.
    pub hash_status: Option<HashStatus>,
    /// The last check that the image passed, so an unchanged check is not
    /// run twice.
    passed_check: Option<(PathBuf, HashCheck)>,
    commands: Vec<Command>,
    burn: Option<BurnPlan>,
    quit: bool,
    /// Whether the key and mouse reference is shown on top of the screen.
    help_open: bool,
    /// Whether the last draw found the terminal too small to show anything.
    too_small: bool,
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
            settings: SettingsScreen::default(),
            confirm: ConfirmScreen::default(),
            chosen_source: None,
            chosen_target: None,
            verification: None,
            hash_status: None,
            passed_check: None,
            commands: Vec::new(),
            burn: None,
            quit: false,
            help_open: false,
            too_small: false,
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

    /// Take the work the wizard wants done since the last call.
    pub fn take_commands(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.commands)
    }

    /// Take the request to start writing, if Burn was pressed.
    pub fn take_burn(&mut self) -> Option<BurnPlan> {
        self.burn.take()
    }

    /// Return to the Confirm step and show why writing could not be started.
    pub fn report_start_failure(&mut self, message: String) {
        self.screen = Screen::Confirm;
        self.confirm.set_error(message);
    }

    /// Whether `screen` can be shown given what has been picked so far.
    pub fn can_visit(&self, screen: Screen) -> bool {
        match screen {
            Screen::Source => true,
            Screen::Target => self.chosen_source.is_some(),
            Screen::Settings => self.chosen_source.is_some() && self.chosen_target.is_some(),
            // Confirm is only reached through the Settings form, which
            // validates the hash first. Progress is not part of the wizard
            // loop at all.
            Screen::Confirm => self.screen == Screen::Confirm,
            Screen::Progress => false,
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

    /// Feed news about the running hash computation into the wizard.
    pub fn handle_hash_update(&mut self, update: HashUpdate) {
        let Some(Verification::Running { check, done, total }) = &mut self.verification else {
            return;
        };
        match update {
            HashUpdate::Progress {
                done: new_done,
                total: new_total,
            } => {
                *done = new_done;
                *total = new_total;
            }
            HashUpdate::Finished(Err(message)) => {
                self.verification = Some(Verification::Failed(message));
            }
            HashUpdate::Finished(Ok(actual)) => match check.judge(&actual) {
                HashVerdict::Match => {
                    let check = check.clone();
                    self.verification = None;
                    self.hash_status = Some(HashStatus::Verified(check.alg));
                    if let Some(source) = &self.chosen_source {
                        self.passed_check = Some((source.path.clone(), check));
                    }
                    self.enter(Screen::Confirm);
                }
                HashVerdict::Mismatch { expected, actual } => {
                    self.verification = Some(Verification::Mismatch {
                        alg: check.alg,
                        expected,
                        actual,
                    });
                }
            },
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }

        // Nothing but quitting works while the screen cannot be shown: the
        // user must not act on a form they cannot see.
        if self.too_small {
            if key.code == KeyCode::Char('q') {
                self.quit = true;
            }
            return;
        }

        // While the help is open, any key just closes it.
        if self.help_open {
            self.help_open = false;
            return;
        }
        // F1 works everywhere; `?` only where it is not text being typed.
        if key.code == KeyCode::F(1) {
            self.help_open = true;
            return;
        }

        if self.verification.is_some() {
            self.handle_key_verification(key);
            return;
        }

        let outcome = match self.screen {
            Screen::Source => self.source.handle_key(key),
            Screen::Target => self.target.handle_key(key),
            Screen::Settings => self.settings.handle_key(key),
            Screen::Confirm => self.confirm.handle_key(key, self.blocker().is_some()),
            Screen::Progress => Outcome::Ignored,
        };

        if self.apply(outcome) == Outcome::Ignored {
            match key.code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Char('?') => self.help_open = true,
                KeyCode::Esc | KeyCode::Backspace => self.go_back(),
                _ => (),
            }
        }
    }

    /// Keys while the hash check or its failure is on screen.
    fn handle_key_verification(&mut self, key: KeyEvent) {
        let running = matches!(self.verification, Some(Verification::Running { .. }));
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.help_open = true,
            KeyCode::Esc | KeyCode::Backspace => self.dismiss_verification(),
            KeyCode::Enter if !running => self.dismiss_verification(),
            _ => (),
        }
    }

    /// Return from the hash check to the Settings form, cancelling the check
    /// if it is still running.
    fn dismiss_verification(&mut self) {
        if let Some(Verification::Running { .. }) = self.verification {
            self.commands.push(Command::CancelHash);
        }
        self.verification = None;
        self.settings.focus_hash();
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.too_small {
            return;
        }
        if self.help_open {
            if matches!(mouse.kind, MouseEventKind::Down(_)) {
                self.help_open = false;
            }
            return;
        }
        // The hash check is modal: it is left with the keyboard.
        if self.verification.is_some() {
            return;
        }

        let position = Position::new(mouse.column, mouse.row);
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((_, step)) = self.step_areas.iter().find(|(r, _)| r.contains(position))
        {
            let step = *step;
            if self.can_visit(step) {
                self.enter(step);
            }
            return;
        }

        let blocked = self.blocker().is_some();
        let outcome = match self.screen {
            Screen::Source => self.source.handle_mouse(mouse),
            Screen::Target => self.target.handle_mouse(mouse),
            Screen::Settings => self.settings.handle_mouse(mouse),
            Screen::Confirm => self.confirm.handle_mouse(mouse, blocked),
            Screen::Progress => Outcome::Ignored,
        };
        self.apply(outcome);
    }

    /// Act on the navigation outcomes; hand everything else back.
    fn apply(&mut self, outcome: Outcome) -> Outcome {
        match outcome {
            Outcome::SourceChosen(image) => {
                self.chosen_source = Some(image);
                self.enter(Screen::Target);
            }
            Outcome::TargetChosen(target) => {
                self.chosen_target = Some(target);
                self.enter(Screen::Settings);
            }
            Outcome::Back => self.go_back(),
            Outcome::Next => self.leave_settings(),
            Outcome::Burn => self.request_burn(),
            other => return other,
        }
        Outcome::Consumed
    }

    /// Show `screen`, preparing it first where needed.
    fn enter(&mut self, screen: Screen) {
        match screen {
            Screen::Settings => {
                if let Some(source) = &self.chosen_source {
                    self.settings.open_for(source);
                }
            }
            Screen::Confirm => self.confirm.reset(),
            _ => (),
        }
        self.screen = screen;
    }

    fn go_back(&mut self) {
        let previous = match self.screen {
            Screen::Source | Screen::Target => Screen::Source,
            Screen::Settings => Screen::Target,
            Screen::Confirm => Screen::Settings,
            Screen::Progress => Screen::Progress,
        };
        self.enter(previous);
    }

    /// Move on from a completed Settings form: straight to Confirm if there
    /// is nothing to verify (or it was verified already), otherwise start the
    /// hash check first.
    fn leave_settings(&mut self) {
        let Some(source) = &self.chosen_source else {
            return;
        };
        match self.settings.hash_plan() {
            HashPlan::Undecided | HashPlan::Invalid(_) => (),
            HashPlan::Skip => {
                self.hash_status = Some(HashStatus::Skipped);
                self.enter(Screen::Confirm);
            }
            HashPlan::Check(check) => {
                if self.passed_check.as_ref() == Some(&(source.path.clone(), check.clone())) {
                    self.hash_status = Some(HashStatus::Verified(check.alg));
                    self.enter(Screen::Confirm);
                } else {
                    self.commands
                        .push(Command::StartHash(check.workflow(&source.path)));
                    self.verification = Some(Verification::Running {
                        check,
                        done: 0,
                        total: source.size.as_u64(),
                    });
                }
            }
        }
    }

    /// Why writing cannot go ahead, if it cannot.
    fn blocker(&self) -> Option<String> {
        let source = self.chosen_source.as_ref()?;
        let target = self.chosen_target.as_ref()?;
        let target_bytes = target.size.bytes()?;
        // The decompressed size of a compressed image is not known up front,
        // so only uncompressed images can be checked here.
        if self.settings.effective_compression().is_identity()
            && source.size.as_u64() > target_bytes
        {
            return Some(format!(
                "The image ({}) is larger than the target ({}). Pick a larger disk.",
                format_size(source.size.as_u64()),
                target_size_label(target)
            ));
        }
        None
    }

    /// Turn the wizard's choices into a [`BurnPlan`] for the event loop to
    /// pick up.
    fn request_burn(&mut self) {
        if self.blocker().is_some() {
            return;
        }
        let (Some(source), Some(target)) = (&self.chosen_source, &self.chosen_target) else {
            return;
        };
        match WriteVerifyWorkflow::new(
            source.path.clone(),
            self.settings.effective_compression(),
            target.clone(),
        ) {
            Ok(workflow) => {
                self.burn = Some(BurnPlan {
                    workflow,
                    root: self.settings.root(),
                })
            }
            Err(e) => self
                .confirm
                .set_error(format!("cannot read {}: {e}", source.path.display())),
        }
    }

    /// Everything the Confirm step shows.
    fn summary(&self) -> Summary {
        let (Some(source), Some(target)) = (&self.chosen_source, &self.chosen_target) else {
            return Summary::default();
        };
        let compression = self.settings.effective_compression();
        Summary {
            source: source.path.to_string_lossy().into_owned(),
            size: if compression.is_identity() {
                format_size(source.size.as_u64())
            } else {
                format!("{} (compressed)", format_size(source.size.as_u64()))
            },
            compression: compression.to_string(),
            hash: match &self.hash_status {
                Some(HashStatus::Verified(alg)) => format!("{alg} verified"),
                Some(HashStatus::Skipped) | None => "not verified (skipped)".into(),
            },
            hash_verified: matches!(self.hash_status, Some(HashStatus::Verified(_))),
            target: target.devnode.to_string_lossy().into_owned(),
            model: target.model.to_string(),
            target_size: target_size_label(target),
            blocker: self.blocker(),
        }
    }

    /// Draw the whole wizard: header, the current screen and the footer.
    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.too_small = area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1;
        if self.too_small {
            self.step_areas.clear();
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from("Terminal too small."),
                    Line::from("Enlarge the window, or press q to quit."),
                    Line::from(format!(
                        "Need {}x{}, have {}x{}.",
                        MIN_SIZE.0, MIN_SIZE.1, area.width, area.height
                    )),
                ])
                .wrap(Wrap { trim: true }),
                area,
            );
            return;
        }

        let [header, body, footer] = Layout::vertical([
            Constraint::Length(HEADER_HEIGHT),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(area);

        self.step_areas =
            chrome::render_header(frame, header, self.screen, &|step| self.can_visit(step));

        if let Some(verification) = &self.verification {
            render_verification(frame, body, verification);
        } else {
            match self.screen {
                Screen::Source => self.source.render(frame, body),
                Screen::Target => self.target.render(frame, body, self.chosen_source.as_ref()),
                Screen::Settings => self.settings.render(
                    frame,
                    body,
                    self.chosen_source.as_ref(),
                    self.chosen_target.as_ref(),
                ),
                Screen::Confirm => {
                    let summary = self.summary();
                    self.confirm.render(frame, body, &summary);
                }
                Screen::Progress => (),
            }
        }

        let (hints, global) = self.footer_hints();
        chrome::render_footer(frame, footer, &hints, &global);

        if self.help_open {
            chrome::render_help(frame, area);
        }
    }

    /// Key bindings for the footer: the ones specific to what is on screen,
    /// and the global ones.
    ///
    /// While text is being typed, `?` and `q` are text, so the global
    /// bindings fall back to the keys that still work.
    fn footer_hints(&self) -> (Hints, Hints) {
        if self.help_open {
            return (vec![("any key", "closes help")], Vec::new());
        }
        let (hints, typing) = match (&self.verification, self.screen) {
            (Some(Verification::Running { .. }), _) => (vec![("Esc", "cancel")], false),
            (Some(_), _) => (vec![("Enter", "back to settings")], false),
            (None, Screen::Source) => (self.source.key_hints(), self.source.is_typing()),
            (None, Screen::Target) => (self.target.key_hints(), false),
            (None, Screen::Settings) => (self.settings.key_hints(), self.settings.is_typing()),
            (None, Screen::Confirm) => (self.confirm.key_hints(), false),
            (None, Screen::Progress) => (Vec::new(), false),
        };
        let global = if typing {
            vec![("F1", "help")]
        } else {
            vec![("?", "help"), ("q", "quit")]
        };
        (hints, global)
    }

    /// Every key binding that currently does something.
    #[cfg(test)]
    pub fn key_hints(&self) -> Hints {
        let (mut hints, global) = self.footer_hints();
        hints.extend(global);
        hints
    }

    /// Whether the help overlay is showing.
    #[cfg(test)]
    pub fn help_is_open(&self) -> bool {
        self.help_open
    }
}

/// Draw the hash check: a progress bar while it runs, or what went wrong.
fn render_verification(frame: &mut Frame, area: Rect, verification: &Verification) {
    let block = Block::bordered().title(" Verifying the image ");
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let red = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(Color::DarkGray);

    match verification {
        Verification::Running { check, done, total } => {
            let [text_area, _, gauge_area, _] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(0),
            ])
            .areas(inner);
            frame.render_widget(
                Paragraph::new(format!(
                    "Computing the {} hash of the image: {} of {}",
                    check.alg,
                    format_size(*done),
                    format_size(*total)
                )),
                text_area,
            );
            let ratio = if *total == 0 {
                0.0
            } else {
                (*done as f64 / *total as f64).clamp(0.0, 1.0)
            };
            frame.render_widget(
                Gauge::default()
                    .ratio(ratio)
                    .gauge_style(Style::new().fg(Color::Green)),
                gauge_area,
            );
        }
        Verification::Mismatch {
            alg,
            expected,
            actual,
        } => frame.render_widget(
            Paragraph::new(vec![
                Line::styled(format!("The {alg} hash does not match!"), red),
                Line::default(),
                Line::from(vec![
                    Span::styled("Expected: ", dim),
                    Span::raw(expected.clone()),
                ]),
                Line::from(vec![
                    Span::styled("Actual:   ", dim),
                    Span::raw(actual.clone()),
                ]),
                Line::default(),
                Line::from("The image may be corrupted, or the hash belongs to another file."),
                Line::from(
                    "Go back and correct the hash, or clear it to continue without verification.",
                ),
            ])
            .wrap(Wrap { trim: false }),
            inner,
        ),
        Verification::Failed(message) => frame.render_widget(
            Paragraph::new(vec![
                Line::styled("The image could not be hashed.", red),
                Line::default(),
                Line::from(message.clone()),
            ])
            .wrap(Wrap { trim: false }),
            inner,
        ),
    }
}
