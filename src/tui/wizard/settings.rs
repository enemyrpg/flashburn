//! The Settings step: a form whose fields map onto the options of the `burn`
//! subcommand.

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::{
    chrome::{button, ellipsize_start},
    source::{BrowseFor, SourceScreen},
    state::{Outcome, SourceImage},
};
use crate::{
    codec::compression::{AVAILABLE_FORMATS, CompressionFormat},
    tui::{
        cli::{HashOf, UseSudo},
        hashing::{HashCheck, HashFromFile, hasher_compression, parse_unambiguous_hash},
    },
    util::device::WriteTarget,
};

/// Width of the column holding the field labels.
const LABEL_WIDTH: u16 = 12;

/// Shown in the empty hash field.
const EMPTY_HASH_HINT: &str = "leave empty to skip verification";

/// Shown when Next is pressed before the user has decided about the hash.
const HASH_CHOICE_NEEDED: &str =
    "Type the image's hash, or press Enter on the empty Hash field to skip verification.";

/// The fields of the form, in focus order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// How the image is compressed.
    Compression,
    /// The expected hash of the image, typed or taken from a hash file.
    Hash,
    /// Opens a file browser to take the hash from a different file.
    HashFile,
    /// Whether the hash is of the file as stored or of its decompressed
    /// contents. Only present for compressed images.
    HashOf,
    /// Whether to become root when the target is not writable.
    Root,
    /// Return to the Target step.
    Back,
    /// Continue to the Confirm step.
    Next,
}

/// What the form currently says about hash verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashPlan {
    /// The hash field is empty and the user has not yet said that this is
    /// intentional.
    Undecided,
    /// The user chose not to verify the image.
    Skip,
    /// Verify the image against this.
    Check(HashCheck),
    /// The hash cannot be used as given; the message says why.
    Invalid(String),
}

/// State of the Settings step.
#[derive(Debug)]
pub struct SettingsScreen {
    /// The image these settings were set up for.
    image: Option<PathBuf>,
    /// Compression guessed from the image's file name.
    detected: Option<CompressionFormat>,
    /// Compression chosen by the user; [`None`] means "auto".
    compression: Option<CompressionFormat>,
    /// Hash typed by the user. Ignored while `hash_file` is set.
    hash_text: String,
    /// Hash taken from a file, either discovered next to the image or picked.
    hash_file: Option<HashFromFile>,
    /// Whether the user confirmed that the empty hash field means "skip".
    skip_acknowledged: bool,
    hash_of: HashOf,
    root: UseSudo,
    focus: Field,
    /// Problem to show under the form.
    message: Option<String>,
    /// File browser for picking a hash file, while it is open.
    picker: Option<SourceScreen>,
    /// Where each field was last drawn, for mouse hit-testing.
    field_areas: Vec<(Rect, Field)>,
}

impl Default for SettingsScreen {
    fn default() -> Self {
        Self {
            image: None,
            detected: None,
            compression: None,
            hash_text: String::new(),
            hash_file: None,
            skip_acknowledged: false,
            // A published hash is almost always that of the file as
            // downloaded, i.e. still compressed.
            hash_of: HashOf::Compressed,
            root: UseSudo::Ask,
            focus: Field::Hash,
            message: None,
            picker: None,
            field_areas: Vec::new(),
        }
    }
}

impl SettingsScreen {
    /// Prepare the form for `source`.
    ///
    /// The first time a given image is seen this resets the form and looks
    /// next to the image for a hash file that lists it. If one is found its
    /// hash is used; otherwise the Hash field gets the focus so the user has
    /// to decide between typing a hash and skipping verification. Calling it
    /// again for the same image keeps what the user entered.
    pub fn open_for(&mut self, source: &SourceImage) {
        if self.image.as_deref() == Some(source.path.as_path()) {
            return;
        }
        *self = Self {
            image: Some(source.path.clone()),
            detected: source.compression,
            hash_file: HashFromFile::discover(&source.path),
            root: self.root,
            ..Self::default()
        };
        self.focus = if self.hash_file.is_some() {
            Field::Compression
        } else {
            Field::Hash
        };
    }

    /// The compression the image will be read with.
    pub fn effective_compression(&self) -> CompressionFormat {
        self.compression
            .or(self.detected)
            .unwrap_or(CompressionFormat::Identity)
    }

    /// The root-escalation policy chosen on the form.
    pub fn root(&self) -> UseSudo {
        self.root
    }

