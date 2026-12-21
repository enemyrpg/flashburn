//! The Source step: a file browser for picking the image to burn.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Cell, Paragraph, Row, Table, TableState},
};

use super::{
    chrome::{
        ellipsize_end, ellipsize_start, format_size, row_at, selection_style, step_selection,
        text_width,
    },
    state::{Outcome, SourceImage},
};
use crate::codec::compression::CompressionFormat;

/// File extensions (lowercase) treated as uncompressed disk images.
const IMAGE_EXTENSIONS: &[&str] = &["iso", "img", "raw", "bin", "dd", "wic", "usb"];

/// Column widths of the file table; the name column takes what is left.
const SIZE_WIDTH: u16 = 10;
const TYPE_WIDTH: u16 = 10;

/// Rows moved per mouse wheel notch or PageUp/PageDown press.
const SCROLL_STEP: isize = 3;
const PAGE_STEP: isize = 10;

/// File names (lowercase) that conventionally hold hashes of other files.
const HASH_FILE_MARKERS: &[&str] = &["md5", "sha1", "sha224", "sha256", "sha384", "sha512"];

/// What the browser is being used to pick. Decides which files are
/// highlighted and how the browser describes itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseFor {
    /// The disk image to burn.
    Image,
    /// A file listing the image's expected hash.
    HashFile,
}

impl BrowseFor {
    fn title(self) -> &'static str {
        match self {
            BrowseFor::Image => " Select the image to burn ",
            BrowseFor::HashFile => " Select a hash file ",
        }
    }

    /// Whether a file with this name is the kind of file being looked for.
    fn highlights(self, name: &str) -> bool {
        match self {
            BrowseFor::Image => looks_like_image(name),
            BrowseFor::HashFile => looks_like_hash_file(name),
        }
    }

    fn highlight_note(self) -> &'static str {
        match self {
            BrowseFor::Image => "Disk images are shown in green.",
            BrowseFor::HashFile => "Hash files are shown in green.",
        }
    }
}

/// What kind of thing a browser row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// The `..` row leading to the parent directory.
    Parent,
    /// A directory that can be opened.
    Dir,
    /// A file of the kind being looked for: a disk image (possibly
    /// compressed) or, when picking a hash file, a hash file.
    Image,
    /// Any other file. It can still be picked.
    Other,
}

/// One row in the file browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// File name without any directory part.
    pub name: String,
    /// What the row is.
    pub kind: EntryKind,
    /// File size in bytes; [`None`] for directories.
    pub size: Option<u64>,
}

impl Entry {
    /// Text for the Type column.
    fn type_label(&self, purpose: BrowseFor) -> String {
        match self.kind {
            EntryKind::Image if purpose == BrowseFor::HashFile => "hash file".into(),
            EntryKind::Parent | EntryKind::Dir => "directory".into(),
            EntryKind::Other => String::new(),
            // Compressed images are labelled by their extension ("xz image"),
            // which is shorter than the format's full name.
            EntryKind::Image => match Path::new(&self.name)
                .extension()
                .and_then(OsStr::to_str)
                .map(str::to_lowercase)
            {
                Some(ext) if !CompressionFormat::detect_from_extension(&ext).is_identity() => {
                    format!("{ext} image")
                }
                _ => "image".into(),
            },
        }
    }
}

/// Which field of the Source screen receives key presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFocus {
    /// The list of files.
    List,
    /// The path/filter text field.
    Input,
}

/// State of the Source step.
#[derive(Debug)]
pub struct SourceScreen {
    purpose: BrowseFor,
    cwd: PathBuf,
    /// Everything in `cwd`, directories first.
    entries: Vec<Entry>,
    /// Indices into `entries` that pass the current filter.
    visible: Vec<usize>,
    table: TableState,
    focus: SourceFocus,
    /// Text of the path/filter field. Text without a `/` filters the list as
    /// it is typed; text with one is a path to jump to on Enter.
    input: String,
    show_hidden: bool,
    /// Last error, shown until the next successful action.
    message: Option<String>,
    /// The row the last mouse click landed on. A row is opened by clicking
    /// it twice; a click on a row that was merely preselected only selects.
    last_clicked: Option<usize>,
    /// Where the list rows were last drawn, for mouse hit-testing.
    rows_area: Rect,
}

/// Whether a file name looks like a disk image we can burn.
pub fn looks_like_image(name: &str) -> bool {
    let Some(ext) = Path::new(name).extension().and_then(OsStr::to_str) else {
        return false;
    };
    let ext = ext.to_lowercase();
    IMAGE_EXTENSIONS.contains(&ext.as_str())
        || !CompressionFormat::detect_from_extension(&ext).is_identity()
}

