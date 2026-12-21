//! The Image section: a file browser for picking the image to burn. The same
//! browser, in a different mode, picks a checksum file.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};

use super::{
    chrome::{
        Hints, ellipsize_end, ellipsize_start, fit, format_size, render_left_right, render_rule,
        scroll_offset, split_rows, split_rows_from_bottom, step_selection, text_width,
    },
    state::{Outcome, SourceImage},
    theme,
};
use crate::{codec::compression::CompressionFormat, tui::hashing::HashFromFile};

/// File extensions (lowercase) treated as uncompressed disk images.
const IMAGE_EXTENSIONS: &[&str] = &["iso", "img", "raw", "bin", "dd", "wic", "usb"];

/// Parts of file names (lowercase) that conventionally mark a list of hashes.
const HASH_FILE_MARKERS: &[&str] = &["md5", "sha1", "sha224", "sha256", "sha384", "sha512"];

/// Widths of the size and type columns; the name takes what is left.
const SIZE_WIDTH: usize = 9;
const TYPE_WIDTH: usize = 10;

/// Rows moved per mouse wheel notch and per PageUp/PageDown press.
const SCROLL_STEP: isize = 3;
const PAGE_STEP: isize = 10;

/// Shown at the right of the path box while not typing.
const INPUT_HINT: &str = "/ to filter or type a path";

/// What the browser is being used to pick. Decides which files are
/// highlighted and how the browser describes itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseFor {
    /// The disk image to burn.
    Image,
    /// A file listing the image's expected hash.
    HashFile,
}

/// What kind of thing a browser row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// The `..` row leading to the parent directory.
    Parent,
    /// A directory that can be opened.
    Dir,
    /// A file of the kind being looked for: a disk image (possibly
    /// compressed) or, when picking a checksum file, a hash file.
    Wanted,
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
    /// Text for the type column.
    fn type_label(&self) -> String {
        match self.kind {
            EntryKind::Parent | EntryKind::Dir => "folder".into(),
            _ if looks_like_image(&self.name) => image_type_label(&self.name),
            _ if looks_like_hash_file(&self.name) => "hash file".into(),
            _ => String::new(),
        }
    }
}

/// Which part of the browser receives key presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFocus {
    /// The list of files.
    List,
    /// The path/filter text field.
    Input,
}

/// State of the file browser.
#[derive(Debug)]
pub struct SourceScreen {
    purpose: BrowseFor,
    cwd: PathBuf,
    /// Everything in `cwd`, directories first.
    entries: Vec<Entry>,
    /// Indices into `entries` that pass the current filter.
    visible: Vec<usize>,
    /// The highlighted row, as an index into `visible`.
    selected: Option<usize>,
    /// The first row drawn, as an index into `visible`.
    offset: usize,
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
    /// The checksum file found for a file, remembered so the directory is
    /// not searched again on every draw.
    hash_lookup: Option<(PathBuf, Option<HashFromFile>)>,
    /// Where the list rows and the path box were last drawn, for mouse
    /// hit-testing.
    rows_area: Rect,
    input_area: Rect,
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

/// Whether a file name looks like a list of hashes, such as `SHA256SUMS` or
/// `image.iso.sha256`.
pub fn looks_like_hash_file(name: &str) -> bool {
    let name = name.to_lowercase();
    HASH_FILE_MARKERS.iter().any(|m| name.contains(m))
}

/// Short description of an image by its extension: `ISO image` for the
/// uncompressed kinds, `xz image` for compressed ones.
pub fn image_type_label(name: &str) -> String {
    let ext = Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_lowercase)
        .unwrap_or_default();
    if ext.is_empty() {
        "image".into()
    } else if CompressionFormat::detect_from_extension(&ext).is_identity() {
        format!("{} image", ext.to_uppercase())
    } else {
        format!("{ext} image")
    }
}

/// The shortest description of an image: its extension, in capitals for the
/// uncompressed kinds (`ISO`) and as is for compressed ones (`xz`).
pub fn image_kind_short(name: &str) -> String {
    image_type_label(name).trim_end_matches(" image").to_owned()
}