    /// The field that has the keyboard focus.
    #[cfg(test)]
    pub fn focus(&self) -> Field {
        self.focus
    }

    /// The hash file in use, if any.
    #[cfg(test)]
    pub fn hash_file(&self) -> Option<&HashFromFile> {
        self.hash_file.as_ref()
    }

    /// Whether key presses currently go into a text field.
    pub fn is_typing(&self) -> bool {
        match &self.picker {
            Some(picker) => picker.is_typing(),
            None => self.focus == Field::Hash,
        }
    }

    /// Put the focus on the Hash field, e.g. after a failed verification.
    pub fn focus_hash(&mut self) {
        self.focus = Field::Hash;
    }

    /// What the form says about hash verification.
    pub fn hash_plan(&self) -> HashPlan {
        let compression = hasher_compression(self.effective_compression(), self.hash_of);

        if let Some(file) = &self.hash_file {
            return match file.algs.as_slice() {
                [alg] => HashPlan::Check(HashCheck {
                    expected_hash: file.expected_hash.clone(),
                    alg: *alg,
                    hasher_compression: compression,
                }),
                _ => HashPlan::Invalid(format!(
                    "Cannot tell which algorithm the hash in {} uses.",
                    file.file_name
                )),
            };
        }

        let text = self.hash_text.trim();
        if text.is_empty() {
            return if self.skip_acknowledged {
                HashPlan::Skip
            } else {
                HashPlan::Undecided
            };
        }
        match parse_unambiguous_hash(text) {
            Ok((alg, expected_hash)) => HashPlan::Check(HashCheck {
                expected_hash,
                alg,
                hasher_compression: compression,
            }),
            Err(message) => HashPlan::Invalid(message),
        }
    }

