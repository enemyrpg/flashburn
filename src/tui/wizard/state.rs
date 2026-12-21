//! The wizard's state, the reducer that turns terminal events into state
//! changes, and the function that draws the whole screen.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use bytesize::ByteSize;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{
    chrome::{
        self, Hints, TopKeys, bar_spans, format_size, render_popup, split_rows,
        split_rows_from_bottom,
    },
    confirm::{ConfirmInfo, ConfirmModal, ConfirmOutcome},
    escalate::{PasswordModal, PasswordOutcome},
    progress::{self, ProgressInfo, ProgressOutcome, ProgressScreen},
    settings::{HashPlan, SettingsScreen},
    sidebar::{self, BurnButton, Card, Mark, SidebarAreas},
    source::{SourceScreen, image_kind_short},
    target::{TargetScreen, target_kind_label, target_size_label},
    theme,
};
use crate::{
    codec::{compression::CompressionFormat, hash::HashAlg},
    facade::askpass::Password,
    facade::{
        WVState, WriteVerifyWorkflow, workflow::WorkflowState as _, workflow::hash::HashWorkflow,
    },
    tui::{
        cli::UseSudo,
        hashing::{HashCheck, HashVerdict},
    },
    util::device::WriteTarget,
};

/// Smallest terminal the wizard will lay itself out in.
///
/// Everything fits in this, in the compact layout; from 80 by 22 the sidebar
/// is shown in full.
pub const MIN_SIZE: (u16, u16) = (60, 20);

/// From this size up the sidebar is a column of cards rather than a few
/// lines above the panel.
const FULL_LAYOUT_SIZE: (u16, u16) = (80, 22);

/// The three things the user decides, each with a card in the sidebar and a
/// panel of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Which image to burn.
    Image,
    /// Which drive to burn it to.
    Drive,
    /// Compression, checksum and root options.
    Options,
}

impl Section {
    /// Every section, in order.
    pub const ALL: [Section; 3] = [Section::Image, Section::Drive, Section::Options];

    fn card_title(self) -> &'static str {
        match self {
            Section::Image => "1  IMAGE",
            Section::Drive => "2  DRIVE",
            Section::Options => "3  OPTIONS",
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

    /// The image's file name, for display.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }
}

/// What a section did with an input event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The section handled the event; nothing else should react to it.
    Consumed,
    /// The section has no use for the event; global bindings may apply.
    Ignored,
    /// The user picked a source image.
    SourceChosen(SourceImage),
    /// The user picked a target drive.
    TargetChosen(WriteTarget),
}

/// Work the wizard needs done outside of its own state.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Start computing the hash of the image.
    StartHash(HashWorkflow),
    /// Stop caring about the hash computation that is running.
    CancelHash,
    /// Hand this password to `sudo`, which is waiting for it.
    SubmitPassword(Password),
    /// Tell `sudo` that no password is coming.
    CancelPassword,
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

/// Where the check of the image against its expected hash stands. Shown as a
/// pop-up while it is set.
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

/// How the image stands with respect to hash verification once Burn has been
/// asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashStatus {
    /// The user chose not to verify.
    Skipped,
    /// The image matched the expected hash.
    Verified(HashAlg),
}

/// Everything needed to start writing, produced when the user confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnPlan {
    /// What to write where.
    pub workflow: WriteVerifyWorkflow,
    /// Whether to become root if the target is not writable.
    pub root: UseSudo,
    /// Whether the image was checked against a hash first.
    pub hash_verified: bool,
}