/// Read `dir` into browser rows: `..` first, then directories, then files,
/// each group sorted case-insensitively.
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
        let wanted = match purpose {
            BrowseFor::Image => looks_like_image(&name),
            BrowseFor::HashFile => looks_like_hash_file(&name),
        };
        let kind = if is_dir {
            EntryKind::Dir
        } else if wanted {
            EntryKind::Wanted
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
    /// Open the browser in `dir`, for picking the image.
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
            selected: None,
            offset: 0,
            focus: SourceFocus::List,
            input: String::new(),
            show_hidden: false,
            message: None,
            last_clicked: None,
            hash_lookup: None,
            rows_area: Rect::default(),
            input_area: Rect::default(),
        };
        if !screen.open_dir(&dir) {
            let message = screen.message.take();
            screen.open_dir(Path::new("/"));
            screen.message = screen.message.take().or(message);
        }
        screen
    }

    /// The directory currently listed.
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
        let index = *self.visible.get(self.selected?)?;
        self.entries.get(index)
    }

    /// Which part of the browser has the keyboard focus.
    #[cfg(test)]
    pub fn focus(&self) -> SourceFocus {
        self.focus
    }

    /// Whether key presses currently go into the path/filter field.
    pub fn is_typing(&self) -> bool {
        self.focus == SourceFocus::Input
    }

    /// Title of the panel the browser is shown in.
    pub fn title(&self) -> &'static str {
        match self.purpose {
            BrowseFor::Image => "Image",
            BrowseFor::HashFile => "Checksum file",
        }
    }

    /// Note shown next to the title: how many things are listed.
    pub fn note(&self) -> String {
        let count = self
            .visible_kinds()
            .filter(|k| *k != EntryKind::Parent)
            .count();
        let noun = if count == 1 { "item" } else { "items" };
        if self.input.is_empty() || self.input_is_path() {
            format!("{count} {noun}")
        } else {
            format!("{count} {noun} match")
        }
    }

    fn visible_kinds(&self) -> impl Iterator<Item = EntryKind> + '_ {
        self.visible.iter().map(|&i| self.entries[i].kind)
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
            self.selected = Some(pos);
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
        self.offset = 0;
        self.selected = (!self.visible.is_empty()).then_some(0);
    }

    fn move_by(&mut self, delta: isize) {
        self.selected = step_selection(self.selected, self.visible.len(), delta);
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
            EntryKind::Wanted | EntryKind::Other => self.choose(&self.cwd.join(&entry.name)),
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
                let position = (mouse.column, mouse.row).into();
                if self.input_area.contains(position) {
                    self.last_clicked = None;
                    self.focus = SourceFocus::Input;
                    return Outcome::Consumed;
                }
                if !self.rows_area.contains(position) {
                    return Outcome::Ignored;
                }
                let index = self.offset + (mouse.row - self.rows_area.y) as usize;
                if index >= self.visible.len() {
                    return Outcome::Ignored;
                }
                self.focus = SourceFocus::List;
                if self.last_clicked == Some(index) && self.selected == Some(index) {
                    self.last_clicked = None;
                    return self.activate();
                }
                self.selected = Some(index);
                self.last_clicked = Some(index);
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    /// Key bindings that currently do something, for the bottom bar.
    pub fn key_hints(&self) -> Hints {
        match self.focus {
            SourceFocus::List => {
                let mut hints = vec![
                    ("↑↓", "move"),
                    ("Enter", "open/select"),
                    ("Bksp", "up"),
                    ("/", "filter/path"),
                    (".", "hidden"),
                ];
                if self.purpose != BrowseFor::Image {
                    hints.insert(2, ("Esc", "cancel"));
                }
                hints
            }
            SourceFocus::Input => vec![("Enter", "apply"), ("Esc", "cancel"), ("↑↓", "move")],
        }
    }

    /// Draw the browser into the content area of its panel. `focused` says
    /// whether the browser has the keyboard focus.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        let [path_area, rest] = split_rows(area, 3);
        let status_height = match self.purpose {
            BrowseFor::Image => 3,
            BrowseFor::HashFile => 2,
        };
        let [list_area, status_area] = split_rows_from_bottom(rest, status_height);

        self.render_path_box(frame, path_area, focused);
        self.render_list(frame, list_area, focused);

        let [rule, status] = split_rows(status_area, 1);
        render_rule(frame, rule);
        frame.render_widget(Paragraph::new(self.status_lines(status.width)), status);
    }

    /// Draw the box holding the current directory, or the text being typed.
    fn render_path_box(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        let typing = self.is_typing();
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::border(typing && focused));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.input_area = area;
        let inner = Rect {
            x: inner.x.saturating_add(1),
            width: inner.width.saturating_sub(2),
            ..inner
        };

        if typing || !self.input.is_empty() {
            let label = if self.input_is_path() {
                "Go to: "
            } else {
                "Filter: "
            };
            let room = (inner.width as usize).saturating_sub(label.len() + 1);
            let shown = ellipsize_start(&self.input, room);
            if typing && focused {
                let cursor_x = inner.x + (label.len() + text_width(&shown)) as u16;
                if cursor_x < inner.right() {
                    frame.set_cursor_position((cursor_x, inner.y));
                }
            }
            let hint = if typing { "" } else { "Esc clears" };
            render_left_right(
                frame,
                inner,
                Line::from(vec![Span::styled(label, theme::bold()), Span::raw(shown)]),
                Line::styled(hint, theme::dim()),
            );
        } else {
            let room = (inner.width as usize).saturating_sub(INPUT_HINT.len() + 2);
            render_left_right(
                frame,
                inner,
                Line::raw(ellipsize_start(&self.cwd.to_string_lossy(), room)),
                Line::styled(INPUT_HINT, theme::dim()),
            );
        }
    }

    /// Draw the visible rows of the file list.
    fn render_list(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        self.rows_area = area;
        let height = area.height as usize;
        self.offset = scroll_offset(self.offset, self.selected, height, self.visible.len());

        if self.visible.is_empty() {
            let text = if self.input.is_empty() {
                "This folder is empty."
            } else {
                "Nothing here matches the filter."
            };
            frame.render_widget(Paragraph::new(text).style(theme::dim()), area);
            return;
        }

        let list_focused = focused && self.focus == SourceFocus::List;
        // One cell for the selection bar, then the three columns.
        let name_width = (area.width as usize).saturating_sub(1 + SIZE_WIDTH + TYPE_WIDTH + 2);
        let lines: Vec<Line> = self
            .visible
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(height)
            .map(|(row, &i)| {
                let entry = &self.entries[i];
                let (name, style) = match entry.kind {
                    EntryKind::Parent | EntryKind::Dir => {
                        (format!("{}/", entry.name), theme::folder())
                    }
                    EntryKind::Wanted => (entry.name.clone(), theme::wanted_file()),
                    EntryKind::Other => (entry.name.clone(), theme::dim()),
                };
                let size = entry.size.map(format_size).unwrap_or_default();
                let text = format!(
                    "{} {size:>size_width$} {}",
                    fit(&name, name_width),
                    fit(&entry.type_label(), TYPE_WIDTH),
                    size_width = SIZE_WIDTH,
                );
                if self.selected == Some(row) {
                    Line::from(vec![
                        Span::styled("▌", theme::accent()),
                        Span::styled(text, theme::selection(list_focused)),
                    ])
                } else {
                    Line::from(vec![Span::raw(" "), Span::styled(text, style)])
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), area);
    }

    /// The checksum file that lists `path`, looked up once per path.
    fn hash_for(&mut self, path: &Path) -> Option<&HashFromFile> {
        if self.hash_lookup.as_ref().map(|(p, _)| p.as_path()) != Some(path) {
            self.hash_lookup = Some((path.to_owned(), HashFromFile::discover(path)));
        }
        self.hash_lookup
            .as_ref()
            .and_then(|(_, found)| found.as_ref())
    }

    /// What is known about the highlighted row, for the bottom of the panel.
    fn status_lines(&mut self, width: u16) -> Vec<Line<'static>> {
        let width = width as usize;
        if let Some(message) = &self.message {
            return vec![Line::styled(
                format!("! {}", ellipsize_end(message, width.saturating_sub(2))),
                theme::danger(),
            )];
        }
        let Some(entry) = self.selected_entry().cloned() else {
            return Vec::new();
        };
        let size = entry.size.map(format_size).unwrap_or_default();

        let first = match (entry.kind, self.purpose) {
            (EntryKind::Parent, _) => Line::styled("Parent folder · Enter to open", theme::dim()),
            (EntryKind::Dir, _) => Line::styled("Folder · Enter to open", theme::dim()),
            (EntryKind::Wanted, BrowseFor::HashFile) => Line::styled(
                format!("✓ Looks like a checksum file, {size}"),
                theme::success(),
            ),
            (EntryKind::Other, BrowseFor::HashFile) => Line::styled(
                format!("○ Not named like a checksum file, {size} · can still be tried"),
                theme::dim(),
            ),
            (EntryKind::Wanted, BrowseFor::Image) => {
                let compression =
                    CompressionFormat::detect_from_path(&entry.name).filter(|cf| !cf.is_identity());
                let text = match compression {
                    Some(cf) => format!("✓ Disk image compressed with {cf}, {size}"),
                    None => format!(
                        "✓ {}, {size}, not compressed",
                        image_type_label(&entry.name)
                    ),
                };
                Line::styled(text, theme::success())
            }
            (EntryKind::Other, BrowseFor::Image) => Line::styled(
                format!("○ Not recognised as a disk image, {size} · can still be used"),
                theme::dim(),
            ),
        };
        let mut lines = vec![first];

        let is_file = matches!(entry.kind, EntryKind::Wanted | EntryKind::Other);
        if self.purpose == BrowseFor::Image && is_file {
            let path = self.cwd.join(&entry.name);
            lines.push(match self.hash_for(&path) {
                Some(found) => {
                    let alg = match found.algs.as_slice() {
                        [alg] => alg.to_string(),
                        _ => "Checksum".into(),
                    };
                    Line::styled(
                        format!(
                            "✓ {alg} found in {}, verified before writing",
                            found.file_name
                        ),
                        theme::success(),
                    )
                }
                None => Line::styled("○ No checksum file found next to it", theme::dim()),
            });
        }

        lines
            .into_iter()
            .map(|line| {
                let style = line.style;
                let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                Line::styled(ellipsize_end(&text, width), style)
            })
            .collect()
    }
}