    /// The fields currently on the form, in focus order.
    fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Compression, Field::Hash, Field::HashFile];
        if !self.effective_compression().is_identity() {
            fields.push(Field::HashOf);
        }
        fields.extend([Field::Root, Field::Back, Field::Next]);
        fields
    }

    fn move_focus(&mut self, delta: isize) {
        let fields = self.fields();
        let current = fields.iter().position(|f| *f == self.focus).unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(fields.len() as isize);
        self.focus = fields[next as usize];
    }

    /// Every choice offered for compression: auto first, then each format.
    fn compression_choices() -> Vec<Option<CompressionFormat>> {
        std::iter::once(None)
            .chain(AVAILABLE_FORMATS.iter().copied().map(Some))
            .collect()
    }

    /// Step the focused multiple-choice field forwards or backwards.
    fn cycle(&mut self, field: Field, delta: isize) {
        fn step<T: Copy + PartialEq>(choices: &[T], current: T, delta: isize) -> T {
            let i = choices.iter().position(|c| *c == current).unwrap_or(0) as isize;
            choices[(i + delta).rem_euclid(choices.len() as isize) as usize]
        }

        match field {
            Field::Compression => {
                self.compression = step(&Self::compression_choices(), self.compression, delta);
                // The field for "hash is of" may just have disappeared.
                if !self.fields().contains(&self.focus) {
                    self.focus = Field::Compression;
                }
            }
            Field::HashOf => {
                self.hash_of = step(&[HashOf::Compressed, HashOf::Raw], self.hash_of, delta)
            }
            Field::Root => {
                self.root = step(
                    &[UseSudo::Ask, UseSudo::Always, UseSudo::Never],
                    self.root,
                    delta,
                )
            }
            _ => (),
        }
    }

    /// React to Enter (or a click) on `field`.
    fn activate(&mut self, field: Field) -> Outcome {
        match field {
            Field::Compression | Field::HashOf | Field::Root => self.move_focus(1),
            Field::Hash => match self.hash_plan() {
                HashPlan::Invalid(_) => (),
                HashPlan::Undecided => {
                    self.skip_acknowledged = true;
                    self.message = None;
                    self.move_focus(1);
                }
                HashPlan::Skip | HashPlan::Check(_) => {
                    self.message = None;
                    self.move_focus(1);
                }
            },
            Field::HashFile => {
                let dir = self
                    .image
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_owned)
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.picker = Some(SourceScreen::browsing_for(BrowseFor::HashFile, dir));
            }
            Field::Back => return Outcome::Back,
            Field::Next => return self.try_next(),
        }
        Outcome::Consumed
    }

    /// Leave the form if it is complete; otherwise point at what is missing.
    fn try_next(&mut self) -> Outcome {
        match self.hash_plan() {
            HashPlan::Undecided => {
                self.focus = Field::Hash;
                self.message = Some(HASH_CHOICE_NEEDED.into());
                Outcome::Consumed
            }
            HashPlan::Invalid(_) => {
                self.focus = Field::Hash;
                self.message = Some("Fix or clear the hash before continuing.".into());
                Outcome::Consumed
            }
            HashPlan::Skip | HashPlan::Check(_) => {
                self.message = None;
                Outcome::Next
            }
        }
    }

    /// Use the hash that `hash_file` lists for the image, if it lists one.
    fn use_hash_file(&mut self, hash_file: &Path) {
        let Some(image) = self.image.clone() else {
            return;
        };
        match HashFromFile::from_user_file(&image, hash_file) {
            Some(found) => {
                self.hash_file = Some(found);
                self.hash_text.clear();
                self.skip_acknowledged = false;
                self.message = None;
            }
            None => {
                self.message = Some(format!(
                    "{} has no hash for {}.",
                    hash_file.display(),
                    image
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ));
            }
        }
    }

    /// Forget the hash file and whatever was typed.
    fn clear_hash(&mut self) {
        self.hash_file = None;
        self.hash_text.clear();
        self.skip_acknowledged = false;
    }

    /// React to a key press.
    pub fn handle_key(&mut self, key: KeyEvent) -> Outcome {
        if let Some(picker) = &mut self.picker {
            match picker.handle_key(key) {
                Outcome::SourceChosen(file) => {
                    self.picker = None;
                    self.use_hash_file(&file.path);
                }
                Outcome::Ignored if key.code == KeyCode::Esc => self.picker = None,
                // `q` must not quit the wizard from inside the browser.
                _ => (),
            }
            return Outcome::Consumed;
        }

        match key.code {
            KeyCode::Tab | KeyCode::Down => self.move_focus(1),
            KeyCode::BackTab | KeyCode::Up => self.move_focus(-1),
            KeyCode::Enter => return self.activate(self.focus),
            _ if self.focus == Field::Hash => return self.handle_key_hash(key),
            KeyCode::Char('j') => self.move_focus(1),
            KeyCode::Char('k') => self.move_focus(-1),
            KeyCode::Right | KeyCode::Char('l') => self.cycle_or_move(1),
            KeyCode::Left | KeyCode::Char('h') => self.cycle_or_move(-1),
            KeyCode::Char(' ') => match self.focus {
                Field::Compression | Field::HashOf | Field::Root => self.cycle(self.focus, 1),
                other => return self.activate(other),
            },
            KeyCode::Backspace | KeyCode::Delete if self.focus == Field::HashFile => {
                self.clear_hash()
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    /// Left/Right change a multiple-choice field and move between the two
    /// buttons.
    fn cycle_or_move(&mut self, delta: isize) {
        match self.focus {
            Field::Compression | Field::HashOf | Field::Root => self.cycle(self.focus, delta),
            Field::Back | Field::Next => {
                self.focus = if delta > 0 { Field::Next } else { Field::Back }
            }
            _ => (),
        }
    }

    /// Keys while the Hash text field has the focus. Every printable key is
    /// text here, so nothing falls through to global bindings such as `q`.
    fn handle_key_hash(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                // Typing replaces a hash that came from a file.
                self.hash_file = None;
                self.hash_text.push(c);
                self.skip_acknowledged = false;
                self.message = None;
            }
            KeyCode::Backspace => {
                if self.hash_file.take().is_none() {
                    self.hash_text.pop();
                }
                self.skip_acknowledged = false;
            }
            KeyCode::Delete => self.clear_hash(),
            // Esc leaves the step, as on every other field.
            KeyCode::Esc => return Outcome::Ignored,
            _ => (),
        }
        Outcome::Consumed
    }

    /// React to a mouse event.
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Outcome {
        if let Some(picker) = &mut self.picker {
            if let Outcome::SourceChosen(file) = picker.handle_mouse(mouse) {
                self.picker = None;
                self.use_hash_file(&file.path);
            }
            return Outcome::Consumed;
        }

        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return Outcome::Ignored;
        }
        let Some((_, field)) = self
            .field_areas
            .iter()
            .find(|(area, _)| area.contains((mouse.column, mouse.row).into()))
            .copied()
        else {
            return Outcome::Ignored;
        };

        self.focus = field;
        match field {
            Field::Compression | Field::HashOf | Field::Root => self.cycle(field, 1),
            Field::Hash => (),
            Field::HashFile | Field::Back | Field::Next => return self.activate(field),
        }
        Outcome::Consumed
    }

    /// Key bindings that currently do something, for the footer.
    pub fn key_hints(&self) -> Vec<(&'static str, &'static str)> {
        if let Some(picker) = &self.picker {
            return picker.key_hints();
        }
        let mut hints = vec![("↑↓", "field")];
        match self.focus {
            Field::Compression | Field::HashOf | Field::Root => hints.push(("←→", "change")),
            Field::Hash => hints.push(("Enter", "accept")),
            Field::HashFile => hints.extend([("Enter", "browse"), ("Del", "clear")]),
            Field::Back | Field::Next => hints.push(("Enter", "press")),
        }
        hints.push(("Esc", "back"));
        hints
    }

    /// Draw the form into `area`.
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        source: Option<&SourceImage>,
        target: Option<&WriteTarget>,
    ) {
        if let Some(picker) = &mut self.picker {
            picker.render(frame, area);
            return;
        }

        let block = Block::bordered().title(" Settings ");
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let fields = self.fields();
        // One row per field, plus a note under Hash and a gap above the
        // buttons (which share a row).
        let mut constraints = vec![
            Constraint::Length(1), // source
            Constraint::Length(1), // target
            Constraint::Length(1), // gap
        ];
        for field in &fields {
            match field {
                Field::Hash => constraints.extend([Constraint::Length(1), Constraint::Length(1)]),
                Field::Back => constraints.extend([Constraint::Length(1), Constraint::Length(1)]),
                Field::Next => (),
                _ => constraints.push(Constraint::Length(1)),
            }
        }
        constraints.extend([Constraint::Length(1), Constraint::Min(0)]);
        let rows = Layout::vertical(constraints).split(inner);
        let mut rows = rows.iter().copied();
        let mut next_row = || rows.next().unwrap_or_default();

        render_summary_line(
            frame,
            next_row(),
            "Source: ",
            source.map(|s| (s.path.to_string_lossy().into_owned(), s.describe())),
        );
        render_summary_line(
            frame,
            next_row(),
            "Target: ",
            target.map(|t| {
                (
                    t.devnode.to_string_lossy().into_owned(),
                    format!("{}, {}", t.model, t.size),
                )
            }),
        );
        next_row();

        self.field_areas.clear();
        for field in fields {
            match field {
                Field::Compression => {
                    let value = match self.compression {
                        None => match self.detected {
                            Some(cf) if !cf.is_identity() => format!("auto (detected: {cf})"),
                            _ => "auto (detected: not compressed)".into(),
                        },
                        Some(CompressionFormat::Identity) => "none".into(),
                        Some(cf) => cf.to_string(),
                    };
                    self.render_choice(frame, next_row(), field, "Compression", &value);
                }
                Field::Hash => {
                    let row = next_row();
                    self.render_hash_field(frame, row);
                    self.render_hash_note(frame, next_row());
                }
                Field::HashFile => {
                    let row = next_row();
                    let value = match &self.hash_file {
                        Some(file) => file.file_name.clone(),
                        None => "none".into(),
                    };
                    self.render_row(
                        frame,
                        row,
                        field,
                        "Hash file",
                        vec![
                            Span::styled(value, self.value_style(field)),
                            Span::styled(
                                "  (Enter to choose a file)",
                                Style::new().fg(Color::DarkGray),
                            ),
                        ],
                    );
                }
                Field::HashOf => {
                    let value = match self.hash_of {
                        HashOf::Compressed => "the compressed file",
                        HashOf::Raw => "the decompressed contents",
                    };
                    self.render_choice(frame, next_row(), field, "Hash is of", value);
                }
                Field::Root => {
                    let value = match self.root {
                        UseSudo::Ask => "ask if needed",
                        UseSudo::Always => "always",
                        UseSudo::Never => "never",
                    };
                    self.render_choice(frame, next_row(), field, "Become root", value);
                }
                Field::Back => {
                    next_row();
                    self.render_buttons(frame, next_row());
                }
                Field::Next => (),
            }
        }

        if let Some(message) = &self.message {
            frame.render_widget(
                Paragraph::new(message.as_str()).style(Style::new().fg(Color::Red)),
                next_row(),
            );
        }
    }

    fn value_style(&self, field: Field) -> Style {
        if self.focus == field {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Draw one labelled form row and remember where it is.
    fn render_row(
        &mut self,
        frame: &mut Frame,
        row: Rect,
        field: Field,
        label: &str,
        value: Vec<Span<'_>>,
    ) {
        let marker = if self.focus == field { "> " } else { "  " };
        let mut spans = vec![
            Span::raw(marker),
            Span::raw(format!("{label:<width$}", width = LABEL_WIDTH as usize)),
        ];
        spans.extend(value);
        frame.render_widget(Paragraph::new(Line::from(spans)), row);
        self.field_areas.push((row, field));
    }

    /// Draw a multiple-choice row.
    fn render_choice(
        &mut self,
        frame: &mut Frame,
        row: Rect,
        field: Field,
        label: &str,
        value: &str,
    ) {
        let style = self.value_style(field);
        self.render_row(
            frame,
            row,
            field,
            label,
            vec![
                Span::styled("‹ ", Style::new().fg(Color::DarkGray)),
                Span::styled(value.to_owned(), style),
                Span::styled(" ›", Style::new().fg(Color::DarkGray)),
            ],
        );
    }

    /// Draw the Hash text field, with a cursor when it has the focus.
    fn render_hash_field(&mut self, frame: &mut Frame, row: Rect) {
        let focused = self.focus == Field::Hash;
        let text = match &self.hash_file {
            Some(file) => base16::encode_lower(&file.expected_hash),
            None => self.hash_text.clone(),
        };
        let value_x = row.x + 2 + LABEL_WIDTH;
        let room = row.right().saturating_sub(value_x) as usize;

        let value = if text.is_empty() {
            let hint = if self.skip_acknowledged {
                "(none: verification skipped)"
            } else {
                EMPTY_HASH_HINT
            };
            Span::styled(hint, Style::new().fg(Color::DarkGray))
        } else {
            Span::styled(
                ellipsize_start(&text, room),
                Style::new().add_modifier(Modifier::BOLD),
            )
        };
        if focused {
            let shown = if text.is_empty() {
                0
            } else {
                text.chars().count().min(room)
            };
            let cursor_x = value_x + shown as u16;
            if cursor_x < row.right() {
                frame.set_cursor_position((cursor_x, row.y));
            }
        }
        self.render_row(frame, row, Field::Hash, "Hash", vec![value]);
    }

    /// Draw the line under the Hash field that says where the hash came from
    /// or what is wrong with it.
    fn render_hash_note(&self, frame: &mut Frame, row: Rect) {
        let dim = Style::new().fg(Color::DarkGray);
        let (text, style) = match (self.hash_plan(), &self.hash_file) {
            (HashPlan::Check(check), Some(file)) => (
                format!("{} hash found in {}", check.alg, file.file_name),
                Style::new().fg(Color::Green),
            ),
            (HashPlan::Check(check), None) => (format!("{} hash", check.alg), dim),
            (HashPlan::Invalid(message), _) => (message, Style::new().fg(Color::Red)),
            (HashPlan::Skip, _) => (
                "The image will not be verified before writing.".into(),
                Style::new().fg(Color::Yellow),
            ),
            (HashPlan::Undecided, _) => (
                "No hash file found next to the image. Press Enter here to skip.".into(),
                dim,
            ),
        };
        // Line the note up with the field values, unless it is too long to
        // fit there.
        let full_indent = 2 + LABEL_WIDTH as usize;
        let spare = (row.width as usize).saturating_sub(text.chars().count());
        let indent = " ".repeat(full_indent.min(spare));
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(indent),
                Span::styled(text, style),
            ])),
            row,
        );
    }

    /// Draw the Back and Next buttons side by side.
    fn render_buttons(&mut self, frame: &mut Frame, row: Rect) {
        let back = button("Back", self.focus == Field::Back);
        let next = button("Next", self.focus == Field::Next);
        let back_area = Rect {
            x: row.x + 2,
            width: (back.width() as u16).min(row.width.saturating_sub(2)),
            ..row
        };
        let next_area = Rect {
            x: back_area.right() + 2,
            width: next.width() as u16,
            ..row
        }
        .intersection(row);
        frame.render_widget(Paragraph::new(Line::from(back)), back_area);
        frame.render_widget(Paragraph::new(Line::from(next)), next_area);
        self.field_areas.push((back_area, Field::Back));
        self.field_areas.push((next_area, Field::Next));
    }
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
            let details = format!("  ({details})");
            let room = (area.width as usize).saturating_sub(label.len() + details.chars().count());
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