/// Complete state of the wizard.
#[derive(Debug)]
pub struct WizardState {
    /// The section shown in the main panel.
    section: Section,
    /// Whether the Burn button, rather than the section, has the focus.
    burn_focused: bool,
    /// State of the Image section (the file browser).
    pub source: SourceScreen,
    /// State of the Drive section (the drive list).
    pub target: TargetScreen,
    /// State of the Options section.
    pub settings: SettingsScreen,
    /// State of the progress screen, once a write has started.
    pub progress: ProgressScreen,
    /// The image picked in the Image section, once there is one.
    pub chosen_source: Option<SourceImage>,
    /// The drive picked in the Drive section, once there is one.
    pub chosen_target: Option<WriteTarget>,
    /// The hash check in progress or its failure, if any.
    pub verification: Option<Verification>,
    /// Outcome of hash verification, once Burn has been asked for.
    pub hash_status: Option<HashStatus>,
    /// The last check that the image passed, so an unchanged check is not
    /// run twice.
    passed_check: Option<(PathBuf, HashCheck)>,
    /// The confirmation pop-up, while it is open.
    confirm: Option<ConfirmModal>,
    /// The administrator-password pop-up, while root is being obtained.
    escalation: Option<PasswordModal>,
    /// A message for the bottom bar, shown until the next key press.
    notice: Option<String>,
    commands: Vec<Command>,
    burn: Option<BurnPlan>,
    quit: bool,
    /// Whether the key and mouse reference is shown on top of the screen.
    help_open: bool,
    /// Whether the last draw found the terminal too small to show anything.
    too_small: bool,
    /// Where the sidebar and the main panel were last drawn, for mouse
    /// hit-testing.
    sidebar_areas: SidebarAreas,
    panel_area: Rect,
}

impl WizardState {
    /// Start in the Image section with the file browser in `start_dir`.
    pub fn new(start_dir: PathBuf) -> Self {
        Self {
            section: Section::Image,
            burn_focused: false,
            source: SourceScreen::new(start_dir),
            target: TargetScreen::default(),
            settings: SettingsScreen::default(),
            progress: ProgressScreen::default(),
            chosen_source: None,
            chosen_target: None,
            verification: None,
            hash_status: None,
            passed_check: None,
            confirm: None,
            escalation: None,
            notice: None,
            commands: Vec::new(),
            burn: None,
            quit: false,
            help_open: false,
            too_small: false,
            sidebar_areas: SidebarAreas::default(),
            panel_area: Rect::default(),
        }
    }