/// Read `dir` into browser rows: `..` first, then directories, then files,
/// each group sorted case-insensitively.
/// Whether a file name looks like a list of hashes, such as `SHA256SUMS` or
/// `image.iso.sha256`.
pub fn looks_like_hash_file(name: &str) -> bool {
    let name = name.to_lowercase();
    HASH_FILE_MARKERS.iter().any(|m| name.contains(m))
}

fn read_entries(dir: &Path, show_hidden: bool, purpose: BrowseFor) -> std::io::Result<Vec<Entry>> {
    let mut entries = Vec::new();

    for dirent in std::fs::read_dir(dir)? {
        let Ok(dirent) = dirent else { continue };
        let name = dirent.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        // Follow symlinks, so a link to a directory can be opened. Broken
        // links are listed as plain files.
        let meta = std::fs::metadata(dirent.path()).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let kind = if is_dir {
            EntryKind::Dir
        } else if purpose.highlights(&name) {
            EntryKind::Image
        } else {
            EntryKind::Other
        };
        entries.push(Entry {
            size: meta.filter(|_| !is_dir).map(|m| m.len()),
            name,
            kind,
        });
    }

    entries.sort_by_cached_key(|e| (e.kind != EntryKind::Dir, e.name.to_lowercase()));

    if dir.parent().is_some() {
        entries.insert(
            0,
            Entry {
                name: "..".into(),
                kind: EntryKind::Parent,
                size: None,
            },
        );
    }

    Ok(entries)
}

impl SourceScreen {
    /// Open the browser in `dir`.
    ///
    /// If `dir` cannot be read the browser falls back to `/` and shows the
    /// error.
    pub fn new(dir: PathBuf) -> Self {
        Self::browsing_for(BrowseFor::Image, dir)
    }

    /// Open a browser in `dir` for picking the given kind of file.
    ///
    /// When picking something other than the image, Esc on the list is left
    /// to the caller (to close the browser) instead of going up a directory.
    pub fn browsing_for(purpose: BrowseFor, dir: PathBuf) -> Self {
        let mut screen = Self {
            purpose,
            cwd: PathBuf::from("/"),
            entries: Vec::new(),
            visible: Vec::new(),
            table: TableState::default(),
            focus: SourceFocus::List,
            input: String::new(),
            show_hidden: false,
            message: None,
            last_clicked: None,
            rows_area: Rect::default(),
        };
        if !screen.open_dir(&dir) {
            let message = screen.message.take();
            screen.open_dir(Path::new("/"));
            screen.message = screen.message.take().or(message);
        }
        screen
    }

    /// The directory currently listed.
    #[cfg(test)]
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// The rows currently listed, after filtering.
    #[cfg(test)]
    pub fn visible_entries(&self) -> impl Iterator<Item = &Entry> {
        self.visible.iter().map(|&i| &self.entries[i])
    }

    /// The highlighted row, if any.
    pub fn selected_entry(&self) -> Option<&Entry> {
        let index = *self.visible.get(self.table.selected()?)?;
        self.entries.get(index)
    }

    /// Which field has the keyboard focus.
    #[cfg(test)]
    pub fn focus(&self) -> SourceFocus {
        self.focus
    }

    /// Whether key presses currently go into the path/filter field.
    pub fn is_typing(&self) -> bool {
        self.focus == SourceFocus::Input
    }

    /// Highlight the row called `name`, if it is listed.
    pub fn select_by_name(&mut self, name: Option<&OsStr>) {
        let Some(name) = name.and_then(OsStr::to_str) else {
            return;
        };
        if let Some(pos) = self
            .visible
            .iter()
            .position(|&i| self.entries[i].name == name)
        {
            self.table.select(Some(pos));
        }
    }

    /// List `dir`. On failure the current listing is kept and the error is
    /// shown. Returns whether the directory was opened.
    fn open_dir(&mut self, dir: &Path) -> bool {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
        match read_entries(&dir, self.show_hidden, self.purpose) {
            Ok(entries) => {
                self.cwd = dir;
                self.entries = entries;
                self.input.clear();
                self.message = None;
                self.refilter();
                true
            }
            Err(e) => {
                self.message = Some(format!("Cannot open {}: {e}", dir.display()));
                false
            }
        }
    }

    /// Whether the text field holds a path to jump to rather than a filter.
    fn input_is_path(&self) -> bool {
        self.input.contains('/') || self.input.starts_with('~')
    }

    /// Recompute which rows are visible and reset the highlight to the top.
    fn refilter(&mut self) {
        self.last_clicked = None;
        let needle = if self.input_is_path() {
            String::new()
        } else {
            self.input.to_lowercase()
        };
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| needle.is_empty() || e.name.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect();
        *self.table.offset_mut() = 0;
        self.table.select((!self.visible.is_empty()).then_some(0));
    }

