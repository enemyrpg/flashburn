//! The Options section: a short form whose rows map onto the options of the
//! `burn` subcommand.

use std::path::{Path, PathBuf};

use clap::ValueEnum as _;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{
    chrome::{Hints, ellipsize_end, ellipsize_start, text_width},
    source::{BrowseFor, SourceScreen},
    state::{Outcome, SourceImage},
    theme,
};
use crate::{
    codec::compression::{AVAILABLE_FORMATS, CompressionFormat},
    tui::{
        cli::{HashOf, UseSudo},
        hashing::{HashCheck, HashFromFile, hasher_compression, parse_unambiguous_hash},
    },
};

/// The rows of the form, in order.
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
}

/// What the form currently says about hash verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashPlan {
    /// There is no hash and the user has not yet said that this is
    /// intentional.
    Undecided,
    /// The user chose not to verify the image.
    Skip,
    /// Verify the image against this.
    Check(HashCheck),
    /// The hash cannot be used as given; the message says why.
    Invalid(String),
}

/// State of the Options section.
#[derive(Debug)]
pub struct SettingsScreen {
    /// The image these options were set up for.
    image: Option<PathBuf>,
    /// Compression guessed from the image's file name.
    detected: Option<CompressionFormat>,
    /// Compression chosen by the user; [`None`] means "auto".
    compression: Option<CompressionFormat>,
    /// Hash typed by the user. Ignored while `hash_file` is set.
    hash_text: String,
    /// Hash taken from a file, either discovered next to the image or picked.
    hash_file: Option<HashFromFile>,
    /// Whether the user confirmed that having no hash means "skip".
    skip_acknowledged: bool,
    hash_of: HashOf,
    root: UseSudo,
    focus: Field,
    /// The hash being typed, while the Checksum row is being edited.
    editing: Option<String>,
    /// Problem to show under the form.
    message: Option<String>,
    /// File browser for picking a hash file, while it is open.
    picker: Option<SourceScreen>,
    /// Where each row and each choice of a segmented control was last drawn,
    /// for mouse hit-testing.
    field_areas: Vec<(Rect, Field)>,
    choice_areas: Vec<(Rect, Field, usize)>,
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
            focus: Field::Compression,
            editing: None,
            message: None,
            picker: None,
            field_areas: Vec::new(),
            choice_areas: Vec::new(),
        }
    }
}

/// Every choice offered for compression: auto first, then each format.
fn compression_choices() -> Vec<Option<CompressionFormat>> {
    std::iter::once(None)
        .chain(AVAILABLE_FORMATS.iter().copied().map(Some))
        .collect()
}

/// Short name of a compression choice, as used by `burn --compression`.
fn compression_label(choice: Option<CompressionFormat>) -> String {
    match choice {
        None => "auto".into(),
        Some(CompressionFormat::Identity) => "none".into(),
        Some(cf) => cf
            .to_possible_value()
            .map(|v| v.get_name().to_owned())
            .unwrap_or_else(|| cf.to_string()),
    }
}

const HASH_OF_CHOICES: [HashOf; 2] = [HashOf::Compressed, HashOf::Raw];
const ROOT_CHOICES: [UseSudo; 3] = [UseSudo::Ask, UseSudo::Always, UseSudo::Never];

/// A hash shortened for display: its first and last eight characters.
pub fn short_hash(hash: &[u8]) -> String {
    let hex = base16::encode_lower(hash);
    if hex.len() <= 20 {
        hex
    } else {
        format!("{}…{}", &hex[..8], &hex[hex.len() - 8..])
    }
}

impl SettingsScreen {
    /// Prepare the form for `source`.
    ///
    /// The first time a given image is seen this resets the form and looks
    /// next to the image for a hash file that lists it. If one is found its
    /// hash is used; otherwise the Checksum row gets the focus, because the
    /// user has to decide between typing a hash and skipping verification.
    /// Calling it again for the same image keeps what the user entered.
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