    /// Start in the Drive section with `image` already picked.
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
        state.choose_source(image);
        Ok(state)
    }

    /// The section shown in the main panel.
    #[cfg(test)]
    pub fn section(&self) -> Section {
        self.section
    }

    /// Whether the Burn button has the keyboard focus.
    #[cfg(test)]
    pub fn burn_is_focused(&self) -> bool {
        self.burn_focused
    }

    /// Whether the confirmation pop-up is open.
    #[cfg(test)]
    pub fn confirm_is_open(&self) -> bool {
        self.confirm.is_some()
    }

    /// The confirmation pop-up, if it is open.
    #[cfg(test)]
    pub fn confirm(&self) -> Option<&ConfirmModal> {
        self.confirm.as_ref()
    }

    /// Where the sidebar's cards and the Burn button were last drawn.
    #[cfg(test)]
    pub fn sidebar_areas(&self) -> SidebarAreas {
        self.sidebar_areas
    }

    /// The message in the bottom bar, if there is one.
    #[cfg(test)]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Whether the help overlay is showing.
    #[cfg(test)]
    pub fn help_is_open(&self) -> bool {
        self.help_open
    }

    /// Whether the user asked to leave the wizard.
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Take the work the wizard wants done since the last call.
    pub fn take_commands(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.commands)
    }

    /// Take the request to start writing, if the user confirmed.
    pub fn take_burn(&mut self) -> Option<BurnPlan> {
        self.burn.take()
    }

    /// Open the administrator-password pop-up: root is being obtained in
    /// order to write to `device`.
    pub fn begin_escalation(&mut self, device: String) {
        self.confirm = None;
        self.help_open = false;
        self.notice = None;
        self.escalation = Some(PasswordModal::new(device));
    }

    /// `sudo` is asking for a password (again, if one was already given).
    pub fn password_requested(&mut self) {
        if let Some(modal) = &mut self.escalation {
            modal.password_requested();
        }
    }

    /// Close the administrator-password pop-up. Returns how many passwords
    /// were handed over while it was open.
    pub fn end_escalation(&mut self) -> u32 {
        self.escalation.take().map_or(0, |modal| modal.attempts())
    }

    /// The administrator-password pop-up, if it is open.
    #[cfg(test)]
    pub fn escalation(&self) -> Option<&PasswordModal> {
        self.escalation.as_ref()
    }

    /// Time has passed without input: advance whatever is animated.
    pub fn tick(&mut self) {
        if let Some(modal) = &mut self.escalation {
            modal.tick();
        }
    }

    /// Put `message` in the bottom bar until the next key press.
    pub fn set_notice(&mut self, message: impl Into<String>) {
        self.notice = Some(message.into());
    }

    /// Show why writing could not be started.
    pub fn report_start_failure(&mut self, message: String) {
        self.confirm = None;
        self.notice = Some(format!("Could not start writing: {message}"));
    }

    /// Replace the list of disks on the system. If the chosen drive is no
    /// longer there, it is un-chosen and anything that depended on it is
    /// closed.
    pub fn set_disks(&mut self, disks: Vec<WriteTarget>) {
        let chosen_gone = self.chosen_target.as_ref().is_some_and(|chosen| {
            // Targets pinned for development are not disks and never vanish.
            chosen.target_type != crate::util::device::Type::File
                && !disks.iter().any(|d| d.devnode == chosen.devnode)
        });
        self.target.set_disks(disks);
        if chosen_gone {
            self.chosen_target = None;
            self.confirm = None;
            if self.verification.take().is_some() {
                self.commands.push(Command::CancelHash);
            }
            self.notice = Some("The chosen drive was removed.".into());
            self.focus_section(Section::Drive);
        }
    }

    /// Whether key presses currently go into a text field.
    fn is_typing(&self) -> bool {
        if self.burn_focused || self.confirm.is_some() || self.verification.is_some() {
            return false;
        }
        match self.section {
            Section::Image => self.source.is_typing(),
            Section::Drive => false,
            Section::Options => self.settings.is_typing(),
        }
    }

    /// Whether the current section is in the middle of something that Tab
    /// and the section keys should not interrupt.
    fn section_is_busy(&self) -> bool {
        !self.burn_focused
            && match self.section {
                Section::Image => self.source.is_typing(),
                Section::Drive => false,
                Section::Options => self.settings.is_busy(),
            }
    }

    fn focus_section(&mut self, section: Section) {
        self.section = section;
        self.burn_focused = false;
    }

    /// Move the focus to the next or previous stop: the three sections, then
    /// the Burn button.
    fn cycle_focus(&mut self, delta: isize) {
        let stop = if self.burn_focused {
            3
        } else {
            Section::ALL
                .iter()
                .position(|s| *s == self.section)
                .unwrap_or(0) as isize
        };
        match (stop + delta).rem_euclid(4) {
            3 => self.burn_focused = true,
            n => self.focus_section(Section::ALL[n as usize]),
        }
    }

    /// The size of the image once written, if that is known in advance.
    fn image_bytes(&self) -> Option<u64> {
        let source = self.chosen_source.as_ref()?;
        // The decompressed size of a compressed image is not known up front.
        self.settings
            .effective_compression()
            .is_identity()
            .then(|| source.size.as_u64())
    }

    /// What still stands in the way of burning, and the section to fix it
    /// in.
    pub fn burn_blocker(&self) -> Option<(Section, String)> {
        let Some(source) = &self.chosen_source else {
            return Some((Section::Image, "Choose an image first.".into()));
        };
        let Some(target) = &self.chosen_target else {
            return Some((Section::Drive, "Choose a drive first.".into()));
        };
        match self.settings.hash_plan() {
            HashPlan::Undecided => {
                return Some((
                    Section::Options,
                    "Enter the image's checksum in Options, or choose to skip it.".into(),
                ));
            }
            HashPlan::Invalid(_) => {
                return Some((
                    Section::Options,
                    "The checksum in Options is not usable. Fix or clear it.".into(),
                ));
            }
            HashPlan::Skip | HashPlan::Check(_) => (),
        }
        if let (Some(image), Some(total)) = (self.image_bytes(), target.size.bytes())
            && image > total
        {
            return Some((
                Section::Drive,
                format!(
                    "The image ({}) is larger than the drive ({}). Choose a larger drive.",
                    format_size(source.size.as_u64()),
                    target_size_label(target)
                ),
            ));
        }
        None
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
                    self.confirm = Some(ConfirmModal::default());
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
        // user must not act on something they cannot see.
        if self.too_small {
            if key.code == KeyCode::Char('q') {
                self.quit = true;
            }
            return;
        }

        // The password pop-up takes every key, so nothing typed into it can
        // act on what is underneath or open anything on top.
        if let Some(modal) = &mut self.escalation {
            match modal.handle_key(key) {
                PasswordOutcome::Stay => (),
                PasswordOutcome::Submit(password) => {
                    self.commands.push(Command::SubmitPassword(password))
                }
                PasswordOutcome::Cancel => self.commands.push(Command::CancelPassword),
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

        self.notice = None;

        if self.verification.is_some() {
            self.handle_key_verification(key);
            return;
        }

        if let Some(confirm) = &mut self.confirm {
            match confirm.handle_key(key) {
                ConfirmOutcome::Stay => (),
                ConfirmOutcome::Cancel => self.confirm = None,
                ConfirmOutcome::Burn => self.request_burn(),
            }
            return;
        }

        // Tab moves between the sections, unless the section is in the
        // middle of something.
        if !self.section_is_busy() {
            match key.code {
                KeyCode::Tab => return self.cycle_focus(1),
                KeyCode::BackTab => return self.cycle_focus(-1),
                _ => (),
            }
        }

        let outcome = if self.burn_focused {
            match key.code {
                KeyCode::Enter | KeyCode::Char(' ') => {
                    self.activate_burn();
                    Outcome::Consumed
                }
                KeyCode::Esc | KeyCode::Backspace | KeyCode::Up | KeyCode::Char('k') => {
                    self.focus_section(Section::Options);
                    Outcome::Consumed
                }
                _ => Outcome::Ignored,
            }
        } else {
            match self.section {
                Section::Image => self.source.handle_key(key),
                Section::Drive => self.target.handle_key(key),
                Section::Options => self.settings.handle_key(key),
            }
        };

        if self.apply(outcome) == Outcome::Ignored {
            match key.code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Char('?') => self.help_open = true,
                KeyCode::Char('b') => self.activate_burn(),
                KeyCode::Char('1') => self.focus_section(Section::Image),
                KeyCode::Char('2') => self.focus_section(Section::Drive),
                KeyCode::Char('3') => self.focus_section(Section::Options),
                KeyCode::Esc | KeyCode::Backspace => match self.section {
                    Section::Image => (),
                    Section::Drive => self.focus_section(Section::Image),
                    Section::Options => self.focus_section(Section::Drive),
                },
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

    /// Close the hash check, cancelling it if it is still running. After a
    /// failure this leads to the Checksum option, where it can be put right.
    fn dismiss_verification(&mut self) {
        let failed = !matches!(self.verification, Some(Verification::Running { .. }));
        if !failed {
            self.commands.push(Command::CancelHash);
        }
        self.verification = None;
        if failed {
            self.focus_section(Section::Options);
            self.settings.focus_hash();
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.too_small || self.escalation.is_some() {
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
        if let Some(confirm) = &mut self.confirm {
            match confirm.handle_mouse(mouse) {
                ConfirmOutcome::Stay => (),
                ConfirmOutcome::Cancel => self.confirm = None,
                ConfirmOutcome::Burn => self.request_burn(),
            }
            return;
        }

        let position = Position::new(mouse.column, mouse.row);
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            self.notice = None;
            if let Some(index) = self
                .sidebar_areas
                .cards
                .iter()
                .position(|card| card.contains(position))
            {
                self.focus_section(Section::ALL[index]);
                return;
            }
            if self.sidebar_areas.burn.contains(position) {
                self.burn_focused = true;
                self.activate_burn();
                return;
            }
        }

        if !self.panel_area.contains(position) {
            return;
        }
        // A click in the panel gives the section the focus back.
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            self.burn_focused = false;
        }
        let outcome = match self.section {
            Section::Image => self.source.handle_mouse(mouse),
            Section::Drive => self.target.handle_mouse(mouse),
            Section::Options => self.settings.handle_mouse(mouse),
        };
        self.apply(outcome);
    }

    /// Act on the choices a section reports; hand everything else back.
    fn apply(&mut self, outcome: Outcome) -> Outcome {
        match outcome {
            Outcome::SourceChosen(image) => self.choose_source(image),
            Outcome::TargetChosen(target) => {
                self.chosen_target = Some(target);
                self.focus_section(Section::Options);
            }
            other => return other,
        }
        Outcome::Consumed
    }

    /// Make `image` the source, set the options up for it, and move on to
    /// the Drive section.
    fn choose_source(&mut self, image: SourceImage) {
        self.settings.open_for(&image);
        self.chosen_source = Some(image);
        self.hash_status = None;
        self.focus_section(Section::Drive);
    }

    /// React to the Burn button: say what is missing, or check the image and
    /// then ask for confirmation.
    fn activate_burn(&mut self) {
        if let Some((section, reason)) = self.burn_blocker() {
            self.focus_section(section);
            if section == Section::Options {
                self.settings.focus_hash();
            }
            self.notice = Some(reason);
            return;
        }
        let Some(source) = &self.chosen_source else {
            return;
        };
        match self.settings.hash_plan() {
            HashPlan::Undecided | HashPlan::Invalid(_) => (),
            HashPlan::Skip => {
                self.hash_status = Some(HashStatus::Skipped);
                self.confirm = Some(ConfirmModal::default());
            }
            HashPlan::Check(check) => {
                if self.passed_check.as_ref() == Some(&(source.path.clone(), check.clone())) {
                    self.hash_status = Some(HashStatus::Verified(check.alg));
                    self.confirm = Some(ConfirmModal::default());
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

    /// Turn the wizard's choices into a [`BurnPlan`] for the event loop to
    /// pick up.
    fn request_burn(&mut self) {
        self.confirm = None;
        if self.burn_blocker().is_some() {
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
                    hash_verified: matches!(self.hash_status, Some(HashStatus::Verified(_))),
                })
            }
            Err(e) => {
                self.notice = Some(format!("Cannot read {}: {e}", source.path.display()));
            }
        }
    }

    /// What the confirmation pop-up shows.
    fn confirm_info(&self) -> ConfirmInfo {
        let (Some(source), Some(target)) = (&self.chosen_source, &self.chosen_target) else {
            return ConfirmInfo::default();
        };
        let verified = matches!(self.hash_status, Some(HashStatus::Verified(_)));
        ConfirmInfo {
            model: target.model.to_string(),
            path: target.devnode.to_string_lossy().into_owned(),
            size: target_size_label(target),
            image: source.file_name(),
            hash: match &self.hash_status {
                Some(HashStatus::Verified(alg)) => format!("✓ Image verified ({alg})."),
                _ => "! The image was not verified against a checksum.".into(),
            },
            hash_verified: verified,
        }
    }

    /// The three sidebar cards. `active` is the section being worked on, or
    /// [`None`] once a write has started.
    fn cards(&self, active: Option<Section>) -> [Card; 3] {
        let mark = |section: Section, done: bool| {
            if active == Some(section) && !self.burn_focused {
                Mark::Active
            } else if done {
                Mark::Done
            } else {
                Mark::Todo
            }
        };
        let is_active = |section: Section| active == Some(section) && !self.burn_focused;

        let image = match &self.chosen_source {
            Some(source) => {
                let mut detail = vec![
                    format_size(source.size.as_u64()),
                    image_kind_short(&source.file_name()),
                ];
                if let HashPlan::Check(check) = self.settings.hash_plan() {
                    detail.push(check.alg.to_string());
                }
                Card {
                    title: Section::Image.card_title(),
                    mark: mark(Section::Image, true),
                    active: is_active(Section::Image),
                    main: source.file_name(),
                    detail: detail.join(" · "),
                    detail_is_path: false,
                }
            }
            None => Card {
                title: Section::Image.card_title(),
                mark: mark(Section::Image, false),
                active: is_active(Section::Image),
                main: "Choose an image".into(),
                detail: self.source.cwd().to_string_lossy().into_owned(),
                detail_is_path: true,
            },
        };

        let drive = match &self.chosen_target {
            Some(target) => Card {
                title: Section::Drive.card_title(),
                mark: mark(Section::Drive, true),
                active: is_active(Section::Drive),
                main: format!("{} · {}", target.model, target.devnode.to_string_lossy()),
                detail: format!(
                    "{} · {}",
                    target_size_label(target),
                    target_kind_label(target)
                ),
                detail_is_path: false,
            },
            None => Card {
                title: Section::Drive.card_title(),
                mark: mark(Section::Drive, false),
                active: is_active(Section::Drive),
                main: "Not selected".into(),
                detail: match (self.target.is_loaded(), self.target.visible_disks().len()) {
                    (false, _) => "Looking for drives…".into(),
                    (true, 0) => "Plug in a removable drive".into(),
                    (true, 1) => "1 drive available".into(),
                    (true, n) => format!("{n} drives available"),
                },
                detail_is_path: false,
            },
        };

        let decided = matches!(
            self.settings.hash_plan(),
            HashPlan::Skip | HashPlan::Check(_)
        );
        let options = Card {
            title: Section::Options.card_title(),
            mark: mark(Section::Options, self.chosen_source.is_some() && decided),
            active: is_active(Section::Options),
            main: if self.settings.is_customised() {
                "Customised".into()
            } else {
                "Defaults".into()
            },
            detail: match &self.chosen_source {
                Some(_) => self.settings.hash_summary(),
                None => "Checksum, compression, root".into(),
            },
            detail_is_path: false,
        };

        [image, drive, options]
    }

    /// Lay out the screen and draw the bars and the sidebar. Returns the
    /// area for the main panel, or [`None`] if the terminal is too small.
    fn render_frame(
        &mut self,
        frame: &mut Frame,
        cards: &[Card; 3],
        burn: &BurnButton,
        hints: &[(&str, &str)],
        top_keys: TopKeys,
    ) -> Option<Rect> {
        let area = frame.area();
        self.too_small = area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1;
        if self.too_small {
            self.sidebar_areas = SidebarAreas::default();
            self.panel_area = Rect::default();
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
            return None;
        }

        let [top, rest] = split_rows(area, 2);
        let [body, bottom] = split_rows_from_bottom(rest, 1);
        chrome::render_top_bar(frame, top, top_keys);
        chrome::render_bottom_bar(frame, bottom, hints, self.notice.as_deref());

        let full = area.width >= FULL_LAYOUT_SIZE.0 && area.height >= FULL_LAYOUT_SIZE.1;
        let panel = if full {
            let sidebar_width = if area.width >= 100 { 32 } else { 28 };
            let sidebar_area = Rect {
                width: sidebar_width,
                ..body
            };
            self.sidebar_areas = sidebar::render_sidebar(frame, sidebar_area, cards, burn, false);
            Rect {
                x: body.x + sidebar_width + 1,
                width: body.width - sidebar_width - 1,
                ..body
            }
        } else {
            let [sidebar_area, panel] = split_rows(body, sidebar::COMPACT_HEIGHT);
            self.sidebar_areas = sidebar::render_sidebar(frame, sidebar_area, cards, burn, true);
            panel
        };
        self.panel_area = panel;
        Some(panel)
    }

    /// Draw the wizard: bars, sidebar, the active section, and whatever
    /// pop-up is open.
    pub fn render(&mut self, frame: &mut Frame) {
        let cards = self.cards(Some(self.section));
        let burn = if self.burn_blocker().is_some() {
            BurnButton::Disabled {
                focused: self.burn_focused,
            }
        } else {
            BurnButton::Ready {
                focused: self.burn_focused,
            }
        };
        let hints = self.key_hints();
        let typing = self.is_typing();
        let keys = if self.escalation.as_ref().is_some_and(|m| m.is_visible()) {
            TopKeys::Password
        } else if typing {
            TopKeys::Typing
        } else {
            TopKeys::Normal
        };
        let Some(panel) = self.render_frame(frame, &cards, &burn, &hints, keys) else {
            return;
        };

        let focused = !self.burn_focused;
        let (title, note) = match self.section {
            Section::Image => (self.source.title(), self.source.note()),
            Section::Drive => (self.target.title(), self.target.note()),
            Section::Options => (self.settings.title(), self.settings.note()),
        };
        let content = chrome::render_panel(frame, panel, title, &note, focused);
        match self.section {
            Section::Image => self.source.render(frame, content, focused),
            Section::Drive => {
                let image_bytes = self.image_bytes();
                self.target.render(
                    frame,
                    content,
                    focused,
                    self.chosen_source.as_ref(),
                    image_bytes,
                    self.chosen_target.as_ref(),
                );
            }
            Section::Options => self.settings.render(frame, content, focused),
        }

        if let Some(verification) = &self.verification {
            render_verification(frame, verification);
        }
        if self.confirm.is_some() {
            let info = self.confirm_info();
            if let Some(confirm) = &mut self.confirm {
                confirm.render(frame, &info);
            }
        }
        if self.help_open {
            chrome::render_help(frame);
        }
        if let Some(modal) = &self.escalation {
            modal.render(frame);
        }
    }

    /// Draw the progress of a write that was started from the wizard: the
    /// same bars and sidebar, with the write in the main panel.
    pub fn render_progress(
        &mut self,
        frame: &mut Frame,
        child: &WVState,
        now: Instant,
        info: ProgressInfo,
    ) {
        let cards = self.cards(None);
        let burn = progress::burn_button(child);
        let hints = self.progress.key_hints(child.is_finished());
        let Some(panel) = self.render_frame(frame, &cards, &burn, &hints, TopKeys::Progress) else {
            return;
        };
        let (title, note) = ProgressScreen::title_and_note(child);
        let content = chrome::render_panel(frame, panel, title, note, true);
        self.progress.render(frame, content, child, now, info);
        self.progress.render_quit_modal(frame);
    }

    /// Feed a key press into the progress screen.
    pub fn handle_progress_key(&mut self, key: KeyEvent, child: &WVState) -> ProgressOutcome {
        if key.kind != KeyEventKind::Press {
            return ProgressOutcome::Stay;
        }
        self.progress.handle_key(key, child.result().is_some())
    }

    /// Key bindings that currently do something, for the bottom bar.
    pub fn key_hints(&self) -> Hints {
        if let Some(modal) = &self.escalation
            && modal.is_visible()
        {
            return modal.key_hints();
        }
        if self.help_open {
            return vec![("any key", "closes help")];
        }
        match &self.verification {
            Some(Verification::Running { .. }) => return vec![("Esc", "cancel")],
            Some(_) => return vec![("Enter", "back to options")],
            None => (),
        }
        if let Some(confirm) = &self.confirm {
            return confirm.key_hints();
        }
        if self.burn_focused {
            return vec![("Enter", "burn"), ("Tab", "section"), ("Esc", "back")];
        }
        let mut hints = match self.section {
            Section::Image => self.source.key_hints(),
            Section::Drive => self.target.key_hints(),
            Section::Options => self.settings.key_hints(),
        };
        if !self.section_is_busy() {
            hints.extend([("Tab", "section"), ("b", "burn")]);
        }
        hints
    }
}

/// Draw the hash check as a pop-up: a progress bar while it runs, or what
/// went wrong.
fn render_verification(frame: &mut Frame, verification: &Verification) {
    let width = frame.area().width.saturating_sub(4).min(76);
    match verification {
        Verification::Running { check, done, total } => {
            let inner = render_popup(
                frame,
                width,
                6,
                "Checking the image",
                theme::bold(),
                theme::border(true),
            );
            let ratio = if *total == 0 {
                0.0
            } else {
                *done as f64 / *total as f64
            };
            let percent = format!(" {:>3}%", (ratio.clamp(0.0, 1.0) * 100.0).floor() as u64);
            let mut bar = bar_spans(
                ratio,
                (inner.width as usize).saturating_sub(percent.len()),
                theme::accent(),
            );
            bar.push(Span::styled(percent, theme::bold()));
            frame.render_widget(
                Paragraph::new(vec![
                    Line::default(),
                    Line::raw(format!(
                        "Computing its {} checksum: {} of {}",
                        check.alg,
                        format_size(*done),
                        format_size(*total)
                    )),
                    Line::from(bar),
                    Line::styled("Esc to cancel", theme::dim()),
                ]),
                inner,
            );
        }
        Verification::Mismatch {
            alg,
            expected,
            actual,
        } => {
            let inner = render_popup(
                frame,
                width,
                13,
                "Checksum does not match",
                theme::danger(),
                theme::danger(),
            );
            frame.render_widget(
                Paragraph::new(vec![
                    Line::default(),
                    Line::styled(format!("Expected {alg}:"), theme::dim()),
                    Line::raw(expected.clone()),
                    Line::styled("Actual:", theme::dim()),
                    Line::raw(actual.clone()),
                    Line::default(),
                    Line::raw("The image may be corrupted, or the checksum is for another file."),
                    Line::raw("Nothing has been written."),
                    Line::styled(
                        "Enter: go to the Checksum option to correct or clear it",
                        theme::dim(),
                    ),
                ])
                .wrap(Wrap { trim: false }),
                inner,
            );
        }
        Verification::Failed(message) => {
            let inner = render_popup(
                frame,
                width,
                9,
                "The image could not be checked",
                theme::danger(),
                theme::danger(),
            );
            frame.render_widget(
                Paragraph::new(vec![
                    Line::default(),
                    Line::raw(message.clone()),
                    Line::default(),
                    Line::styled("Enter: back to the options", theme::dim()),
                ])
                .wrap(Wrap { trim: false }),
                inner,
            );
        }
    }
}