    fn move_by(&mut self, delta: isize) {
        self.table.select(step_selection(
            self.table.selected(),
            self.visible.len(),
            delta,
        ));
    }

    /// Go to the parent directory and highlight the directory we came from.
    fn go_up(&mut self) {
        let Some(parent) = self.cwd.parent().map(Path::to_owned) else {
            return;
        };
        let came_from = self.cwd.file_name().map(OsStr::to_owned);
        if self.open_dir(&parent) {
            self.select_by_name(came_from.as_deref());
        }
    }

    /// Open the highlighted directory or pick the highlighted file.
    fn activate(&mut self) -> Outcome {
        let Some(entry) = self.selected_entry().cloned() else {
            return Outcome::Consumed;
        };
        match entry.kind {
            EntryKind::Parent => {
                self.go_up();
                Outcome::Consumed
            }
            EntryKind::Dir => {
                self.open_dir(&self.cwd.join(&entry.name));
                Outcome::Consumed
            }
            EntryKind::Image | EntryKind::Other => self.choose(&self.cwd.join(&entry.name)),
        }
    }

    fn choose(&mut self, path: &Path) -> Outcome {
        match SourceImage::from_path(path) {
            Ok(image) => {
                self.message = None;
                Outcome::SourceChosen(image)
            }
            Err(e) => {
                self.message = Some(format!("Cannot use {}: {e}", path.display()));
                Outcome::Consumed
            }
        }
    }