    /// The row that has the keyboard focus.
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
            None => self.editing.is_some(),
        }
    }

    /// Whether the user is in the middle of something inside this section
    /// (typing a hash or browsing for a hash file) that Tab should not
    /// interrupt.
    pub fn is_busy(&self) -> bool {
        self.picker.is_some() || self.editing.is_some()
    }

    /// Put the focus on the Checksum row, e.g. after a failed verification.
    pub fn focus_hash(&mut self) {
        self.picker = None;
        self.editing = None;
        self.focus = Field::Hash;
    }

    /// Title of the panel: the form's, or the file browser's while it is
    /// open.
    pub fn title(&self) -> &'static str {
        match &self.picker {
            Some(picker) => picker.title(),
            None => "Options",
        }
    }

    /// Note shown next to the title.
    pub fn note(&self) -> String {
        match &self.picker {
            Some(picker) => picker.note(),
            None if self.is_customised() => "changed from the defaults".into(),
            None => "the defaults are fine for most images".into(),
        }
    }

    /// Whether any choice differs from its default.
    pub fn is_customised(&self) -> bool {
        self.compression.is_some()
            || self.root != UseSudo::Ask
            || self.hash_of != HashOf::Compressed
    }

    /// One line saying what will happen about verification, for the sidebar.
    pub fn hash_summary(&self) -> String {
        match (self.hash_plan(), &self.hash_file) {
            (HashPlan::Check(check), Some(file)) => {
                format!("{} from {}", check.alg, file.file_name)
            }
            (HashPlan::Check(check), None) => format!("{} typed in", check.alg),
            (HashPlan::Skip, _) => "No verification".into(),
            (HashPlan::Undecided, _) => "Checksum: enter or skip".into(),
            (HashPlan::Invalid(_), _) => "Checksum not usable".into(),
        }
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

    /// The rows currently on the form, in order.
    fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Compression, Field::Hash, Field::HashFile];
        if !self.effective_compression().is_identity() {
            fields.push(Field::HashOf);
        }
        fields.push(Field::Root);
        fields
    }

    fn move_focus(&mut self, delta: isize) {
        let fields = self.fields();
        let current = fields.iter().position(|f| *f == self.focus).unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, fields.len() as isize - 1);
        self.focus = fields[next as usize];
    }

    /// How many choices the segmented control of `field` has, and which one
    /// is chosen.
    fn choice_state(&self, field: Field) -> Option<(usize, usize)> {
        let position = |len: usize, index: Option<usize>| Some((len, index.unwrap_or(0)));
        match field {
            Field::Compression => {
                let choices = compression_choices();
                position(
                    choices.len(),
                    choices.iter().position(|c| *c == self.compression),
                )
            }
            Field::HashOf => position(
                HASH_OF_CHOICES.len(),
                HASH_OF_CHOICES.iter().position(|c| *c == self.hash_of),
            ),
            Field::Root => position(
                ROOT_CHOICES.len(),
                ROOT_CHOICES.iter().position(|c| *c == self.root),
            ),
            Field::Hash | Field::HashFile => None,
        }
    }

    /// Choose the `index`th value of the segmented control of `field`.
    fn set_choice(&mut self, field: Field, index: usize) {
        match field {
            Field::Compression => {
                if let Some(choice) = compression_choices().get(index) {
                    self.compression = *choice;
                }
                // The row for "hash is of" may just have disappeared.
                if !self.fields().contains(&self.focus) {
                    self.focus = Field::Compression;
                }
            }
            Field::HashOf => {
                if let Some(choice) = HASH_OF_CHOICES.get(index) {
                    self.hash_of = *choice;
                }
            }
            Field::Root => {
                if let Some(choice) = ROOT_CHOICES.get(index) {
                    self.root = *choice;
                }
            }
            Field::Hash | Field::HashFile => (),
        }
        self.message = None;
    }

    /// Step the segmented control of `field` forwards or backwards, wrapping
    /// around.
    fn cycle(&mut self, field: Field, delta: isize) {
        if let Some((len, current)) = self.choice_state(field) {
            let next = (current as isize + delta).rem_euclid(len as isize) as usize;
            self.set_choice(field, next);
        }
    }

    /// React to Enter (or a click) on `field`.
    fn activate(&mut self, field: Field) {
        match field {
            Field::Compression | Field::HashOf | Field::Root => self.cycle(field, 1),
            Field::Hash => {
                self.editing = Some(String::new());
                self.message = None;
            }
            Field::HashFile => {
                let dir = self
                    .image
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_owned)
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.picker = Some(SourceScreen::browsing_for(BrowseFor::HashFile, dir));
                self.message = None;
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
                    hash_file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    image
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ));
            }
        }
    }

    /// Forget the hash file and whatever was typed. The user then has to
    /// decide again.
    fn clear_hash(&mut self) {
        self.hash_file = None;
        self.hash_text.clear();
        self.skip_acknowledged = false;
        self.message = None;
    }

    /// Finish editing the Checksum row. An empty field means "skip
    /// verification"; anything else has to be a valid hash.
    fn commit_edit(&mut self) {
        let Some(draft) = self.editing.clone() else {
            return;
        };
        let draft = draft.trim();
        if draft.is_empty() {
            self.clear_hash();
            self.skip_acknowledged = true;
            self.editing = None;
        } else if parse_unambiguous_hash(draft).is_ok() {
            self.clear_hash();
            self.hash_text = draft.to_owned();
            self.editing = None;
        }
        // An invalid hash stays in the field; the row says what is wrong.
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
                // Nothing else leaves the browser: `q` must not quit from
                // inside it and Tab must not leave the section.
                _ => (),
            }
            return Outcome::Consumed;
        }

        if let Some(draft) = &mut self.editing {
            match key.code {
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    draft.push(c)
                }
                KeyCode::Backspace => {
                    draft.pop();
                }
                KeyCode::Delete => draft.clear(),
                KeyCode::Esc => self.editing = None,
                KeyCode::Enter => self.commit_edit(),
                _ => (),
            }
            return Outcome::Consumed;
        }

        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.move_focus(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_focus(-1),
            KeyCode::Enter => self.activate(self.focus),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => self.cycle(self.focus, 1),
            KeyCode::Left | KeyCode::Char('h') => self.cycle(self.focus, -1),
            // Only Delete clears: Backspace means "back" everywhere else.
            KeyCode::Delete if matches!(self.focus, Field::Hash | Field::HashFile) => {
                self.clear_hash()
            }
            _ => return Outcome::Ignored,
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
        let position = (mouse.column, mouse.row).into();

        // A click anywhere else ends an edit without applying it.
        self.editing = None;

        if let Some((_, field, index)) = self
            .choice_areas
            .iter()
            .find(|(area, ..)| area.contains(position))
            .copied()
        {
            self.focus = field;
            self.set_choice(field, index);
            return Outcome::Consumed;
        }
        let Some((_, field)) = self
            .field_areas
            .iter()
            .find(|(area, _)| area.contains(position))
            .copied()
        else {
            return Outcome::Ignored;
        };
        self.focus = field;
        if matches!(field, Field::Hash | Field::HashFile) {
            self.activate(field);
        }
        Outcome::Consumed
    }

    /// Key bindings that currently do something, for the bottom bar.
    pub fn key_hints(&self) -> Hints {
        if let Some(picker) = &self.picker {
            return picker.key_hints();
        }
        if self.editing.is_some() {
            return vec![("Enter", "accept (empty = skip)"), ("Esc", "cancel")];
        }
        let mut hints = vec![("↑↓", "option")];
        match self.focus {
            Field::Compression | Field::HashOf | Field::Root => hints.push(("←→", "change")),
            Field::Hash => hints.extend([("Enter", "type or skip"), ("Del", "clear")]),
            Field::HashFile => hints.extend([("Enter", "browse"), ("Del", "clear")]),
        }
        hints
    }

    /// Draw the section into the content area of its panel.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        if let Some(picker) = &mut self.picker {
            picker.render(frame, area, focused);
            return;
        }

        self.field_areas.clear();
        self.choice_areas.clear();

        let fields = self.fields();
        // Each row is a line with the label and the control and a line of
        // explanation, with a blank line between rows if there is room.
        let message_height = u16::from(self.message.is_some());
        let needed_spaced = fields.len() as u16 * 3;
        let gap = u16::from(area.height >= needed_spaced + message_height);

        let mut y = area.y;
        for field in fields {
            let row = Rect {
                y,
                height: 2,
                ..area
            }
            .intersection(area);
            if row.height == 0 {
                break;
            }
            self.render_row(frame, area, row, gap, field, focused);
            self.field_areas.push((row, field));
            y = y.saturating_add(2 + gap);
        }

        if let Some(message) = &self.message {
            let bottom = Rect {
                y: area.bottom().saturating_sub(1),
                height: 1,
                ..area
            }
            .intersection(area);
            frame.render_widget(
                Paragraph::new(Line::styled(
                    format!(
                        "! {}",
                        ellipsize_end(message, (area.width as usize).saturating_sub(2))
                    ),
                    theme::danger(),
                )),
                bottom,
            );
        }
    }

    /// Draw one row of the form: label and control, then an explanation.
    fn render_row(
        &mut self,
        frame: &mut Frame,
        bounds: Rect,
        row: Rect,
        gap: u16,
        field: Field,
        focused: bool,
    ) {
        let is_focused = focused && self.focus == field;
        let label = match field {
            Field::Compression => "Compression",
            Field::Hash => "Checksum",
            Field::HashFile => "Checksum file",
            Field::HashOf => "Hash is of",
            Field::Root => "Run as root",
        };
        let marker = if self.focus == field { "> " } else { "  " };
        let label_style = if is_focused {
            theme::accent()
        } else {
            theme::bold()
        };
        let label_width = (marker.len() + text_width(label) + 2) as u16;
        let top = Rect { height: 1, ..row };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(marker, theme::accent()),
                Span::styled(label, label_style),
            ])),
            top,
        );

        // The control sits at the right edge of the first line.
        let control_area = Rect {
            x: top.x + label_width.min(top.width),
            width: top.width.saturating_sub(label_width),
            ..top
        };
        let note = match field {
            Field::Compression => {
                let labels: Vec<String> = compression_choices()
                    .into_iter()
                    .map(compression_label)
                    .collect();
                self.render_segments(frame, control_area, field, &labels);
                match (self.compression, self.detected) {
                    (None, Some(cf)) if !cf.is_identity() => {
                        format!("auto goes by the file name: {cf}.")
                    }
                    (None, _) => "auto goes by the file name: not compressed.".into(),
                    (Some(CompressionFormat::Identity), _) => {
                        "The image is written as it is, without decompressing.".into()
                    }
                    (Some(cf), _) => format!("The image is decompressed as {cf} while writing."),
                }
            }
            Field::HashOf => {
                self.render_segments(
                    frame,
                    control_area,
                    field,
                    &["compressed file".into(), "decompressed contents".into()],
                );
                "What the checksum was calculated from. Download pages list the compressed file's."
                    .into()
            }
            Field::Root => {
                self.render_segments(
                    frame,
                    control_area,
                    field,
                    &["ask".into(), "always".into(), "never".into()],
                );
                "What to do if you are not allowed to write to the drive.".into()
            }
            Field::Hash => self.render_hash(frame, control_area, is_focused),
            Field::HashFile => {
                let (text, style) = match &self.hash_file {
                    Some(file) => (file.file_name.clone(), theme::plain()),
                    None => ("none".to_owned(), theme::dim()),
                };
                render_right(frame, control_area, &text, style);
                "Enter to pick a file that lists the image's checksum.".into()
            }
        };

        // The explanation goes under the control. A long one may run on into
        // the blank line that separates the rows, if there is one.
        let note_area = Rect {
            x: row.x.saturating_add(2),
            y: row.y + 1,
            width: row.width.saturating_sub(2),
            height: 1 + gap,
        }
        .intersection(bounds);
        let style = if matches!(field, Field::Hash)
            && (matches!(self.hash_plan(), HashPlan::Invalid(_)) || self.edit_error().is_some())
        {
            theme::danger()
        } else {
            theme::dim()
        };
        let note = if gap == 0 {
            ellipsize_end(&note, note_area.width as usize)
        } else {
            note
        };
        frame.render_widget(
            Paragraph::new(Line::styled(note, style)).wrap(Wrap { trim: true }),
            note_area,
        );
    }

    /// Why the hash being typed is not usable yet, if it is not.
    fn edit_error(&self) -> Option<String> {
        let draft = self.editing.as_deref()?.trim();
        if draft.is_empty() {
            return None;
        }
        parse_unambiguous_hash(draft).err()
    }

    /// Draw the Checksum control and return the explanation to put under it.
    fn render_hash(&mut self, frame: &mut Frame, area: Rect, is_focused: bool) -> String {
        if let Some(draft) = &self.editing {
            // A text field as wide as the control area, with the cursor.
            let room = (area.width as usize).saturating_sub(1);
            let shown = ellipsize_start(draft, room);
            let x = area.right().saturating_sub((text_width(&shown) + 1) as u16);
            let field = Rect {
                x: x.max(area.x),
                width: area.right().saturating_sub(x.max(area.x)),
                ..area
            };
            frame.render_widget(
                Paragraph::new(Line::styled(shown.clone(), theme::bold())),
                field,
            );
            let cursor_x = field.x + text_width(&shown) as u16;
            if is_focused && cursor_x < area.right() {
                frame.set_cursor_position((cursor_x, area.y));
            }
            return match self.edit_error() {
                Some(error) => error,
                None if draft.trim().is_empty() => {
                    "Type or paste it. Leave empty and press Enter to skip.".into()
                }
                None => "Looks good. Enter to use it.".into(),
            };
        }

        match (self.hash_plan(), &self.hash_file) {
            (HashPlan::Check(check), file) => {
                render_right(
                    frame,
                    area,
                    &format!("{} {}", check.alg, short_hash(&check.expected_hash)),
                    theme::success(),
                );
                match file {
                    Some(file) => format!(
                        "From {} next to the image. Enter to change or clear.",
                        file.file_name
                    ),
                    None => "Typed in. Enter to change or clear.".into(),
                }
            }
            (HashPlan::Skip, _) => {
                render_right(frame, area, "skipped", theme::accent());
                "The image will not be verified before writing. Enter to set a checksum.".into()
            }
            (HashPlan::Undecided, _) => {
                render_right(frame, area, "not set", theme::danger());
                "No checksum file found. Press Enter to type one, or Enter twice to skip.".into()
            }
            (HashPlan::Invalid(message), _) => {
                render_right(frame, area, "not usable", theme::danger());
                message
            }
        }
    }

    /// Draw a segmented control at the right edge of `area` and remember
    /// where each choice is.
    fn render_segments(&mut self, frame: &mut Frame, area: Rect, field: Field, labels: &[String]) {
        let Some((_, chosen)) = self.choice_state(field) else {
            return;
        };
        let total: usize = labels.iter().map(|l| text_width(l) + 2).sum::<usize>()
            + labels.len().saturating_sub(1);
        let mut x = area.right().saturating_sub(total as u16).max(area.x);
        let mut spans = Vec::new();
        let start_x = x;
        for (index, label) in labels.iter().enumerate() {
            let text = format!(" {label} ");
            let width = text_width(&text) as u16;
            let segment = Rect { x, width, ..area }.intersection(area);
            if segment.width > 0 {
                self.choice_areas.push((segment, field, index));
            }
            let style = if index == chosen {
                theme::accent_block()
            } else {
                theme::dim()
            };
            spans.push(Span::styled(text, style));
            spans.push(Span::raw(" "));
            x = x.saturating_add(width + 1);
        }
        spans.pop();
        let control = Rect {
            x: start_x,
            width: area.right().saturating_sub(start_x),
            ..area
        };
        frame.render_widget(Paragraph::new(Line::from(spans)), control);
    }
}

/// Draw `text` at the right edge of `area`, shortened to fit.
fn render_right(frame: &mut Frame, area: Rect, text: &str, style: ratatui::style::Style) {
    let text = ellipsize_end(text, area.width as usize);
    frame.render_widget(
        Paragraph::new(Line::styled(text, style).right_aligned()),
        area,
    );
}