    /// Resolve the typed path: open it if it is a directory, pick it if it is
    /// a file.
    fn submit_path(&mut self) -> Outcome {
        let typed = self.input.clone();
        let path = match typed.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                match std::env::var_os("HOME") {
                    Some(home) => PathBuf::from(home).join(rest.trim_start_matches('/')),
                    None => PathBuf::from(&typed),
                }
            }
            _ => self.cwd.join(&typed),
        };

        if path.is_dir() {
            if self.open_dir(&path) {
                self.focus = SourceFocus::List;
            }
            Outcome::Consumed
        } else if path.is_file() {
            self.choose(&path)
        } else {
            self.message = Some(format!("No such file or directory: {}", path.display()));
            Outcome::Consumed
        }
    }

    /// React to a key press.
    pub fn handle_key(&mut self, key: KeyEvent) -> Outcome {
        self.last_clicked = None;
        match self.focus {
            SourceFocus::Input => self.handle_key_input(key),
            SourceFocus::List => self.handle_key_list(key),
        }
    }

    fn handle_key_list(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::PageUp => self.move_by(-PAGE_STEP),
            KeyCode::PageDown => self.move_by(PAGE_STEP),
            KeyCode::Home => self.move_by(isize::MIN / 2),
            KeyCode::End => self.move_by(isize::MAX / 2),
            KeyCode::Enter => return self.activate(),
            KeyCode::Esc | KeyCode::Backspace => {
                if self.input.is_empty() {
                    if key.code == KeyCode::Esc && self.purpose != BrowseFor::Image {
                        return Outcome::Ignored;
                    }
                    self.go_up();
                } else {
                    self.input.clear();
                    self.refilter();
                }
            }
            KeyCode::Char('/') => {
                self.input.clear();
                self.refilter();
                self.focus = SourceFocus::Input;
            }
            KeyCode::Tab | KeyCode::BackTab => self.focus = SourceFocus::Input,
            KeyCode::Char('.') => {
                self.show_hidden = !self.show_hidden;
                let selected = self.selected_entry().map(|e| e.name.clone());
                let cwd = self.cwd.clone();
                if self.open_dir(&cwd) {
                    self.select_by_name(selected.as_deref().map(OsStr::new));
                }
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    fn handle_key_input(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.input.push(c);
                self.refilter();
            }
            KeyCode::Backspace => {
                if self.input.pop().is_none() {
                    self.focus = SourceFocus::List;
                }
                self.refilter();
            }
            KeyCode::Esc => {
                self.input.clear();
                self.refilter();
                self.focus = SourceFocus::List;
            }
            KeyCode::Enter => {
                if self.input_is_path() {
                    return self.submit_path();
                }
                // A filter stays applied; Enter just returns to the list.
                self.focus = SourceFocus::List;
            }
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::Tab | KeyCode::BackTab => self.focus = SourceFocus::List,
            _ => (),
        }
        // While typing, every key belongs to the text field, so nothing falls
        // through to global bindings such as `q`.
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
                let Some(index) = row_at(
                    self.rows_area,
                    self.table.offset(),
                    self.visible.len(),
                    mouse.column,
                    mouse.row,
                ) else {
                    return Outcome::Ignored;
                };
                self.focus = SourceFocus::List;
                if self.last_clicked == Some(index) && self.table.selected() == Some(index) {
                    self.last_clicked = None;
                    return self.activate();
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
        match self.focus {
            SourceFocus::List => {
                let mut hints = vec![
                    ("↑↓", "move"),
                    ("Enter", "open/select"),
                    ("Bksp", "up"),
                    ("/", "path/filter"),
                    (".", "hidden"),
                ];
                if self.purpose != BrowseFor::Image {
                    hints.push(("Esc", "cancel"));
                }
                hints
            }
            SourceFocus::Input => vec![("Enter", "apply"), ("Esc", "cancel"), ("↑↓", "move")],
        }
    }

    /// Draw the file browser into `area`.
    pub fn render(&mut self, frame: &mut Frame, area: Rect) {
        let block = Block::bordered().title(self.purpose.title());
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let [dir_area, table_area, status_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(inner);

        let label = "Directory: ";
        let dir = ellipsize_start(
            &self.cwd.to_string_lossy(),
            (dir_area.width as usize).saturating_sub(label.len()),
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(label, Style::new().fg(Color::DarkGray)),
                Span::raw(dir),
            ])),
            dir_area,
        );

        let name_width =
            (table_area.width as usize).saturating_sub((SIZE_WIDTH + TYPE_WIDTH + 2) as usize);
        let rows = self.visible.iter().map(|&i| {
            let entry = &self.entries[i];
            let (name, style) = match entry.kind {
                EntryKind::Parent | EntryKind::Dir => (
                    format!(
                        "{}/",
                        ellipsize_end(&entry.name, name_width.saturating_sub(1))
                    ),
                    Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD),
                ),
                EntryKind::Image => (
                    ellipsize_end(&entry.name, name_width),
                    Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
                ),
                EntryKind::Other => (ellipsize_end(&entry.name, name_width), Style::new()),
            };
            let size = entry.size.map(format_size).unwrap_or_default();
            Row::new([
                Cell::from(name),
                Cell::from(Line::from(size).right_aligned()),
                Cell::from(entry.type_label(self.purpose)),
            ])
            .style(style)
        });

        let table = Table::new(
            rows,
            [
                Constraint::Fill(1),
                Constraint::Length(SIZE_WIDTH),
                Constraint::Length(TYPE_WIDTH),
            ],
        )
        .header(Row::new(["Name", "      Size", "Type"]).style(Style::new().fg(Color::DarkGray)))
        .row_highlight_style(selection_style(self.focus == SourceFocus::List));

        frame.render_stateful_widget(table, table_area, &mut self.table);
        self.rows_area = Rect {
            y: table_area.y.saturating_add(1),
            height: table_area.height.saturating_sub(1),
            ..table_area
        };

        if self.visible.is_empty() && self.rows_area.height > 0 {
            let text = if self.input.is_empty() {
                "This directory is empty."
            } else {
                "Nothing here matches the filter."
            };
            frame.render_widget(
                Paragraph::new(text).style(Style::new().fg(Color::DarkGray)),
                Rect {
                    height: 1,
                    ..self.rows_area
                },
            );
        }

        self.render_status(frame, status_area);
    }

    /// Draw the bottom line: the text field while typing, otherwise the last
    /// error, the active filter, or an item count.
    fn render_status(&self, frame: &mut Frame, area: Rect) {
        let line = if self.is_typing() {
            let label = if self.input_is_path() {
                "Go to: "
            } else {
                "Filter: "
            };
            let shown = ellipsize_start(
                &self.input,
                (area.width as usize).saturating_sub(label.len() + 1),
            );
            let cursor_x = area.x + (label.len() + text_width(&shown)) as u16;
            if cursor_x < area.right() {
                frame.set_cursor_position((cursor_x, area.y));
            }
            Line::from(vec![
                Span::styled(label, Style::new().add_modifier(Modifier::BOLD)),
                Span::raw(shown),
            ])
        } else if let Some(message) = &self.message {
            Line::styled(message.clone(), Style::new().fg(Color::Red))
        } else if !self.input.is_empty() {
            Line::from(vec![
                Span::styled("Filter: ", Style::new().add_modifier(Modifier::BOLD)),
                Span::raw(self.input.clone()),
                Span::styled("  (Esc clears)", Style::new().fg(Color::DarkGray)),
            ])
        } else {
            let files = self
                .entries
                .iter()
                .filter(|e| e.kind != EntryKind::Parent)
                .count();
            Line::styled(
                format!(
                    "{files} item{}. {}",
                    if files == 1 { "" } else { "s" },
                    self.purpose.highlight_note()
                ),
                Style::new().fg(Color::DarkGray),
            )
        };
        frame.render_widget(Paragraph::new(line), area);
    }
}
