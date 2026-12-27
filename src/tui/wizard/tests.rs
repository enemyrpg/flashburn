//! Navigation and rendering tests for the wizard, driven through ratatui's
//! [`TestBackend`].

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    style::{Color, Modifier},
};
use sha2::Digest as _;

use super::{
    LoopExit, WizardBackend, WizardEvent,
    chrome::text_width,
    confirm::{CONFIRM_TITLE, ConfirmFocus},
    escalate::{PASSWORD_TITLE, Phase, WRONG_PASSWORD},
    progress::{ProgressInfo, ProgressOutcome},
    run_loop,
    settings::{Field, HashPlan, short_hash},
    source::{EntryKind, SourceFocus, image_type_label, looks_like_hash_file, looks_like_image},
    state::{Command, HashStatus, HashUpdate, MIN_SIZE, Section, Verification, WizardState},
    target::ERASE_WARNING,
    theme,
};
use crate::{
    codec::{compression::CompressionFormat, hash::HashAlg},
    facade::{WVState, askpass::Password, workflow::hash::HashWorkflow},
    herder_api::write_verify::WVEvent,
    tui::{cli::UseSudo, targets::tests::fake_disk},
    util::device::{Removable, Type, WriteTarget},
};

/// A roomy terminal, where the sidebar is shown in full.
const WIDTH: u16 = 100;
const HEIGHT: u16 = 30;

/// A scratch directory that is deleted when dropped.
struct TempDir(PathBuf);

impl TempDir {
    /// Create a directory holding a typical mix of entries:
    ///
    /// ```text
    /// Zeta/            (directory, sorts after `alpha` only by case)
    /// alpha/inner.img
    /// .hidden.iso
    /// debian.iso       (3 bytes: "iso")
    /// notes.txt
    /// raspios.img.xz   (2 bytes: "xz")
    /// ```
    fn populated() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "flashburn-wizard-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(dir.join("alpha")).unwrap();
        fs::create_dir_all(dir.join("Zeta")).unwrap();
        fs::write(dir.join("alpha/inner.img"), b"inner").unwrap();
        fs::write(dir.join(".hidden.iso"), b"").unwrap();
        fs::write(dir.join("debian.iso"), b"iso").unwrap();
        fs::write(dir.join("notes.txt"), b"hello").unwrap();
        fs::write(dir.join("raspios.img.xz"), b"xz").unwrap();
        // The browser canonicalizes paths, so compare against the same form.
        Self(fs::canonicalize(dir).unwrap())
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ch(c: char) -> Event {
    key(KeyCode::Char(c))
}

fn ctrl(c: char) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn click(column: u16, row: u16) -> Event {
    mouse(MouseEventKind::Down(MouseButton::Left), column, row)
}

fn type_text(state: &mut WizardState, text: &str) {
    for c in text.chars() {
        state.handle_event(ch(c));
    }
}

fn press(state: &mut WizardState, codes: &[KeyCode]) {
    for code in codes {
        state.handle_event(key(*code));
    }
}

/// Draw the wizard once at the given size and return the terminal.
fn draw_terminal(state: &mut WizardState, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    terminal
}

/// The screen as lines of text, without styling.
fn screen_lines(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            let mut line = String::new();
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                line.push_str(symbol);
                // A double-width character also owns the cell after it.
                x += text_width(symbol).max(1) as u16;
            }
            line.trim_end().to_owned()
        })
        .collect()
}

fn draw_at(state: &mut WizardState, width: u16, height: u16) -> Vec<String> {
    screen_lines(&draw_terminal(state, width, height))
}

fn screen_text(state: &mut WizardState) -> String {
    draw_at(state, WIDTH, HEIGHT).join("\n")
}

/// Where `needle` starts on the roomy screen, as `(column, row)`.
fn find(state: &mut WizardState, needle: &str) -> (u16, u16) {
    let lines = draw_at(state, WIDTH, HEIGHT);
    for (y, line) in lines.iter().enumerate() {
        if let Some(byte) = line.find(needle) {
            return (text_width(&line[..byte]) as u16, y as u16);
        }
    }
    panic!("{needle:?} is not on screen:\n{}", lines.join("\n"));
}

/// Click one cell into `needle`.
fn click_on(state: &mut WizardState, needle: &str) {
    let (x, y) = find(state, needle);
    state.handle_event(click(x + 1, y));
}

fn names(state: &WizardState) -> Vec<String> {
    state
        .source
        .visible_entries()
        .map(|e| e.name.clone())
        .collect()
}

fn disks() -> Vec<WriteTarget> {
    vec![
        fake_disk("nvme0n1", "Internal SSD", 512, Removable::No),
        fake_disk("sdb", "Cruzer Blade", 16, Removable::Yes),
        fake_disk("sdc", "DataTraveler", 32, Removable::Yes),
    ]
}

/// A wizard in the Drive section with `image` picked and disks loaded.
fn on_drive(dir: &TempDir, image: &str) -> WizardState {
    let mut state = WizardState::with_source(&dir.path().join(image)).unwrap();
    state.set_disks(disks());
    assert_eq!(state.section(), Section::Drive);
    state
}

/// A wizard in the Options section for `image`, with `/dev/sdb` chosen.
fn on_options(dir: &TempDir, image: &str) -> WizardState {
    let mut state = on_drive(dir, image);
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.section(), Section::Options);
    assert_eq!(state.chosen_target.as_ref().unwrap().name, "sdb");
    state
}

/// A wizard with `debian.iso`, `/dev/sdb` and verification skipped: ready to
/// burn.
fn ready(dir: &TempDir) -> WizardState {
    let mut state = on_options(dir, "debian.iso");
    // No hash file: Enter opens the Checksum field, Enter on it empty skips.
    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]);
    assert_eq!(state.settings.hash_plan(), HashPlan::Skip);
    assert_eq!(state.burn_blocker(), None);
    state
}

/// A wizard with the confirmation pop-up open.
fn confirming(dir: &TempDir) -> WizardState {
    let mut state = ready(dir);
    state.handle_event(ch('b'));
    assert!(state.confirm_is_open());
    state
}

/// Move the focus to `field` in the Options section.
fn focus_field(state: &mut WizardState, field: Field) {
    press(state, &[KeyCode::Up; 6]);
    for _ in 0..6 {
        if state.settings.focus() == field {
            return;
        }
        state.handle_event(key(KeyCode::Down));
    }
    panic!("{field:?} is not on the form");
}

fn sha256(data: &[u8]) -> Vec<u8> {
    sha2::Sha256::digest(data).to_vec()
}

fn hex(bytes: &[u8]) -> String {
    base16::encode_lower(bytes)
}

/// Write a `SHA256SUMS` listing `image` (whose contents are `data`) next to
/// it, the way distributions publish them.
fn write_sums_file(dir: &TempDir, file_name: &str, image: &str, data: &[u8]) {
    fs::write(
        dir.path().join(file_name),
        format!(
            "{}  some-other.iso\n{}  {image}\n",
            hex(&sha256(b"other")),
            hex(&sha256(data))
        ),
    )
    .unwrap();
}

/// A [`WizardBackend`] whose answers are scripted by the test.
#[derive(Default)]
struct FakeBackend {
    disks: Option<Vec<WriteTarget>>,
    /// Updates handed out, one per poll, while a hash is running.
    hash_updates: VecDeque<HashUpdate>,
    hash_running: bool,
    started: Vec<HashWorkflow>,
    cancelled: usize,
}

impl WizardBackend for FakeBackend {
    fn poll_disks(&mut self) -> Option<Vec<WriteTarget>> {
        self.disks.clone()
    }

    fn start_hash(&mut self, workflow: HashWorkflow) {
        self.started.push(workflow);
        self.hash_running = true;
    }

    fn poll_hash(&mut self) -> Option<HashUpdate> {
        if !self.hash_running {
            return None;
        }
        let update = self.hash_updates.pop_front()?;
        if matches!(update, HashUpdate::Finished(_)) {
            self.hash_running = false;
        }
        Some(update)
    }

    fn cancel_hash(&mut self) {
        self.cancelled += 1;
        self.hash_running = false;
    }
}

// ----------------------------------------------------------------- Image ---

#[test]
fn file_kind_detection() {
    for name in ["a.iso", "A.ISO", "b.img", "c.img.xz", "d.raw.zst", "e.gz"] {
        assert!(looks_like_image(name), "{name}");
    }
    for name in ["notes.txt", "Makefile", ".bashrc", "archive.zip"] {
        assert!(!looks_like_image(name), "{name}");
    }
    for name in ["SHA256SUMS", "sha256sum.txt", "image.iso.sha512", "MD5SUMS"] {
        assert!(looks_like_hash_file(name), "{name}");
    }
    for name in ["image.iso", "notes.txt"] {
        assert!(!looks_like_hash_file(name), "{name}");
    }
    assert_eq!(image_type_label("debian.iso"), "ISO image");
    assert_eq!(image_type_label("pi.img.xz"), "xz image");
    assert_eq!(image_type_label("disk.IMG"), "IMG image");
}

#[test]
fn image_section_lists_folders_first_and_hides_dotfiles() {
    let dir = TempDir::populated();
    let state = WizardState::new(dir.path().to_owned());

    assert_eq!(state.section(), Section::Image);
    assert_eq!(state.source.cwd(), dir.path());
    assert_eq!(
        names(&state),
        [
            "..",
            "alpha",
            "Zeta",
            "debian.iso",
            "notes.txt",
            "raspios.img.xz"
        ]
    );
    let kinds: Vec<EntryKind> = state.source.visible_entries().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [
            EntryKind::Parent,
            EntryKind::Dir,
            EntryKind::Dir,
            EntryKind::Wanted,
            EntryKind::Other,
            EntryKind::Wanted
        ]
    );
}

#[test]
fn first_screen_shows_bars_sidebar_and_the_file_list() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = WizardState::new(dir.path().to_owned());
    state.source.select_by_name(Some("debian.iso".as_ref()));
    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let lines = screen_lines(&terminal);
    let text = lines.join("\n");

    // Top bar and its rule.
    assert!(lines[0].starts_with(&format!(" flashburn {}", env!("CARGO_PKG_VERSION"))));
    assert!(lines[0].ends_with("? help   q quit"), "{}", lines[0]);
    assert!(lines[1].chars().all(|c| c == '─'), "{}", lines[1]);

    // Sidebar: three cards, nothing chosen, Image active, Burn disabled.
    for needle in [
        "╭ 1  IMAGE ",
        "● ╮",
        "Choose an image",
        "╭ 2  DRIVE ",
        "Not selected",
        "Looking for drives…",
        "╭ 3  OPTIONS ",
        "Defaults",
        "Burn",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }
    assert_eq!(text.matches("○ ╮").count(), 2, "{text}");

    // Main panel: title, note, path box with its hint, the list.
    assert!(
        text.contains("│ Image") && text.contains("6 items │"),
        "{text}"
    );
    assert!(text.contains("/ to filter or type a path"), "{text}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains(" alpha/") && l.contains("folder"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("▌debian.iso") && l.contains("3 B ISO image"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("raspios.img.xz") && l.contains("2 B xz image"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("SHA256SUMS") && l.contains("hash file"))
    );

    // What is known about the highlighted file, and nothing more.
    assert!(text.contains("✓ ISO image, 3 B, not compressed"), "{text}");
    assert!(
        text.contains("✓ SHA-256 found in SHA256SUMS, verified before writing"),
        "{text}"
    );
    assert!(!text.to_lowercase().contains("bootable"), "{text}");

    // Bottom bar.
    let bottom = lines.last().unwrap();
    assert!(
        bottom.contains("Enter open/select") && bottom.contains("b burn"),
        "{bottom}"
    );

    // Folders are blue, images green, other files dim, in terminal colours.
    let buffer = terminal.backend().buffer();
    let cell_of = |needle: &str| {
        let y = lines.iter().position(|l| l.contains(needle)).unwrap();
        let x = text_width(&lines[y][..lines[y].find(needle).unwrap()]);
        &buffer[(x as u16, y as u16)]
    };
    assert_eq!(cell_of("alpha/").fg, Color::Blue);
    assert_eq!(cell_of("raspios.img.xz").fg, Color::Green);
    assert!(cell_of("notes.txt").modifier.contains(Modifier::DIM));
    assert_eq!(cell_of("notes.txt").fg, Color::Reset);
    // The selected row is solid and carries the accent bar.
    assert!(cell_of("debian.iso").modifier.contains(Modifier::REVERSED));
    assert_eq!(cell_of("▌debian.iso").fg, Color::Yellow);
}

#[test]
fn status_lines_describe_other_kinds_of_rows() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    assert!(screen_text(&mut state).contains("Parent folder · Enter to open"));
    state.source.select_by_name(Some("alpha".as_ref()));
    assert!(screen_text(&mut state).contains("Folder · Enter to open"));
    state.source.select_by_name(Some("raspios.img.xz".as_ref()));
    let text = screen_text(&mut state);
    assert!(
        text.contains("✓ Disk image compressed with xz/LZMA, 2 B"),
        "{text}"
    );
    assert!(
        text.contains("○ No checksum file found next to it"),
        "{text}"
    );
    state.source.select_by_name(Some("notes.txt".as_ref()));
    let text = screen_text(&mut state);
    assert!(
        text.contains("○ Not recognised as a disk image, 5 B · can still be used"),
        "{text}"
    );
}

#[test]
fn enter_opens_a_folder_and_backspace_returns_to_it() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    press(&mut state, &[KeyCode::Down, KeyCode::Enter]);
    assert_eq!(state.source.cwd(), dir.path().join("alpha"));
    assert_eq!(names(&state), ["..", "inner.img"]);

    state.handle_event(key(KeyCode::Backspace));
    assert_eq!(state.source.cwd(), dir.path());
    // The folder we came out of is highlighted again.
    assert_eq!(state.source.selected_entry().unwrap().name, "alpha");

    // Esc goes up too, and so does Enter on the `..` row.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.source.cwd(), dir.path().parent().unwrap());
    assert_eq!(state.section(), Section::Image);
}

#[test]
fn choosing_an_image_fills_its_card_and_moves_to_drive() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = WizardState::new(dir.path().to_owned());

    press(
        &mut state,
        &[
            KeyCode::Char('j'),
            KeyCode::Char('j'),
            KeyCode::Char('j'),
            KeyCode::Char('j'),
            KeyCode::Char('k'),
        ],
    );
    assert_eq!(state.source.selected_entry().unwrap().name, "debian.iso");
    state.handle_event(key(KeyCode::Enter));

    assert_eq!(state.section(), Section::Drive);
    let chosen = state.chosen_source.as_ref().unwrap();
    assert_eq!(chosen.path, dir.path().join("debian.iso"));
    assert_eq!(chosen.size.as_u64(), 3);

    let text = screen_text(&mut state);
    assert!(
        text.contains("╭ 1  IMAGE ") && text.contains("✓ ╮"),
        "{text}"
    );
    assert!(text.contains("│ debian.iso"), "{text}");
    assert!(text.contains("3 B · ISO · SHA-256"), "{text}");
    // The options were set up for the image straight away.
    assert!(text.contains("SHA-256 from SHA256SUMS"), "{text}");
}

#[test]
fn selection_is_clamped_to_the_list() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(key(KeyCode::Up));
    assert_eq!(state.source.selected_entry().unwrap().name, "..");
    press(&mut state, &[KeyCode::Down; 20]);
    assert_eq!(
        state.source.selected_entry().unwrap().name,
        "raspios.img.xz"
    );
    state.handle_event(key(KeyCode::Home));
    assert_eq!(state.source.selected_entry().unwrap().name, "..");
}

#[test]
fn slash_filters_the_list_as_you_type() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(ch('/'));
    assert_eq!(state.source.focus(), SourceFocus::Input);
    type_text(&mut state, "IMG");
    assert_eq!(names(&state), ["raspios.img.xz"]);
    let text = screen_text(&mut state);
    assert!(
        text.contains("Filter: IMG") && text.contains("1 item match"),
        "{text}"
    );
    // While typing, the top bar shows the keys that still work.
    assert!(text.contains("F1 help   Ctrl+C quit"), "{text}");

    // Enter keeps the filter and returns to the list.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.source.focus(), SourceFocus::List);
    assert_eq!(names(&state), ["raspios.img.xz"]);
    assert!(screen_text(&mut state).contains("Esc clears"));

    // Esc clears the filter before it goes up a folder.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.source.cwd(), dir.path());
    assert_eq!(names(&state).len(), 6);
}

#[test]
fn typed_path_opens_a_folder_or_selects_a_file() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(ch('/'));
    type_text(&mut state, "alpha/");
    assert!(screen_text(&mut state).contains("Go to: alpha/"));
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.source.cwd(), dir.path().join("alpha"));
    assert_eq!(state.source.focus(), SourceFocus::List);

    state.handle_event(ch('/'));
    type_text(&mut state, "../nope/x.iso");
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.section(), Section::Image);
    assert!(screen_text(&mut state).contains("! No such file or directory"));

    state.handle_event(key(KeyCode::Esc));
    state.handle_event(ch('/'));
    type_text(&mut state, &format!("{}/debian.iso", dir.path().display()));
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.section(), Section::Drive);
    assert_eq!(
        state.chosen_source.unwrap().path,
        dir.path().join("debian.iso")
    );
}

#[test]
fn while_typing_keys_are_text_but_ctrl_c_always_quits() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(ch('/'));
    type_text(&mut state, "qb1?");
    state.handle_event(key(KeyCode::Tab));
    assert!(!state.should_quit());
    assert!(!state.help_is_open());
    assert_eq!(state.section(), Section::Image);
    assert!(screen_text(&mut state).contains("Filter: qb1?"));

    state.handle_event(ctrl('c'));
    assert!(state.should_quit());
}

#[test]
fn dot_toggles_hidden_files() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(ch('.'));
    assert!(names(&state).contains(&".hidden.iso".to_owned()));
    state.handle_event(ch('.'));
    assert!(!names(&state).contains(&".hidden.iso".to_owned()));
}

#[test]
fn unreadable_start_folder_falls_back_to_root() {
    let mut state = WizardState::new(PathBuf::from("/definitely/not/a/real/dir"));
    assert_eq!(state.source.cwd(), Path::new("/"));
    assert!(screen_text(&mut state).contains("! Cannot open /definitely/not/a/real/dir"));
}

#[test]
fn image_list_mouse_selects_then_opens_and_wheel_scrolls() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    let (x, y) = find(&mut state, "debian.iso");
    state.handle_event(click(x, y));
    assert_eq!(state.source.selected_entry().unwrap().name, "debian.iso");
    assert_eq!(state.section(), Section::Image);

    state.handle_event(mouse(MouseEventKind::ScrollUp, x, y));
    assert_eq!(state.source.selected_entry().unwrap().name, "..");
    state.handle_event(mouse(MouseEventKind::ScrollDown, x, y));
    assert_eq!(state.source.selected_entry().unwrap().name, "debian.iso");

    // The row is selected again, but not by a click: one click is not
    // enough to open it. It takes two clicks on the row.
    state.handle_event(click(x, y));
    assert!(state.chosen_source.is_none());
    state.handle_event(click(x, y));
    assert_eq!(state.section(), Section::Drive);

    // A key press between two clicks starts the count over.
    let mut state = WizardState::new(dir.path().to_owned());
    state.handle_event(click(x, y));
    press(&mut state, &[KeyCode::Up, KeyCode::Down]);
    state.handle_event(click(x, y));
    assert!(state.chosen_source.is_none());

    // Clicking a folder twice opens it; clicking the path box starts typing.
    let mut state = WizardState::new(dir.path().to_owned());
    let (x, y) = find(&mut state, "alpha/");
    state.handle_event(click(x, y));
    state.handle_event(click(x, y));
    assert_eq!(state.source.cwd(), dir.path().join("alpha"));
    click_on(&mut state, "/ to filter or type a path");
    assert_eq!(state.source.focus(), SourceFocus::Input);
}

#[test]
fn image_list_mouse_respects_scroll_offset() {
    let dir = TempDir::populated();
    for i in 0..60 {
        fs::write(dir.path().join(format!("file{i:02}.img")), b"").unwrap();
    }
    let mut state = WizardState::new(dir.path().to_owned());

    press(&mut state, &[KeyCode::End]);
    // The list is now scrolled, so screen rows no longer equal list indices.
    let (x, y) = find(&mut state, "file55.img");
    state.handle_event(click(x, y));
    assert_eq!(state.source.selected_entry().unwrap().name, "file55.img");
    assert!(!screen_text(&mut state).contains("alpha/"));
}

// ----------------------------------------------------------------- Drive ---

#[test]
fn starting_with_an_image_opens_on_drive() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("raspios.img.xz")).unwrap();

    assert_eq!(state.section(), Section::Drive);
    let text = screen_text(&mut state);
    assert!(text.contains("│ raspios.img.xz"), "{text}");
    assert!(text.contains("2 B · xz"), "{text}");
    assert!(text.contains("Looking for drives…"), "{text}");

    // Going back shows the image highlighted in its folder.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.section(), Section::Image);
    assert_eq!(state.source.cwd(), dir.path());
    assert_eq!(
        state.source.selected_entry().unwrap().name,
        "raspios.img.xz"
    );

    assert!(WizardState::with_source(&dir.path().join("alpha")).is_err());
}

#[test]
fn drive_section_shows_a_card_per_removable_drive() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    let mut state = on_drive(&dir, "debian.iso");
    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let lines = screen_lines(&terminal);
    let text = lines.join("\n");

    assert!(
        text.contains("│ Drive") && text.contains("2 drives │"),
        "{text}"
    );
    // Model and size, path and kind, and how much the image takes.
    assert!(
        lines
            .iter()
            .any(|l| l.contains("> Cruzer Blade") && l.contains("17.2 GB │"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("/dev/sdb") && l.contains("removable │"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("DataTraveler") && l.contains("34.4 GB │"))
    );
    assert_eq!(text.matches("image uses <1%").count(), 2, "{text}");
    assert!(!text.contains("nvme0n1"), "{text}");
    assert!(
        text.contains("1 internal drive hidden · press a to show"),
        "{text}"
    );
    assert!(text.contains(&format!("! {ERASE_WARNING}")), "{text}");
    assert!(text.contains("2 drives available"), "{text}");

    // The usage bar is drawn in terminal blue.
    let buffer = terminal.backend().buffer();
    let y = lines.iter().position(|l| l.contains("image uses")).unwrap();
    let x = text_width(&lines[y][..lines[y].find('░').unwrap()]);
    assert!(
        buffer[(x as u16, y as u16)]
            .modifier
            .contains(Modifier::DIM)
    );

    state.handle_event(ch('a'));
    assert!(state.target.show_all());
    let text = screen_text(&mut state);
    assert!(
        text.contains("Internal SSD") && text.contains("549.8 GB"),
        "{text}"
    );
    assert!(
        text.contains("/dev/nvme0n1") && text.contains("internal │"),
        "{text}"
    );
    assert!(
        text.contains("Showing 1 internal drive too · press a to hide"),
        "{text}"
    );
    // The highlight stays on the same drive even though one appeared above.
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
}

#[test]
fn drive_usage_line_says_only_what_is_known() {
    let dir = TempDir::populated();

    // A compressed image: its size on the drive is not known in advance.
    let mut state = on_drive(&dir, "raspios.img.xz");
    let text = screen_text(&mut state);
    assert!(
        text.contains("compressed image · size on the drive not known yet"),
        "{text}"
    );

    // No image yet.
    let mut state = WizardState::new(dir.path().to_owned());
    state.set_disks(disks());
    state.handle_event(ch('2'));
    assert!(screen_text(&mut state).contains("choose an image to see how much it uses"));

    // A drive the image does not fit on.
    fs::write(dir.path().join("big.img"), vec![0u8; 4096]).unwrap();
    let mut state = WizardState::with_source(&dir.path().join("big.img")).unwrap();
    let mut tiny = fake_disk("sdz", "Tiny", 0, Removable::Yes);
    tiny.size = Some(bytesize::ByteSize::b(1000)).into();
    state.set_disks(vec![tiny, fake_disk("sdy", "Half", 0, Removable::Yes)]);
    let text = screen_text(&mut state);
    assert!(
        text.contains("! image does not fit: it needs 4.1 KB"),
        "{text}"
    );

    // 4096 of 8192 bytes.
    let mut half = fake_disk("sdy", "Half", 0, Removable::Yes);
    half.size = Some(bytesize::ByteSize::b(8192)).into();
    state.set_disks(vec![half]);
    assert!(screen_text(&mut state).contains("image uses 50%"));
}

#[test]
fn drive_empty_states() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    assert!(screen_text(&mut state).contains("Looking for drives…"));

    state.set_disks(vec![fake_disk("sda", "Internal", 256, Removable::No)]);
    let text = screen_text(&mut state);
    assert!(
        text.contains("No removable drives found. Plug one in"),
        "{text}"
    );
    assert!(text.contains("Plug in a removable drive"), "{text}");

    // Enter with nothing to choose must not move on.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.section(), Section::Drive);
    assert!(state.chosen_target.is_none());

    state.set_disks(vec![]);
    assert!(screen_text(&mut state).contains("No drives found. Plug one in"));
}

#[test]
fn drive_list_follows_hotplug_and_keeps_selection() {
    let dir = TempDir::populated();
    let mut state = on_drive(&dir, "debian.iso");

    state.handle_event(key(KeyCode::Down));
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");

    // A new stick sorts before the selected one.
    let mut plugged = disks();
    plugged.push(fake_disk("sda", "New Stick", 8, Removable::Yes));
    state.set_disks(plugged);
    assert_eq!(state.target.visible_disks().len(), 3);
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");
    assert!(screen_text(&mut state).contains("New Stick"));

    // The selected stick is pulled out; the highlight falls back to a
    // neighbour instead of disappearing.
    state.set_disks(vec![fake_disk("sdb", "Cruzer Blade", 16, Removable::Yes)]);
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
    assert!(!screen_text(&mut state).contains("DataTraveler"));
}

#[test]
fn pulling_out_the_chosen_drive_unchooses_it() {
    let dir = TempDir::populated();
    let mut state = confirming(&dir);

    // /dev/sdb is chosen and the confirmation is open; it disappears.
    state.set_disks(vec![fake_disk("sdc", "DataTraveler", 32, Removable::Yes)]);
    assert!(state.chosen_target.is_none());
    assert!(!state.confirm_is_open());
    assert_eq!(state.section(), Section::Drive);
    assert_eq!(state.notice(), Some("The chosen drive was removed."));
    let text = screen_text(&mut state);
    assert!(text.contains("! The chosen drive was removed."), "{text}");
    assert!(text.contains("Not selected"), "{text}");
    assert!(state.burn_blocker().is_some());
}

#[test]
fn choosing_a_drive_fills_its_card_and_moves_to_options() {
    let dir = TempDir::populated();
    let mut state = on_drive(&dir, "debian.iso");

    press(&mut state, &[KeyCode::Char('j'), KeyCode::Enter]);
    assert_eq!(state.section(), Section::Options);
    assert_eq!(state.chosen_target.as_ref().unwrap().name, "sdc");
    let text = screen_text(&mut state);
    assert!(text.contains("DataTraveler · /dev/sdc"), "{text}");
    assert!(text.contains("34.4 GB · removable"), "{text}");

    // Back in the Drive section the chosen drive is marked.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.section(), Section::Drive);
    assert!(screen_text(&mut state).contains("✓ chosen · removable"));
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.section(), Section::Image);
}

#[test]
fn drive_list_holds_whole_disks_only_plus_pinned_targets() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();

    let mut partition = fake_disk("sdb1", "Cruzer Blade", 16, Removable::Unknown);
    partition.target_type = Type::Partition;
    let mut all = disks();
    all.extend([
        partition,
        fake_disk("zram0", "", 8, Removable::No),
        fake_disk("loop0", "", 1, Removable::No),
    ]);
    state.set_disks(all);
    state.handle_event(ch('a'));

    let listed: Vec<&str> = state
        .target
        .visible_disks()
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(listed, ["nvme0n1", "sdb", "sdc"]);

    let file = WriteTarget::try_from(dir.path().join("notes.txt").as_path()).unwrap();
    state.target.set_pinned_targets(vec![file.clone()]);
    state.handle_event(ch('a'));
    assert_eq!(state.target.visible_disks().last(), Some(&file));
    assert_eq!(state.target.visible_disks().len(), 3);

    // A pinned file is not a disk, so a disk refresh does not un-choose it.
    press(&mut state, &[KeyCode::End, KeyCode::Enter]);
    assert_eq!(state.chosen_target.as_ref(), Some(&file));
    state.set_disks(vec![]);
    assert_eq!(state.chosen_target.as_ref(), Some(&file));
}

#[test]
fn drive_mouse_needs_two_clicks_and_can_toggle_internal_drives() {
    let dir = TempDir::populated();
    let mut state = on_drive(&dir, "debian.iso");

    // The first drive is highlighted without the user having done anything:
    // one click on it must not choose it.
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
    click_on(&mut state, "Cruzer Blade");
    assert_eq!(state.section(), Section::Drive);
    assert!(state.chosen_target.is_none());

    // A disk appearing between the clicks starts the count over, so a
    // second click cannot land on a card that has just moved.
    let (x, y) = find(&mut state, "Cruzer Blade");
    let mut plugged = disks();
    plugged.push(fake_disk("sda", "New Stick", 8, Removable::Yes));
    state.set_disks(plugged);
    state.handle_event(click(x, y));
    assert!(state.chosen_target.is_none());
    assert_eq!(state.target.selected_disk().unwrap().name, "sda");

    click_on(&mut state, "internal drive hidden");
    assert!(state.target.show_all());
    assert_eq!(state.target.selected_disk().unwrap().name, "sda");
    click_on(&mut state, "internal drive too");
    assert!(!state.target.show_all());

    let (x, y) = find(&mut state, "DataTraveler");
    state.handle_event(mouse(MouseEventKind::ScrollDown, x, y));
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
    state.handle_event(mouse(MouseEventKind::ScrollUp, x, y));
    assert_eq!(state.target.selected_disk().unwrap().name, "sda");

    // Any line of a card counts as the card.
    click_on(&mut state, "/dev/sdc");
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");
    assert!(state.chosen_target.is_none());
    click_on(&mut state, "DataTraveler");
    assert_eq!(state.section(), Section::Options);
    assert_eq!(state.chosen_target.unwrap().name, "sdc");
}

// --------------------------------------------------------------- Options ---

#[test]
fn options_use_the_hash_file_found_next_to_the_image() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_options(&dir, "debian.iso");

    let found = state.settings.hash_file().expect("hash file is discovered");
    assert_eq!(found.file_name, "SHA256SUMS");
    assert_eq!(found.expected_hash, sha256(b"iso"));
    // Nothing needs deciding, so the focus starts at the top of the form.
    assert_eq!(state.settings.focus(), Field::Compression);
    assert_eq!(state.burn_blocker(), None);

    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let lines = screen_lines(&terminal);
    let text = lines.join("\n");
    assert!(
        text.contains("│ Options") && text.contains("the defaults are fine"),
        "{text}"
    );
    let segments = lines.iter().find(|l| l.contains("> Compression")).unwrap();
    assert!(
        segments.contains("auto   none   gz   bz2   xz   lz4   zst"),
        "{segments}"
    );
    assert!(
        text.contains("auto goes by the file name: not compressed."),
        "{text}"
    );
    let checksum = format!("SHA-256 {}", short_hash(&sha256(b"iso")));
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Checksum ") && l.contains(&checksum)),
        "{text}"
    );
    assert!(
        text.contains("From SHA256SUMS next to the image. Enter to change or clear."),
        "{text}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Checksum file") && l.contains("SHA256SUMS"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Run as root") && l.contains("ask   always   never"))
    );
    // An uncompressed image has nothing to choose under "Hash is of".
    assert!(!text.contains("Hash is of"), "{text}");
    // Sidebar: everything decided, Options active.
    assert!(text.contains("SHA-256 from SHA256SUMS"), "{text}");
    assert_eq!(text.matches("✓ ╮").count(), 2, "{text}");

    // The chosen value of a segmented control is a solid accent block, the
    // others are dim; the checksum is green.
    let buffer = terminal.backend().buffer();
    let cell = |needle: &str, in_line: &str| {
        let y = lines.iter().position(|l| l.contains(in_line)).unwrap();
        let x = text_width(&lines[y][..lines[y].find(needle).unwrap()]);
        buffer[(x as u16, y as u16)].clone()
    };
    let auto = cell("auto ", "> Compression");
    assert!(auto.modifier.contains(Modifier::REVERSED) && auto.fg == Color::Yellow);
    let none = cell("none", "> Compression");
    assert!(none.modifier.contains(Modifier::DIM) && !none.modifier.contains(Modifier::REVERSED));
    assert_eq!(cell("SHA-256", "Checksum ").fg, Color::Green);
}

#[test]
fn options_find_a_per_image_hash_file_too() {
    let dir = TempDir::populated();
    fs::write(
        dir.path().join("debian.iso.sha256"),
        format!("{}  debian.iso\n", hex(&sha256(b"iso"))),
    )
    .unwrap();
    let state = on_options(&dir, "debian.iso");
    assert_eq!(
        state.settings.hash_file().unwrap().file_name,
        "debian.iso.sha256"
    );
}

#[test]
fn without_a_hash_file_the_checksum_must_be_decided_explicitly() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "debian.iso");

    assert!(state.settings.hash_file().is_none());
    assert_eq!(state.settings.focus(), Field::Hash);
    assert_eq!(state.settings.hash_plan(), HashPlan::Undecided);
    let text = screen_text(&mut state);
    assert!(
        text.contains("> Checksum") && text.contains("not set"),
        "{text}"
    );
    assert!(
        text.contains("No checksum file found. Press Enter to type one"),
        "{text}"
    );
    assert!(text.contains("Checksum: enter or skip"), "{text}");
    // The Options card is not ticked off yet.
    assert_eq!(text.matches("✓ ╮").count(), 2, "{text}");

    // Burn is refused, says why, and points back at the Checksum row.
    press(&mut state, &[KeyCode::Up, KeyCode::Tab]);
    assert!(state.burn_is_focused());
    state.handle_event(key(KeyCode::Enter));
    assert!(!state.confirm_is_open());
    assert!(!state.burn_is_focused());
    assert_eq!(state.section(), Section::Options);
    assert_eq!(state.settings.focus(), Field::Hash);
    let text = screen_text(&mut state);
    assert!(
        text.contains("! Enter the image's checksum in Options, or choose to skip it."),
        "{text}"
    );

    // Enter opens the field; Enter on it while empty is the explicit skip.
    state.handle_event(key(KeyCode::Enter));
    assert!(screen_text(&mut state).contains("Leave empty and press Enter to skip."));
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.hash_plan(), HashPlan::Skip);
    let text = screen_text(&mut state);
    assert!(text.contains("skipped"), "{text}");
    assert!(
        text.contains("The image will not be verified before writing."),
        "{text}"
    );
    assert!(text.contains("No verification"), "{text}");

    state.handle_event(ch('b'));
    assert!(state.confirm_is_open());
    assert_eq!(state.hash_status, Some(HashStatus::Skipped));
    assert!(
        state.take_commands().is_empty(),
        "nothing is hashed when skipping"
    );
    assert!(screen_text(&mut state).contains("! The image was not verified against a checksum."));
}

#[test]
fn typed_checksum_is_validated_before_it_is_accepted() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "debian.iso");

    state.handle_event(key(KeyCode::Enter));
    // Every printable key is text here, including the global ones.
    type_text(&mut state, "qb?");
    state.handle_event(key(KeyCode::Tab));
    assert!(!state.should_quit() && !state.help_is_open() && !state.confirm_is_open());
    assert_eq!(state.section(), Section::Options);
    let text = screen_text(&mut state);
    assert!(
        text.contains("not a hash algorithm, SRI-style hash"),
        "{text}"
    );
    assert!(text.contains("F1 help   Ctrl+C quit"), "{text}");

    // An invalid checksum cannot be accepted.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.hash_plan(), HashPlan::Undecided);
    assert!(screen_text(&mut state).contains("not a hash algorithm"));

    // A digest of the wrong length for the named algorithm says so.
    state.handle_event(key(KeyCode::Delete));
    type_text(&mut state, "sha256-abcd");
    assert!(screen_text(&mut state).contains("SHA-256 expected a digest of length 32"));

    // Esc abandons the edit and changes nothing.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.settings.hash_plan(), HashPlan::Undecided);
    assert!(screen_text(&mut state).contains("not set"));

    state.handle_event(key(KeyCode::Enter));
    type_text(&mut state, &hex(&sha256(b"iso")));
    assert!(screen_text(&mut state).contains("Looks good. Enter to use it."));
    state.handle_event(key(KeyCode::Enter));
    assert!(matches!(state.settings.hash_plan(), HashPlan::Check(c) if c.alg == HashAlg::Sha256));
    let text = screen_text(&mut state);
    assert!(
        text.contains("Typed in. Enter to change or clear."),
        "{text}"
    );
    assert!(text.contains("SHA-256 typed in"), "{text}");

    // Delete on the row forgets it; the question is open again. Backspace
    // does not: it means "back", here as everywhere.
    state.handle_event(key(KeyCode::Delete));
    assert_eq!(state.settings.hash_plan(), HashPlan::Undecided);
    state.handle_event(key(KeyCode::Enter));
    type_text(&mut state, &hex(&sha256(b"iso")));
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(key(KeyCode::Backspace));
    assert_eq!(state.section(), Section::Drive);
    assert!(matches!(state.settings.hash_plan(), HashPlan::Check(_)));
}

#[test]
fn compression_choice_controls_the_hash_of_row() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "raspios.img.xz");

    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Xz
    );
    let text = screen_text(&mut state);
    assert!(
        text.contains("auto goes by the file name: xz/LZMA."),
        "{text}"
    );
    assert!(
        text.contains("Hash is of") && text.contains("compressed file   decompressed contents"),
        "{text}"
    );

    focus_field(&mut state, Field::HashOf);
    state.handle_event(key(KeyCode::Right));
    assert!(screen_text(&mut state).contains("changed from the defaults"));
    assert!(screen_text(&mut state).contains("Customised"));

    // auto -> none: the image is treated as uncompressed, so the row goes.
    focus_field(&mut state, Field::Compression);
    state.handle_event(key(KeyCode::Right));
    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Identity
    );
    let text = screen_text(&mut state);
    assert!(
        text.contains("The image is written as it is, without decompressing."),
        "{text}"
    );
    assert!(!text.contains("Hash is of"), "{text}");

    // Left from "none" returns to auto; Left again wraps to the last format.
    state.handle_event(key(KeyCode::Left));
    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Xz
    );
    state.handle_event(key(KeyCode::Left));
    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Zst
    );
    assert!(screen_text(&mut state).contains("decompressed as zstd/ZStandard while writing."));
}

#[test]
fn root_choice_cycles_and_survives_a_change_of_image() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "debian.iso");

    focus_field(&mut state, Field::Root);
    assert_eq!(state.settings.root(), UseSudo::Ask);
    state.handle_event(ch(' '));
    assert_eq!(state.settings.root(), UseSudo::Always);
    state.handle_event(key(KeyCode::Right));
    assert_eq!(state.settings.root(), UseSudo::Never);
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.root(), UseSudo::Ask);
    state.handle_event(key(KeyCode::Left));
    assert_eq!(state.settings.root(), UseSudo::Never);

    // Options are kept for the same image…
    focus_field(&mut state, Field::Hash);
    state.handle_event(key(KeyCode::Enter));
    type_text(&mut state, &hex(&sha256(b"iso")));
    state.handle_event(key(KeyCode::Enter));
    press(&mut state, &[KeyCode::Esc, KeyCode::Enter]);
    assert_eq!(state.section(), Section::Options);
    assert!(matches!(state.settings.hash_plan(), HashPlan::Check(_)));

    // …and start over for another one, except for the root choice.
    state.handle_event(ch('1'));
    state.source.select_by_name(Some("raspios.img.xz".as_ref()));
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.hash_plan(), HashPlan::Undecided);
    assert_eq!(state.settings.root(), UseSudo::Never);
}

#[test]
fn checksum_file_can_be_picked_with_the_browser() {
    let dir = TempDir::populated();
    fs::create_dir(dir.path().join("sums")).unwrap();
    fs::write(
        dir.path().join("sums/release.sha256"),
        format!("{}  debian.iso\n", hex(&sha256(b"iso"))),
    )
    .unwrap();
    let mut state = on_options(&dir, "debian.iso");

    focus_field(&mut state, Field::HashFile);
    state.handle_event(key(KeyCode::Enter));
    let text = screen_text(&mut state);
    assert!(text.contains("│ Checksum file"), "{text}");
    assert!(text.contains("Esc cancel"), "{text}");

    // `q` does not quit from inside the browser, Tab does not leave the
    // section, and Esc only closes the browser.
    state.handle_event(ch('q'));
    state.handle_event(key(KeyCode::Tab));
    assert!(!state.should_quit());
    assert_eq!(state.section(), Section::Options);
    state.handle_event(key(KeyCode::Esc));
    assert!(screen_text(&mut state).contains("│ Options"));

    // A file that does not list the image is rejected with a message.
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(ch('/'));
    type_text(&mut state, "./notes.txt");
    state.handle_event(key(KeyCode::Enter));
    assert!(state.settings.hash_file().is_none());
    assert!(screen_text(&mut state).contains("! notes.txt has no hash for debian.iso."));

    // One that does is used.
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(ch('/'));
    type_text(&mut state, "sums/release.sha256");
    state.handle_event(key(KeyCode::Enter));
    let found = state
        .settings
        .hash_file()
        .expect("picked hash file is used");
    assert_eq!(found.file_name, "release.sha256");
    assert!(screen_text(&mut state).contains("From release.sha256 next to the image."));

    // Delete on the row forgets it again.
    state.handle_event(key(KeyCode::Delete));
    assert!(state.settings.hash_file().is_none());
}

#[test]
fn options_mouse_picks_a_segment_directly_and_opens_fields() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "raspios.img.xz");

    click_on(&mut state, "never");
    assert_eq!(state.settings.root(), UseSudo::Never);
    assert_eq!(state.settings.focus(), Field::Root);
    click_on(&mut state, "ask ");
    assert_eq!(state.settings.root(), UseSudo::Ask);

    click_on(&mut state, "lz4");
    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Lz4
    );
    click_on(&mut state, "decompressed contents");
    let HashPlan::Undecided = state.settings.hash_plan() else {
        panic!("no checksum was entered");
    };

    // A click on the Checksum row starts typing; a click elsewhere ends it.
    click_on(&mut state, "Checksum  ");
    assert!(screen_text(&mut state).contains("Type or paste it."));
    type_text(&mut state, "abc");
    click_on(&mut state, "Run as root");
    assert_eq!(state.settings.hash_plan(), HashPlan::Undecided);
    assert_eq!(state.settings.focus(), Field::Root);

    click_on(&mut state, "Checksum file");
    assert!(screen_text(&mut state).contains("│ Checksum file"));
}

// ------------------------------------------------------------ Navigation ---

#[test]
fn tab_cycles_through_the_sections_and_the_burn_button() {
    let dir = TempDir::populated();
    let mut state = ready(&dir);
    state.handle_event(ch('1'));

    let mut seen = Vec::new();
    for _ in 0..5 {
        seen.push((state.section(), state.burn_is_focused()));
        state.handle_event(key(KeyCode::Tab));
    }
    assert_eq!(
        seen,
        [
            (Section::Image, false),
            (Section::Drive, false),
            (Section::Options, false),
            (Section::Options, true),
            (Section::Image, false),
        ]
    );
    // The loop left us on Drive; Shift+Tab walks the same stops backwards.
    press(&mut state, &[KeyCode::BackTab, KeyCode::BackTab]);
    assert!(state.burn_is_focused());
    state.handle_event(key(KeyCode::BackTab));
    assert_eq!(
        (state.section(), state.burn_is_focused()),
        (Section::Options, false)
    );

    // Number keys jump straight to a section; Esc steps back one.
    state.handle_event(ch('2'));
    assert_eq!(state.section(), Section::Drive);
    state.handle_event(ch('3'));
    assert_eq!(state.section(), Section::Options);
    state.handle_event(key(KeyCode::Tab));
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(
        (state.section(), state.burn_is_focused()),
        (Section::Options, false)
    );
    state.handle_event(key(KeyCode::Backspace));
    assert_eq!(state.section(), Section::Drive);
}

#[test]
fn clicking_a_card_selects_its_section_in_any_order() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());
    state.set_disks(disks());

    // Nothing is chosen yet, and still every section can be visited.
    click_on(&mut state, "3  OPTIONS");
    assert_eq!(state.section(), Section::Options);
    assert!(screen_text(&mut state).contains("│ Options"));
    click_on(&mut state, "Not selected");
    assert_eq!(state.section(), Section::Drive);
    click_on(&mut state, "Choose an image");
    assert_eq!(state.section(), Section::Image);

    // The active card has the accent border, the others a dim one.
    theme::set_color_enabled(true);
    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer[(0, 2)].symbol(), "╭");
    assert_eq!(buffer[(0, 2)].fg, Color::Yellow);
    assert_eq!(buffer[(0, 6)].symbol(), "╭");
    assert!(buffer[(0, 6)].modifier.contains(Modifier::DIM));
}

#[test]
fn burn_says_what_is_missing_and_takes_you_there() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());
    state.set_disks(disks());
    state.handle_event(ch('3'));

    state.handle_event(ch('b'));
    assert_eq!(state.notice(), Some("Choose an image first."));
    assert_eq!(state.section(), Section::Image);
    assert!(screen_text(&mut state).contains("! Choose an image first."));
    // The notice goes away with the next key.
    state.handle_event(key(KeyCode::Down));
    assert_eq!(state.notice(), None);

    state.source.select_by_name(Some("debian.iso".as_ref()));
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(ch('1'));
    click_on(&mut state, "Burn");
    assert_eq!(state.notice(), Some("Choose a drive first."));
    assert_eq!(state.section(), Section::Drive);

    state.handle_event(key(KeyCode::Enter));
    state.handle_event(ch('b'));
    assert!(
        state
            .notice()
            .unwrap()
            .starts_with("Enter the image's checksum")
    );
    assert!(!state.confirm_is_open());
    assert!(state.take_commands().is_empty());
}

#[test]
fn burn_is_refused_when_the_image_does_not_fit() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    // A "drive" of zero bytes cannot hold the 3-byte image.
    state.set_disks(vec![fake_disk("sdz", "Tiny", 0, Removable::Yes)]);
    press(
        &mut state,
        &[KeyCode::Enter, KeyCode::Enter, KeyCode::Enter],
    );
    assert_eq!(state.settings.hash_plan(), HashPlan::Skip);

    state.handle_event(ch('b'));
    assert!(!state.confirm_is_open());
    assert_eq!(state.section(), Section::Drive);
    assert_eq!(
        state.notice(),
        Some("The image (3 B) is larger than the drive (0 B). Choose a larger drive.")
    );
    assert!(screen_text(&mut state).contains("! image does not fit"));
}

#[test]
fn burn_button_looks_disabled_until_everything_is_in_place() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();

    let mut state = on_options(&dir, "debian.iso");
    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let lines = screen_lines(&terminal);
    let y = lines.iter().position(|l| l.contains("Burn")).unwrap();
    assert!(lines[y].starts_with('│'), "{}", lines[y]);
    let x = lines[y]
        .find("Burn")
        .map(|b| text_width(&lines[y][..b]))
        .unwrap() as u16;
    let cell = &terminal.backend().buffer()[(x, y as u16)];
    assert!(cell.modifier.contains(Modifier::DIM) && !cell.modifier.contains(Modifier::REVERSED));

    let mut state = ready(&dir);
    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let lines = screen_lines(&terminal);
    let y = lines.iter().position(|l| l.contains("Burn")).unwrap();
    let buffer = terminal.backend().buffer();
    // Filled inside, in the accent colour, and never a painted background.
    for row in [y - 1, y, y + 1] {
        for x in 0..20 {
            let cell = &buffer[(x, row as u16)];
            assert_eq!(cell.fg, Color::Yellow, "({x}, {row})");
            assert_eq!(cell.bg, Color::Reset);
        }
    }
    for x in 1..20 {
        assert!(
            buffer[(x, y as u16)].modifier.contains(Modifier::REVERSED),
            "{x}"
        );
    }
    assert!(!lines[y].contains('╎'));

    // With the keyboard focus on it, it says so without relying on colour.
    press(&mut state, &[KeyCode::Tab]);
    assert!(state.burn_is_focused());
    let text = screen_text(&mut state);
    assert!(text.contains("> Burn ↵ <"), "{text}");
    assert!(text.contains("Enter burn"), "{text}");
}

#[test]
fn burn_area_lines_up_with_the_cards_in_every_state() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    let now = Instant::now();
    let info = ProgressInfo {
        hash_verified: true,
        log_path: "/tmp/flashburn.log",
    };

    // Draw one state of the button at one size and check where it landed.
    let check =
        |name: &str, width: u16, height: u16, state: &mut WizardState, child: Option<&WVState>| {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|f| match child {
                    Some(child) => state.render_progress(f, child, now, info),
                    None => state.render(f),
                })
                .unwrap();
            let areas = state.sidebar_areas();
            let what = format!("{name} at {width}x{height}");
            for card in areas.cards {
                assert_eq!(areas.burn.x, card.x, "{what}: left edge");
                assert_eq!(areas.burn.width, card.width, "{what}: width");
            }
            assert!(
                areas.burn.y >= areas.cards[2].bottom(),
                "{what}: below the cards"
            );
            // In the full layout it is three rows with an empty row under it,
            // above the bottom bar.
            if areas.burn.height == 3 {
                assert_eq!(areas.burn.bottom(), height - 2, "{what}: one row of air");
            }
            // Nothing of it is drawn outside those columns.
            let buffer = terminal.backend().buffer();
            for y in areas.burn.top()..areas.burn.bottom() {
                if areas.burn.right() < width {
                    assert_eq!(buffer[(areas.burn.right(), y)].symbol(), " ", "{what}");
                }
            }
            let lines = screen_lines(&terminal);
            (areas.burn, lines, terminal)
        };

    for (width, height) in [(WIDTH, HEIGHT), (80, 22), (64, 20)] {
        let compact = width < 80 || height < 22;

        // Disabled: a dim box with the outline of the cards.
        let mut state = on_options(&dir, "debian.iso");
        let (burn, lines, terminal) = check("disabled", width, height, &mut state, None);
        let middle = burn.y + burn.height / 2;
        assert!(lines[middle as usize].contains("Burn"));
        if !compact {
            assert_eq!(terminal.backend().buffer()[(burn.x, burn.y)].symbol(), "╭");
        }
        let cell = &terminal.backend().buffer()[(burn.x + burn.width / 2, middle)];
        assert!(
            !cell.modifier.contains(Modifier::REVERSED),
            "disabled is not solid"
        );

        // Ready: the one solid state, exactly as wide as the cards.
        let mut state = ready(&dir);
        let (burn, lines, terminal) = check("ready", width, height, &mut state, None);
        assert!(lines[middle as usize].contains("Burn ↵"));
        let buffer = terminal.backend().buffer();
        for y in burn.top()..burn.bottom() {
            for x in burn.left()..burn.right() {
                assert_eq!(buffer[(x, y)].fg, Color::Yellow, "({x}, {y})");
                // Only the cells inside the edge are filled.
                let inside = x > burn.left()
                    && x < burn.right() - 1
                    && (compact || (y > burn.top() && y < burn.bottom() - 1));
                assert_eq!(
                    buffer[(x, y)].modifier.contains(Modifier::REVERSED),
                    inside,
                    "({x}, {y})"
                );
            }
        }

        // Burning, done and failed: a box like the cards, never solid.
        let burning = writing(now, 10, 420, 1000);
        let done = writing(now, 10, 1000, 1000).on_event(now, WVEvent::Success);
        let failed = burning.clone().on_response(now, None);
        for (name, child, text, colour) in [
            ("burning", &burning, "Burning… 42%", Color::Yellow),
            ("done", &done, "Done", Color::Green),
            ("failed", &failed, "Failed", Color::Red),
        ] {
            let mut state = ready(&dir);
            let (burn, lines, terminal) = check(name, width, height, &mut state, Some(child));
            let buffer = terminal.backend().buffer();
            let middle = burn.y + burn.height / 2;
            let line = &lines[middle as usize];
            assert!(line.contains(text), "{name}: {line}");
            for y in burn.top()..burn.bottom() {
                for x in burn.left()..burn.right() {
                    assert!(
                        !buffer[(x, y)].modifier.contains(Modifier::REVERSED),
                        "{name} must not be solid"
                    );
                }
            }
            if !compact {
                // Rounded corners in the state's colour, like the cards.
                assert_eq!(buffer[(burn.x, burn.y)].symbol(), "╭", "{name}");
                assert_eq!(
                    buffer[(burn.right() - 1, burn.bottom() - 1)].symbol(),
                    "╯",
                    "{name}"
                );
                assert_eq!(buffer[(burn.x, burn.y)].fg, colour, "{name}");
            }
            let x = text_width(&line[..line.find(text).unwrap()]) as u16;
            assert_eq!(buffer[(x, middle)].fg, colour, "{name}");
            assert!(
                buffer[(x, middle)].modifier.contains(Modifier::BOLD),
                "{name}"
            );
        }
    }
}

#[test]
fn ready_burn_button_is_drawn_inside_the_line_of_the_card_borders() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    let mut state = ready(&dir);

    // Full layout: the sidebar is 28 columns wide at 80 columns.
    let terminal = draw_terminal(&mut state, 80, 24);
    let lines = screen_lines(&terminal);
    let burn = state.sidebar_areas().burn;
    assert_eq!((burn.x, burn.width, burn.height), (0, 28, 3));
    let rows: Vec<String> = (burn.top()..burn.bottom())
        .map(|y| lines[y as usize].chars().take(28).collect())
        .collect();
    // Half blocks all the way round: lower halves on top, upper halves at
    // the bottom, inner halves at the sides, quadrants in the corners. The
    // filled shape therefore ends half a cell inside its rectangle, exactly
    // where the border lines of the cards above it run.
    assert_eq!(
        rows,
        [
            "▗▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖",
            "▐          Burn ↵          ▌",
            "▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▘",
        ]
    );
    // The card directly above uses the same columns for its corners.
    let card = state.sidebar_areas().cards[2];
    let card_bottom: String = lines[(card.bottom() - 1) as usize]
        .chars()
        .take(28)
        .collect();
    assert_eq!(card_bottom, "╰──────────────────────────╯");

    // The edge is the accent colour as foreground; the inside is the same
    // colour made solid by reversed video. Nothing is bold, so no terminal
    // can brighten one and not the other.
    let buffer = terminal.backend().buffer();
    for y in burn.top()..burn.bottom() {
        for x in burn.left()..burn.right() {
            let cell = &buffer[(x, y)];
            let inside = x > 0 && x < 27 && y == burn.top() + 1;
            assert_eq!(cell.fg, Color::Yellow, "({x}, {y})");
            assert_eq!(cell.bg, Color::Reset, "({x}, {y})");
            assert_eq!(
                cell.modifier.contains(Modifier::REVERSED),
                inside,
                "({x}, {y})"
            );
            assert!(!cell.modifier.contains(Modifier::BOLD), "({x}, {y})");
        }
    }

    // With the keyboard focus on it.
    press(&mut state, &[KeyCode::Up, KeyCode::Up, KeyCode::Tab]);
    let lines = draw_at(&mut state, 80, 24);
    let middle: String = lines[(burn.y + 1) as usize].chars().take(28).collect();
    assert_eq!(middle, "▐        > Burn ↵ <        ▌");

    // Collapsed sidebar: one row, so only the side edges.
    let mut state = ready(&dir);
    let lines = draw_at(&mut state, 64, 20);
    let burn = state.sidebar_areas().burn;
    assert_eq!((burn.x, burn.width, burn.height), (0, 64, 1));
    let row = &lines[burn.y as usize];
    assert!(row.starts_with("▐ ") && row.ends_with(" ▌"), "{row}");
    assert_eq!(text_width(row), 64, "{row}");
    assert_eq!(row.trim_matches(['▐', '▌', ' ']), "Burn ↵");

    // Without colour the same shapes are used: the half blocks are the
    // default foreground, and so is the reversed inside.
    theme::set_color_enabled(false);
    let mut state = ready(&dir);
    let terminal = draw_terminal(&mut state, 80, 24);
    let burn = state.sidebar_areas().burn;
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer[(0, burn.y)].symbol(), "▗");
    assert_eq!(buffer[(0, burn.y)].fg, Color::Reset);
    assert_eq!(buffer[(5, burn.y + 1)].fg, Color::Reset);
    assert!(
        buffer[(5, burn.y + 1)]
            .modifier
            .contains(Modifier::REVERSED)
    );
    theme::set_color_enabled(true);
}

#[test]
fn disabled_burn_button_has_the_outline_of_an_inactive_card() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    // No checksum decided yet, so Burn is disabled.
    let mut state = on_options(&dir, "debian.iso");

    let terminal = draw_terminal(&mut state, 80, 24);
    let lines = screen_lines(&terminal);
    let areas = state.sidebar_areas();
    let burn = areas.burn;
    let rows: Vec<String> = (burn.top()..burn.bottom())
        .map(|y| lines[y as usize].chars().take(28).collect())
        .collect();
    // Rounded corners and plain lines, exactly like the cards: no dashes.
    assert_eq!(
        rows,
        [
            "╭──────────────────────────╮",
            "│           Burn           │",
            "╰──────────────────────────╯",
        ]
    );

    // Border and label are dim like an inactive card's border, not bold,
    // not solid, and in no colour.
    let buffer = terminal.backend().buffer();
    let inactive_card = areas.cards[0];
    let card_corner = &buffer[(inactive_card.x, inactive_card.y)];
    assert_eq!(card_corner.symbol(), "╭");
    for y in burn.top()..burn.bottom() {
        for x in burn.left()..burn.right() {
            let cell = &buffer[(x, y)];
            if cell.symbol() == " " {
                continue;
            }
            assert_eq!(cell.modifier, card_corner.modifier, "({x}, {y})");
            assert_eq!(cell.modifier, Modifier::DIM, "({x}, {y})");
            assert_eq!(
                (cell.fg, cell.bg),
                (Color::Reset, Color::Reset),
                "({x}, {y})"
            );
        }
    }

    // With the keyboard focus on it, the border takes the accent colour and
    // the label says so without relying on colour.
    press(&mut state, &[KeyCode::Up, KeyCode::Tab]);
    assert!(state.burn_is_focused());
    let terminal = draw_terminal(&mut state, 80, 24);
    let lines = screen_lines(&terminal);
    let middle: String = lines[(burn.y + 1) as usize].chars().take(28).collect();
    assert_eq!(middle, "│         > Burn <         │");
    assert_eq!(
        terminal.backend().buffer()[(burn.x, burn.y)].fg,
        Color::Yellow
    );

    // Collapsed sidebar: one row, so only the sides of the outline.
    let mut state = on_options(&dir, "debian.iso");
    let lines = draw_at(&mut state, 64, 20);
    let burn = state.sidebar_areas().burn;
    assert_eq!(burn.height, 1);
    let row = &lines[burn.y as usize];
    assert!(row.starts_with("│ ") && row.ends_with(" │"), "{row}");
    assert_eq!(text_width(row), 64, "{row}");
    assert_eq!(row.trim_matches(['│', ' ']), "Burn");

    // The hint about hidden internal drives shares the outline of the drive
    // cards above it.
    let mut state = on_drive(&dir, "debian.iso");
    let text = draw_at(&mut state, 80, 24).join("\n");
    assert!(
        text.contains("│ ╭") && text.contains("1 internal drive hidden"),
        "{text}"
    );
    for dashed in ['┌', '┐', '└', '┘', '╌', '╎'] {
        assert!(!text.contains(dashed), "{dashed} in\n{text}");
    }
}

#[test]
fn q_quits_from_every_section() {
    let dir = TempDir::populated();
    for section in ['1', '2', '3'] {
        let mut state = ready(&dir);
        state.handle_event(ch(section));
        state.handle_event(ch('q'));
        assert!(state.should_quit(), "section {section}");
    }
    let mut state = ready(&dir);
    press(
        &mut state,
        &[KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Char('q')],
    );
    assert!(state.should_quit());
}

// ---------------------------------------------- Checking the image, confirm ---

#[test]
fn matching_hash_is_verified_before_the_confirmation_and_not_recomputed() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_options(&dir, "debian.iso");

    state.handle_event(ch('b'));
    // No confirmation yet: the image is being hashed first.
    assert!(!state.confirm_is_open());
    assert_eq!(
        state.take_commands(),
        [Command::StartHash(HashWorkflow {
            file: dir.path().join("debian.iso"),
            alg: HashAlg::Sha256,
            compression: CompressionFormat::Identity,
        })]
    );
    assert!(matches!(
        state.verification,
        Some(Verification::Running { .. })
    ));

    state.handle_hash_update(HashUpdate::Progress { done: 2, total: 3 });
    let text = screen_text(&mut state);
    assert!(text.contains("╭ Checking the image "), "{text}");
    assert!(
        text.contains("Computing its SHA-256 checksum: 2 B of 3 B"),
        "{text}"
    );
    assert!(
        text.contains(" 66%") && text.contains("Esc cancel"),
        "{text}"
    );

    // Keys other than cancel and quit do nothing while hashing, and neither
    // does the mouse.
    press(
        &mut state,
        &[
            KeyCode::Enter,
            KeyCode::Tab,
            KeyCode::Char('b'),
            KeyCode::Char('y'),
        ],
    );
    state.handle_event(click(5, 3));
    assert!(state.verification.is_some());
    assert!(state.take_burn().is_none());
    assert!(state.take_commands().is_empty());

    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    assert!(state.verification.is_none());
    assert!(state.confirm_is_open());
    assert_eq!(
        state.hash_status,
        Some(HashStatus::Verified(HashAlg::Sha256))
    );
    assert!(screen_text(&mut state).contains("✓ Image verified (SHA-256)."));

    // Cancel and ask again without changing anything: no second hashing.
    state.handle_event(key(KeyCode::Esc));
    assert!(!state.confirm_is_open());
    state.handle_event(ch('b'));
    assert!(state.confirm_is_open());
    assert!(state.take_commands().is_empty());
}

#[test]
fn compressed_image_hash_of_choice_reaches_the_hasher() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "raspios.img.xz", b"xz");
    let mut state = on_options(&dir, "raspios.img.xz");

    // Default: the hash is of the compressed file, so hash it as stored.
    state.handle_event(ch('b'));
    let [Command::StartHash(workflow)] = &state.take_commands()[..] else {
        panic!("expected one hash to start");
    };
    assert_eq!(workflow.compression, CompressionFormat::Identity);
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.take_commands(), [Command::CancelHash]);

    focus_field(&mut state, Field::HashOf);
    state.handle_event(key(KeyCode::Right));
    state.handle_event(ch('b'));
    let commands = state.take_commands();
    let Some(Command::StartHash(workflow)) = commands.last() else {
        panic!("expected a hash to start");
    };
    assert_eq!(workflow.compression, CompressionFormat::Xz);
}

#[test]
fn mismatching_hash_shows_both_values_and_blocks_the_confirmation() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "debian.iso");
    let wrong = sha256(b"something else");
    state.handle_event(key(KeyCode::Enter));
    type_text(&mut state, &hex(&wrong));
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(ch('b'));
    assert_eq!(state.take_commands().len(), 1);

    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    assert!(!state.confirm_is_open());
    assert!(matches!(
        state.verification,
        Some(Verification::Mismatch { .. })
    ));
    let text = screen_text(&mut state);
    assert!(text.contains("╭ Checksum does not match "), "{text}");
    assert!(
        text.contains("Expected SHA-256:") && text.contains(&hex(&wrong)),
        "{text}"
    );
    assert!(
        text.contains("Actual:") && text.contains(&hex(&sha256(b"iso"))),
        "{text}"
    );
    assert!(text.contains("Nothing has been written."), "{text}");

    // The only way on is back to the Checksum option.
    for event in [key(KeyCode::Tab), ch('b'), ch('y'), click(40, 3)] {
        state.handle_event(event);
        assert!(state.verification.is_some());
    }
    state.handle_event(key(KeyCode::Enter));
    assert!(state.verification.is_none());
    assert!(!state.confirm_is_open());
    assert_eq!(state.section(), Section::Options);
    assert_eq!(state.settings.focus(), Field::Hash);
    assert!(state.hash_status.is_none());
    assert!(state.take_burn().is_none());

    // Trying again with the same wrong hash runs the check again.
    state.handle_event(ch('b'));
    assert_eq!(state.take_commands().len(), 1);
    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    state.handle_event(key(KeyCode::Esc));

    // Clearing the hash and explicitly skipping is the way through.
    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]);
    state.handle_event(ch('b'));
    assert!(state.confirm_is_open());
    assert_eq!(state.hash_status, Some(HashStatus::Skipped));
}

#[test]
fn hash_check_can_be_cancelled_and_late_results_are_ignored() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_options(&dir, "debian.iso");
    state.handle_event(ch('b'));
    state.take_commands();

    state.handle_event(key(KeyCode::Esc));
    assert!(state.verification.is_none());
    assert_eq!(state.take_commands(), [Command::CancelHash]);
    // Cancelling leaves you where you were.
    assert_eq!(state.settings.focus(), Field::Compression);

    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    assert!(!state.confirm_is_open());
    assert!(state.hash_status.is_none());
}

#[test]
fn hashing_failure_is_reported() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_options(&dir, "debian.iso");
    state.handle_event(ch('b'));

    state.handle_hash_update(HashUpdate::Finished(Err("disk on fire".into())));
    let text = screen_text(&mut state);
    assert!(text.contains("╭ The image could not be checked "), "{text}");
    assert!(text.contains("disk on fire"), "{text}");
    state.handle_event(key(KeyCode::Enter));
    assert!(state.verification.is_none());
    assert!(!state.confirm_is_open());
}

#[test]
fn confirmation_names_the_drive_and_the_image() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    let mut state = confirming(&dir);
    let terminal = draw_terminal(&mut state, WIDTH, HEIGHT);
    let lines = screen_lines(&terminal);
    let text = lines.join("\n");

    for needle in [
        &format!("╭ {CONFIRM_TITLE} ") as &str,
        "│ Cruzer Blade",
        "│ /dev/sdb · 17.2 GB",
        "All data on it will be replaced by",
        "│ debian.iso",
        "This cannot be undone.",
        "! The image was not verified against a checksum.",
        "[ Cancel  Esc ]  [ Erase and burn  y ]",
        "Enter cancel",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }

    let buffer = terminal.backend().buffer();
    let cell = |needle: &str| {
        let y = lines.iter().position(|l| l.contains(needle)).unwrap();
        let x = text_width(&lines[y][..lines[y].find(needle).unwrap()]);
        buffer[(x as u16, y as u16)].clone()
    };
    // Red border and title; Cancel has the focus; the screen behind is dim.
    assert_eq!(cell(&format!("╭ {CONFIRM_TITLE}")).fg, Color::Red);
    assert_eq!(cell(CONFIRM_TITLE).fg, Color::Red);
    assert!(cell("[ Cancel").modifier.contains(Modifier::REVERSED));
    assert!(!cell("[ Erase").modifier.contains(Modifier::REVERSED));
    assert!(buffer[(1, 0)].modifier.contains(Modifier::DIM));
    assert!(cell("1  IMAGE").modifier.contains(Modifier::DIM));
}

#[test]
fn cancel_is_the_default_and_enter_never_burns_by_itself() {
    let dir = TempDir::populated();

    for closing in [key(KeyCode::Enter), ch(' '), key(KeyCode::Esc), ch('n')] {
        let mut state = confirming(&dir);
        assert_eq!(state.confirm().unwrap().focus(), ConfirmFocus::Cancel);
        state.handle_event(closing.clone());
        assert!(!state.confirm_is_open(), "{closing:?}");
        assert!(state.take_burn().is_none(), "{closing:?}");
    }

    // Other keys neither close it nor reach what is underneath.
    let mut state = confirming(&dir);
    for event in [
        ch('q'),
        ch('b'),
        ch('1'),
        ch('?'),
        key(KeyCode::Up),
        key(KeyCode::Down),
    ] {
        state.handle_event(event);
    }
    assert!(state.confirm_is_open());
    assert!(!state.should_quit() && !state.help_is_open());
    assert_eq!(state.section(), Section::Options);
    assert!(state.take_burn().is_none());

    // Having focused the burn button on an earlier visit does not carry
    // over.
    state.handle_event(key(KeyCode::Right));
    assert_eq!(state.confirm().unwrap().focus(), ConfirmFocus::Burn);
    assert!(screen_text(&mut state).contains("Enter ERASE AND BURN"));
    state.handle_event(key(KeyCode::Esc));
    state.handle_event(ch('b'));
    assert_eq!(state.confirm().unwrap().focus(), ConfirmFocus::Cancel);
    state.handle_event(key(KeyCode::Enter));
    assert!(state.take_burn().is_none());
}

#[test]
fn confirming_produces_the_same_workflow_the_prompts_build() {
    let dir = TempDir::populated();
    let mut state = on_options(&dir, "raspios.img.xz");
    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]); // skip the checksum
    focus_field(&mut state, Field::Root);
    state.handle_event(key(KeyCode::Left)); // ask -> never

    state.handle_event(ch('b'));
    press(&mut state, &[KeyCode::Tab, KeyCode::Enter]);

    let plan = state.take_burn().expect("the burn was confirmed");
    assert_eq!(plan.root, UseSudo::Never);
    assert!(!plan.hash_verified);
    assert_eq!(plan.workflow.input_file, dir.path().join("raspios.img.xz"));
    assert_eq!(plan.workflow.input_file_size.as_u64(), 2);
    assert_eq!(plan.workflow.compression, CompressionFormat::Xz);
    assert_eq!(plan.workflow.target, disks()[1]);
    // It is handed out once, and the pop-up is gone.
    assert!(state.take_burn().is_none());
    assert!(!state.confirm_is_open());

    // `y` is the one key that confirms directly.
    let mut state = confirming(&dir);
    state.handle_event(ch('y'));
    assert!(state.take_burn().is_some());
}

#[test]
fn confirmation_mouse_needs_two_clicks_on_erase_and_burn() {
    let dir = TempDir::populated();
    let mut state = confirming(&dir);

    click_on(&mut state, "[ Erase and burn");
    assert_eq!(state.confirm().unwrap().focus(), ConfirmFocus::Burn);
    assert!(state.take_burn().is_none(), "the first click only focuses");

    // Clicks outside the buttons do nothing, not even on what is behind.
    click_on(&mut state, "1  IMAGE");
    click_on(&mut state, "This cannot be undone.");
    assert!(state.confirm_is_open());
    assert_eq!(state.section(), Section::Options);

    click_on(&mut state, "[ Erase and burn");
    assert!(state.take_burn().is_some());

    let mut state = confirming(&dir);
    click_on(&mut state, "[ Cancel");
    assert!(!state.confirm_is_open());
    assert!(state.take_burn().is_none());
}

#[test]
fn a_ready_burn_button_opens_the_confirmation_however_it_is_pressed() {
    let dir = TempDir::populated();

    let mut state = ready(&dir);
    press(
        &mut state,
        &[KeyCode::Up, KeyCode::Up, KeyCode::Tab, KeyCode::Enter],
    );
    assert!(state.confirm_is_open());

    // One click on the button is fine: the pop-up is what guards the write.
    let mut state = ready(&dir);
    click_on(&mut state, "Burn");
    assert!(state.confirm_is_open());
    assert!(state.take_burn().is_none());
}

#[test]
fn start_failure_is_shown_and_nothing_is_lost() {
    let dir = TempDir::populated();
    let mut state = confirming(&dir);
    state.handle_event(ch('y'));
    assert!(state.take_burn().is_some());

    state.report_start_failure("Not allowed to escalate".into());
    assert!(!state.confirm_is_open());
    let text = screen_text(&mut state);
    assert!(
        text.contains("! Could not start writing: Not allowed to escalate"),
        "{text}"
    );
    assert_eq!(state.burn_blocker(), None);
    assert_eq!(state.chosen_target.as_ref().unwrap().name, "sdb");
}

// ------------------------------------------------ Administrator password ---

/// A wizard whose burn was confirmed and that is now asking for the
/// password `sudo` wants.
fn asking_for_password(dir: &TempDir) -> WizardState {
    let mut state = ready(dir);
    state.begin_escalation("/dev/sdb".into());
    state.password_requested();
    state
}

/// Every character on screen and in the `Debug` output of the state.
fn everything_visible(state: &mut WizardState) -> String {
    format!("{}\n{state:?}", screen_text(state))
}

#[test]
fn password_pop_up_masks_what_is_typed() {
    theme::set_color_enabled(true);
    let dir = TempDir::populated();
    let mut state = asking_for_password(&dir);

    let text = screen_text(&mut state);
    for needle in [
        &format!("╭ {PASSWORD_TITLE} ") as &str,
        "sudo needs your password to write to /dev/sdb.",
        "│ Password:",
        "Enter continue    Esc cancel, nothing is written",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }
    // The top bar only offers what works here.
    assert!(
        text.lines().next().unwrap().ends_with("Ctrl+C quit"),
        "{text}"
    );
    assert!(!text.contains("? help"), "{text}");
    assert!(text.ends_with(" Enter continue   Esc cancel"), "{text}");

    type_text(&mut state, "S3cret pässword!");
    let seen = everything_visible(&mut state);
    assert!(seen.contains("│ Password: ••••••••••••••••  "), "{seen}");
    assert!(
        !seen.contains("S3cret") && !seen.contains("pässword"),
        "{seen}"
    );
    assert!(seen.contains("Password(<redacted>)"), "{seen}");

    press(&mut state, &[KeyCode::Backspace, KeyCode::Backspace]);
    assert!(screen_text(&mut state).contains("│ Password: ••••••••••••••  "));
    state.handle_event(ctrl('u'));
    assert!(screen_text(&mut state).contains("│ Password:  "));

    // A very long password does not push anything out of the frame.
    type_text(&mut state, &"x".repeat(300));
    let lines = draw_at(&mut state, WIDTH, HEIGHT);
    let line = lines.iter().find(|l| l.contains("Password: •")).unwrap();
    assert_eq!(text_width(line), WIDTH as usize, "{line}");
    assert!(line.contains("•  │"), "{line}");
}

#[test]
fn enter_hands_the_password_over_and_esc_cancels() {
    let dir = TempDir::populated();
    let mut state = asking_for_password(&dir);

    // Enter on an empty field does nothing.
    state.handle_event(key(KeyCode::Enter));
    assert!(state.take_commands().is_empty());
    assert_eq!(state.escalation().unwrap().phase(), Phase::Asking);

    type_text(&mut state, "hunter2");
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(
        state.take_commands(),
        [Command::SubmitPassword(Password::from("hunter2"))]
    );
    let modal = state.escalation().unwrap();
    assert_eq!((modal.phase(), modal.attempts()), (Phase::Checking, 1));
    // The field is emptied the moment the password is handed over, and the
    // command that carries it does not print it.
    let seen = everything_visible(&mut state);
    assert!(seen.contains("Checking…") && !seen.contains("•"), "{seen}");
    assert!(!seen.contains("hunter2"), "{seen}");
    assert_eq!(
        format!("{:?}", Command::SubmitPassword(Password::from("hunter2"))),
        "SubmitPassword(Password(<redacted>))"
    );

    // While sudo is checking, keys do nothing.
    type_text(&mut state, "abc");
    press(&mut state, &[KeyCode::Enter, KeyCode::Esc]);
    assert!(state.take_commands().is_empty());
    assert!(state.escalation().is_some());

    // Esc while being asked cancels and forgets what was typed.
    let mut state = asking_for_password(&dir);
    type_text(&mut state, "hunter2");
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.take_commands(), [Command::CancelPassword]);
    assert!(!everything_visible(&mut state).contains("hunter2"));

    assert_eq!(state.end_escalation(), 0);
    assert!(state.escalation().is_none());
    assert!(state.take_burn().is_none());
}

#[test]
fn a_second_request_means_the_password_was_wrong() {
    let dir = TempDir::populated();
    let mut state = asking_for_password(&dir);
    assert!(!screen_text(&mut state).contains(WRONG_PASSWORD));

    type_text(&mut state, "wrong");
    state.handle_event(key(KeyCode::Enter));
    state.take_commands();

    // sudo asks again.
    state.password_requested();
    let text = screen_text(&mut state);
    assert!(text.contains(WRONG_PASSWORD), "{text}");
    assert!(
        text.contains("│ Password:  "),
        "the field starts empty again:\n{text}"
    );
    assert_eq!(state.escalation().unwrap().phase(), Phase::Asking);

    type_text(&mut state, "right");
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(
        state.take_commands(),
        [Command::SubmitPassword(Password::from("right"))]
    );
    // Closing the pop-up reports how many passwords were tried, which
    // decides the message if sudo gives up.
    assert_eq!(state.end_escalation(), 2);
}

#[test]
fn nothing_is_shown_while_sudo_needs_no_password() {
    let dir = TempDir::populated();
    let mut state = ready(&dir);
    state.handle_event(ch('b'));
    state.handle_event(ch('y'));
    assert!(state.take_burn().is_some());
    state.begin_escalation("/dev/sdb".into());

    // With passwordless sudo the write starts before anything appears.
    let before = screen_text(&mut state);
    assert!(
        !before.contains(PASSWORD_TITLE) && !before.contains("Password:"),
        "{before}"
    );
    assert!(!before.contains("Waiting for sudo"), "{before}");
    assert!(
        !before.contains(CONFIRM_TITLE),
        "the confirmation is closed:\n{before}"
    );

    // Keys are held back all the same, so nothing can be changed meanwhile.
    for event in [ch('1'), ch('q'), ch('b'), key(KeyCode::Tab), click(5, 3)] {
        state.handle_event(event);
    }
    assert_eq!(state.section(), Section::Options);
    assert!(!state.should_quit() && state.take_commands().is_empty());

    // If sudo takes its time, say what is being waited for, still without a
    // password field.
    for _ in 0..4 {
        state.tick();
    }
    let text = screen_text(&mut state);
    assert!(
        text.contains("Waiting for sudo…") && !text.contains("Password:"),
        "{text}"
    );
}

#[test]
fn the_password_pop_up_takes_every_key_and_ignores_the_mouse() {
    let dir = TempDir::populated();
    let mut state = asking_for_password(&dir);

    // Letters that are commands elsewhere are password text here, F1 does
    // not open help, Tab does not move the focus.
    type_text(&mut state, "qb?y123");
    press(
        &mut state,
        &[KeyCode::F(1), KeyCode::Tab, KeyCode::BackTab, KeyCode::Up],
    );
    assert!(!state.should_quit() && !state.help_is_open() && !state.confirm_is_open());
    assert_eq!(state.section(), Section::Options);
    assert!(!state.burn_is_focused());
    assert!(screen_text(&mut state).contains("│ Password: •••••••  "));

    click_on(&mut state, "1  IMAGE");
    click_on(&mut state, "Burn ↵");
    state.handle_event(mouse(MouseEventKind::ScrollDown, 50, 10));
    assert_eq!(state.section(), Section::Options);
    assert!(state.take_commands().is_empty());

    // Ctrl+C quits from here too.
    state.handle_event(ctrl('c'));
    assert!(state.should_quit());

    // If the terminal is too small to show the pop-up, typing goes nowhere.
    let mut state = asking_for_password(&dir);
    draw_at(&mut state, 30, 8);
    type_text(&mut state, "blind");
    state.handle_event(key(KeyCode::Enter));
    assert!(state.take_commands().is_empty());
    assert!(screen_text(&mut state).contains("│ Password:  "));
}

#[test]
fn the_password_never_reaches_the_log() {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::MakeWriter;

    /// Collects everything logged, like the log file does.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Captured {
        type Writer = Captured;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    let captured = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(captured.clone())
        .finish();

    let dir = TempDir::populated();
    tracing::subscriber::with_default(subscriber, || {
        let mut state = asking_for_password(&dir);
        type_text(&mut state, "Tr0ub4dor&3");
        // Log everything there is, the way a careless debug line would.
        tracing::trace!(?state, "while typing");
        state.handle_event(key(KeyCode::Enter));
        let commands = state.take_commands();
        tracing::debug!(?commands, ?state, "handing the password over");
        state.password_requested();
        tracing::info!(?state, "asked again");
    });

    let log = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    assert!(
        log.contains("handing the password over"),
        "the capture works: {log}"
    );
    assert!(log.contains("Password(<redacted>)"), "{log}");
    assert!(!log.contains("Tr0ub4dor"), "the password was logged: {log}");
}

#[test]
fn the_password_pop_up_fits_the_minimum_size() {
    let dir = TempDir::populated();
    let mut state = asking_for_password(&dir);
    type_text(&mut state, "hunter2");
    state.handle_event(key(KeyCode::Enter));
    state.take_commands();
    state.password_requested();
    type_text(&mut state, "abc");

    let text = draw_at(&mut state, MIN_SIZE.0, MIN_SIZE.1).join("\n");
    for needle in [
        PASSWORD_TITLE,
        "sudo needs your password to write to /dev/sdb.",
        "│ Password: •••",
        WRONG_PASSWORD,
        "Esc cancel, nothing is written",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }
}

// -------------------------------------------------------------- Progress ---

/// A write of `total` bytes of which `done` are written, started `secs`
/// seconds before `now`.
fn writing(now: Instant, secs: u64, done: u64, total: u64) -> WVState {
    let start = now - Duration::from_secs(secs);
    WVState::initial(start, false, total).on_event(
        now,
        WVEvent::TotalBytes {
            src: done,
            dest: done,
        },
    )
}

fn draw_progress(state: &mut WizardState, child: &WVState, now: Instant, verified: bool) -> String {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
    let info = ProgressInfo {
        hash_verified: verified,
        log_path: "/tmp/flashburn-1/flashburn.log",
    };
    terminal
        .draw(|f| state.render_progress(f, child, now, info))
        .unwrap();
    screen_lines(&terminal).join("\n")
}

#[test]
fn progress_screen_shows_stage_percentage_and_figures() {
    let dir = TempDir::populated();
    let mut state = ready(&dir);
    let now = Instant::now();
    let child = writing(now, 10, 500_000_000, 2_000_000_000);

    let text = draw_progress(&mut state, &child, now, true);
    assert!(
        text.contains("│ Writing") && text.contains("do not remove the drive │"),
        "{text}"
    );
    assert!(
        text.contains("✓ Check image   ● Write   ○ Verify   ○ Done"),
        "{text}"
    );
    assert!(text.contains(" 25%"), "{text}");
    for needle in [
        "Written",
        "500.0 MB / 2.0 GB",
        "Avg. speed",
        "50.0 MB/s",
        "Time left",
        "0:30",
        "Elapsed",
        "0:10",
        "Speed over time   ━ write",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }
    // The sidebar is still there, every card ticked off, and the button
    // reports the progress.
    assert_eq!(text.matches("✓ ╮").count(), 3, "{text}");
    assert!(text.contains("Burning… 25%"), "{text}");
    assert!(text.ends_with(" q stop"), "{text}");
    assert!(text.lines().next().unwrap().ends_with("q quit"), "{text}");

    // An image that was not checked is not ticked off as checked.
    let text = draw_progress(&mut state, &child, now, false);
    assert!(text.contains("– Check image (skipped)   ● Write"), "{text}");
}

#[test]
fn progress_screen_follows_verify_done_and_failure() {
    let dir = TempDir::populated();
    let mut state = ready(&dir);
    let now = Instant::now();
    let written = writing(now, 10, 1_000_000, 1_000_000);

    let verifying = written
        .clone()
        .on_event(now, WVEvent::FinishedWriting { verifying: true })
        .on_event(
            now + Duration::from_secs(2),
            WVEvent::TotalBytes {
                src: 0,
                dest: 400_000,
            },
        );
    let later = now + Duration::from_secs(2);
    let text = draw_progress(&mut state, &verifying, later, true);
    assert!(text.contains("│ Verifying"), "{text}");
    assert!(text.contains("✓ Write   ● Verify   ○ Done"), "{text}");
    assert!(
        text.contains("Verified") && text.contains("400.0 KB / 1.0 MB"),
        "{text}"
    );
    assert!(
        text.contains(" 40%") && text.contains("Verifying… 40%"),
        "{text}"
    );

    let done = verifying.clone().on_event(later, WVEvent::Success);
    let text = draw_progress(&mut state, &done, later + Duration::from_secs(60), true);
    assert!(
        text.contains("│ Done") && text.contains("you can remove the drive"),
        "{text}"
    );
    assert!(text.contains("✓ Write   ✓ Verify   ✓ Done"), "{text}");
    assert!(text.contains("100%"), "{text}");
    assert!(
        text.contains("✓ The image was written and read back correctly."),
        "{text}"
    );
    // The clock stopped when the write finished.
    assert!(text.contains("0:12"), "{text}");
    assert!(text.ends_with(" q quit"), "{text}");

    let failed = written.on_response(now, None);
    let text = draw_progress(&mut state, &failed, now, true);
    assert!(text.contains("│ Failed"), "{text}");
    assert!(
        text.contains("! Failed") && text.contains("! Writing failed"),
        "{text}"
    );
    assert!(
        text.contains("Log file: /tmp/flashburn-1/flashburn.log"),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l.starts_with("│") && l.contains("  Failed  ")),
        "{text}"
    );
}

#[test]
fn quitting_during_a_write_asks_first() {
    let dir = TempDir::populated();
    let mut state = ready(&dir);
    let now = Instant::now();
    let child = writing(now, 10, 1, 4);
    let k = |code| KeyEvent::new(code, KeyModifiers::NONE);

    assert_eq!(
        state.handle_progress_key(k(KeyCode::Char('q')), &child),
        ProgressOutcome::Stay
    );
    assert!(state.progress.quit_modal_is_open());
    let text = draw_progress(&mut state, &child, now, true);
    assert!(text.contains("╭ Stop writing? "), "{text}");
    assert!(text.contains("left half written and unusable"), "{text}");

    // Esc keeps going; other keys do nothing.
    assert_eq!(
        state.handle_progress_key(k(KeyCode::Enter), &child),
        ProgressOutcome::Stay
    );
    assert_eq!(
        state.handle_progress_key(k(KeyCode::Esc), &child),
        ProgressOutcome::Stay
    );
    assert!(!state.progress.quit_modal_is_open());

    // q twice quits; so does Ctrl+C twice.
    state.handle_progress_key(k(KeyCode::Char('q')), &child);
    assert_eq!(
        state.handle_progress_key(k(KeyCode::Char('q')), &child),
        ProgressOutcome::Quit
    );

    // Once the write is over, one key is enough.
    let mut state = ready(&dir);
    let done = child.on_event(now, WVEvent::Success);
    assert_eq!(
        state.handle_progress_key(k(KeyCode::Char('q')), &done),
        ProgressOutcome::Quit
    );
    assert_eq!(
        state.handle_progress_key(
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            &done
        ),
        ProgressOutcome::Quit
    );
}

// ---------------------------------------------------------- Theme, sizes ---

/// One wizard per distinct thing that can be on screen.
fn every_screen(dir: &TempDir) -> Vec<(&'static str, WizardState)> {
    let mut screens = vec![
        ("image", WizardState::new(dir.path().to_owned())),
        ("drive", on_drive(dir, "debian.iso")),
        ("options", on_options(dir, "raspios.img.xz")),
        ("ready", ready(dir)),
        ("confirm", confirming(dir)),
    ];

    let mut typing = WizardState::new(dir.path().to_owned());
    typing.handle_event(ch('/'));
    type_text(&mut typing, "deb");
    screens.push(("image filter", typing));

    let mut all = on_drive(dir, "debian.iso");
    all.handle_event(ch('a'));
    screens.push(("drive, all", all));

    let mut refused = on_options(dir, "debian.iso");
    refused.handle_event(ch('b'));
    screens.push(("burn refused", refused));

    let mut editing = on_options(dir, "debian.iso");
    editing.handle_event(key(KeyCode::Enter));
    type_text(&mut editing, "zz");
    screens.push(("checksum being typed", editing));

    let mut picker = on_options(dir, "debian.iso");
    focus_field(&mut picker, Field::HashFile);
    picker.handle_event(key(KeyCode::Enter));
    screens.push(("checksum file picker", picker));

    let hashing = |update: Option<HashUpdate>| {
        let mut state = on_options(dir, "debian.iso");
        state.handle_event(key(KeyCode::Enter));
        type_text(&mut state, &hex(&sha256(b"nope")));
        state.handle_event(key(KeyCode::Enter));
        state.handle_event(ch('b'));
        if let Some(update) = update {
            state.handle_hash_update(update);
        }
        state
    };
    screens.push((
        "hashing",
        hashing(Some(HashUpdate::Progress { done: 1, total: 3 })),
    ));
    screens.push((
        "mismatch",
        hashing(Some(HashUpdate::Finished(Ok(sha256(b"iso"))))),
    ));
    screens.push((
        "hash failed",
        hashing(Some(HashUpdate::Finished(Err("no".repeat(200))))),
    ));

    let mut burn_focused = ready(dir);
    burn_focused.handle_event(key(KeyCode::BackTab));
    burn_focused.handle_event(key(KeyCode::Tab));
    burn_focused.handle_event(key(KeyCode::Tab));
    screens.push(("burn focused", burn_focused));

    let mut help = on_drive(dir, "debian.iso");
    help.handle_event(ch('?'));
    screens.push(("help", help));

    // The administrator-password pop-up in each of its phases.
    let asking = |typed: &str, wrong_before: bool| {
        let mut state = ready(dir);
        state.begin_escalation("/dev/sdb".into());
        state.password_requested();
        if wrong_before {
            type_text(&mut state, "nope");
            state.handle_event(key(KeyCode::Enter));
            state.take_commands();
            state.password_requested();
        }
        type_text(&mut state, typed);
        state
    };
    screens.push(("password", asking("", false)));
    screens.push(("password typed", asking("hunter2", false)));
    screens.push(("password wrong", asking("", true)));
    let mut checking = asking("hunter2", false);
    checking.handle_event(key(KeyCode::Enter));
    screens.push(("password checking", checking));
    let mut waiting = ready(dir);
    waiting.begin_escalation("/dev/sdb".into());
    for _ in 0..8 {
        waiting.tick();
    }
    screens.push(("waiting for sudo", waiting));

    screens
}

/// The progress states worth drawing.
fn every_progress_state(now: Instant) -> Vec<(&'static str, WVState)> {
    let writing_state = writing(now, 10, 300, 1000);
    let verifying =
        writing(now, 10, 1000, 1000).on_event(now, WVEvent::FinishedWriting { verifying: true });
    vec![
        ("writing", writing_state.clone()),
        ("verifying", verifying.clone()),
        ("done", verifying.on_event(now, WVEvent::Success)),
        ("failed", writing_state.on_response(now, None)),
        ("not started", WVState::initial(now, true, 0)),
    ]
}

/// Draw everything there is at one size and hand every drawn buffer to
/// `check`.
fn for_every_drawing(
    width: u16,
    height: u16,
    mut check: impl FnMut(&str, &ratatui::buffer::Buffer),
) {
    let dir = TempDir::populated();
    for (name, mut state) in every_screen(&dir) {
        let terminal = draw_terminal(&mut state, width, height);
        check(name, terminal.backend().buffer());
    }
    let now = Instant::now();
    for (name, child) in every_progress_state(now) {
        for quit_modal in [false, true] {
            let mut state = ready(&dir);
            if quit_modal {
                state.handle_progress_key(
                    KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
                    &child,
                );
            }
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let info = ProgressInfo {
                hash_verified: true,
                log_path: "/tmp/flashburn.log",
            };
            terminal
                .draw(|f| state.render_progress(f, &child, now, info))
                .unwrap();
            check(name, terminal.backend().buffer());
        }
    }
}

#[test]
fn only_the_terminals_own_palette_is_used() {
    theme::set_color_enabled(true);
    let mut colours_seen = std::collections::BTreeSet::new();
    for (width, height) in [(WIDTH, HEIGHT), MIN_SIZE] {
        for_every_drawing(width, height, |name, buffer| {
            for cell in buffer.content() {
                for colour in [cell.fg, cell.bg] {
                    assert!(
                        theme::is_terminal_palette(colour),
                        "{name}: {colour:?} is not a named ANSI colour"
                    );
                    colours_seen.insert(format!("{colour:?}"));
                }
                // The background is never painted: solid blocks are made
                // with reversed video so the terminal picks the contrast.
                assert_eq!(cell.bg, Color::Reset, "{name}: background painted");
                assert_eq!(cell.underline_color, Color::Reset, "{name}");
            }
        });
    }
    // The palette in use is small and is exactly the documented one.
    let expected: std::collections::BTreeSet<String> = ["Blue", "Green", "Red", "Reset", "Yellow"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(colours_seen, expected);
}

#[test]
fn no_color_uses_attributes_only() {
    theme::set_color_enabled(false);
    let mut attributes = Modifier::empty();
    for_every_drawing(WIDTH, HEIGHT, |name, buffer| {
        for cell in buffer.content() {
            assert_eq!(cell.fg, Color::Reset, "{name}: foreground colour used");
            assert_eq!(cell.bg, Color::Reset, "{name}: background colour used");
            attributes |= cell.modifier;
        }
    });
    // Meaning is still carried, by bold, dim and reversed video.
    assert!(attributes.contains(Modifier::BOLD | Modifier::DIM | Modifier::REVERSED));

    // The selection and the focus are visible without colour.
    let dir = TempDir::populated();
    let mut state = on_drive(&dir, "debian.iso");
    assert!(screen_text(&mut state).contains("> Cruzer Blade"));
    theme::set_color_enabled(true);
}

#[test]
fn nothing_panics_or_overflows_at_any_terminal_size() {
    let dir = TempDir::populated();
    fs::write(dir.path().join(format!("{}.iso", "long".repeat(60))), b"").unwrap();
    fs::write(
        dir.path()
            .join("日本語のファイル名-とても長い名前のディスクイメージ.img"),
        b"",
    )
    .unwrap();
    drop(dir);

    for width in (0..=140)
        .step_by(13)
        .chain([MIN_SIZE.0 - 1, MIN_SIZE.0, 79, 80, 99, 100])
    {
        for height in (0..=45)
            .step_by(7)
            .chain([MIN_SIZE.1 - 1, MIN_SIZE.1, 21, 22, 24])
        {
            for_every_drawing(width, height, |name, buffer| {
                assert_eq!(buffer.area.width, width, "{name}");
            });
        }
    }
}

#[test]
fn too_small_terminal_shows_a_message_and_recovers_on_resize() {
    let dir = TempDir::populated();
    let mut state = confirming(&dir);

    for (width, height) in [(MIN_SIZE.0 - 1, 40), (120, MIN_SIZE.1 - 1), (30, 8)] {
        let lines = draw_at(&mut state, width, height);
        assert!(lines[0].contains("Terminal too small."), "{lines:?}");
        let text = lines.join("\n");
        assert!(
            text.contains(&format!("Need 60x20, have {width}x{height}.")),
            "{text}"
        );
        assert!(!text.contains("Erase"), "{text}");
    }

    // While nothing can be seen, nothing can be done either, except quit.
    for event in [
        ch('y'),
        key(KeyCode::Right),
        key(KeyCode::Enter),
        key(KeyCode::Esc),
        click(5, 5),
    ] {
        state.handle_event(event);
    }
    assert!(state.confirm_is_open());
    assert!(state.take_burn().is_none());
    assert_eq!(state.confirm().unwrap().focus(), ConfirmFocus::Cancel);

    // Growing the terminal brings the screen back as it was.
    let text = draw_at(&mut state, MIN_SIZE.0, MIN_SIZE.1).join("\n");
    assert!(
        text.contains(CONFIRM_TITLE) && text.contains("[ Erase and burn  y ]"),
        "{text}"
    );
    state.handle_event(key(KeyCode::Right));
    assert_eq!(state.confirm().unwrap().focus(), ConfirmFocus::Burn);

    draw_at(&mut state, 10, 3);
    state.handle_event(ch('q'));
    assert!(state.should_quit());
}

#[test]
fn narrow_terminals_get_single_line_cards() {
    let dir = TempDir::populated();
    let (w, h) = MIN_SIZE;

    let mut state = ready(&dir);
    state.handle_event(ch('2'));
    let lines = draw_at(&mut state, w, h);
    let text = lines.join("\n");
    // One line per card and one for the button, above the panel.
    assert!(
        lines[2].starts_with(" ✓ 1  IMAGE  debian.iso · 3 B · ISO"),
        "{}",
        lines[2]
    );
    assert!(
        lines[3].starts_with(" ● 2  DRIVE  Cruzer Blade · /dev/sdb"),
        "{}",
        lines[3]
    );
    assert!(
        lines[4].starts_with(" ✓ 3  OPTIONS  Defaults · No verification"),
        "{}",
        lines[4]
    );
    assert_eq!(
        lines[5].trim_matches(['▐', '▌', ' ']),
        "Burn ↵",
        "{}",
        lines[5]
    );
    assert!(lines[6].starts_with('╭'), "{}", lines[6]);
    assert!(!text.contains("╭ 1  IMAGE"), "{text}");
    assert!(
        text.contains("│ Drive") && text.contains("> Cruzer Blade"),
        "{text}"
    );
    assert!(lines[0].ends_with("? help   q quit"), "{}", lines[0]);

    // The compact cards and button are clickable too.
    state.handle_event(click(10, 2));
    assert_eq!(state.section(), Section::Image);
    state.handle_event(click(10, 5));
    assert!(state.confirm_is_open());
    let text = draw_at(&mut state, w, h).join("\n");
    assert!(
        text.contains(CONFIRM_TITLE) && text.contains("[ Erase and burn  y ]"),
        "{text}"
    );

    // From 80 by 22 the sidebar is shown in full.
    let mut state = ready(&dir);
    let text = draw_at(&mut state, 79, 30).join("\n");
    assert!(!text.contains("╭ 1  IMAGE"), "{text}");
    let text = draw_at(&mut state, 80, 22).join("\n");
    assert!(
        text.contains("╭ 1  IMAGE") && text.contains("╭ 3  OPTIONS"),
        "{text}"
    );
    let text = draw_at(&mut state, 80, 21).join("\n");
    assert!(!text.contains("╭ 1  IMAGE"), "{text}");
}

#[test]
fn everything_essential_fits_in_the_minimum_size() {
    let dir = TempDir::populated();
    let (w, h) = MIN_SIZE;

    let mut image = WizardState::new(dir.path().to_owned());
    image.source.select_by_name(Some("raspios.img.xz".as_ref()));
    let text = draw_at(&mut image, w, h).join("\n");
    assert!(
        text.contains("▌raspios.img.xz") && text.contains("xz image"),
        "{text}"
    );
    assert!(
        text.contains("✓ Disk image compressed with xz/LZMA, 2 B"),
        "{text}"
    );

    let mut drive = on_drive(&dir, "debian.iso");
    let text = draw_at(&mut drive, w, h).join("\n");
    assert!(
        text.contains("> Cruzer Blade") && text.contains("17.2 GB"),
        "{text}"
    );
    assert!(text.contains("1 internal drive hidden"), "{text}");
    assert!(text.contains(&format!("! {ERASE_WARNING}")), "{text}");

    // Options with every row present and a refusal showing.
    let mut options = on_options(&dir, "raspios.img.xz");
    options.handle_event(ch('b'));
    let text = draw_at(&mut options, w, h).join("\n");
    for needle in [
        "Compression",
        "Checksum",
        "Checksum file",
        "Hash is of",
        "Run as root",
        "ask   always   never",
        "! Enter the image's checksum in Options",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }

    // The whole help overlay, frame included.
    let mut help = on_drive(&dir, "debian.iso");
    help.handle_event(ch('?'));
    let lines = draw_at(&mut help, w, h);
    let text = lines.join("\n");
    assert!(
        text.contains("╭ Help ") && text.contains("scroll a list"),
        "{text}"
    );
    assert!(text.contains("quit (Ctrl+C while typing)"), "{text}");
    assert!(text.contains("burn (asks first)"), "{text}");

    // Progress, with the graph left out if there is no room.
    let now = Instant::now();
    let mut state = ready(&dir);
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let info = ProgressInfo {
        hash_verified: true,
        log_path: "/tmp/flashburn.log",
    };
    let child = writing(now, 10, 250, 1000);
    terminal
        .draw(|f| state.render_progress(f, &child, now, info))
        .unwrap();
    let text = screen_lines(&terminal).join("\n");
    for needle in ["Burning… 25%", "● Write", " 25%", "Written", "Elapsed"] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }
}

#[test]
fn long_names_and_paths_are_truncated_with_an_ellipsis() {
    let dir = TempDir::populated();
    let deep = dir.path().join("a-rather-long-directory-name/".repeat(6));
    fs::create_dir_all(&deep).unwrap();
    let long_name = format!("{}.iso", "very-long-image-name-".repeat(8));
    fs::write(deep.join(&long_name), b"0123456789").unwrap();
    fs::write(
        deep.join("日本語のファイル名-とても長い名前のディスクイメージ-その二-さらに長く.img"),
        b"",
    )
    .unwrap();

    let framed = |lines: &[String]| {
        for line in &lines[2..lines.len() - 1] {
            assert_eq!(text_width(line), 80, "{line}");
            assert!(line.ends_with(['│', '╯', '╮']), "{line}");
        }
    };

    let mut state = WizardState::new(deep.clone());
    let lines = draw_at(&mut state, 80, 24);
    let text = lines.join("\n");
    // The path keeps its end, the names their beginning, and the columns to
    // the right of the name stay where they belong.
    assert!(
        text.contains("│ …") && text.contains("/ to filter or type a path"),
        "{text}"
    );
    let row = lines
        .iter()
        .find(|l| l.contains("very-long-image-name-"))
        .unwrap();
    assert!(row.contains("…") && row.contains("10 B ISO image"), "{row}");
    let row = lines.iter().find(|l| l.contains("日本語")).unwrap();
    assert!(row.contains("…") && row.contains("0 B IMG image"), "{row}");
    framed(&lines);

    // The same image all the way to the confirmation.
    state.source.select_by_name(Some(long_name.as_ref()));
    state.handle_event(key(KeyCode::Enter));
    let mut verbose = fake_disk(
        "sdb",
        &"Extremely Verbose Vendor ".repeat(6),
        16,
        Removable::Yes,
    );
    verbose.devnode = "/dev/disk/by-id/usb-Some_Very_Long_Identifier_That_Goes_On-0:0".into();
    state.set_disks(vec![verbose]);
    let lines = draw_at(&mut state, 80, 24);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("│ very-long-image-name-") && l.contains('…'))
    );
    let row = lines
        .iter()
        .find(|l| l.contains("> Extremely Verbose"))
        .unwrap();
    assert!(row.contains("…") && row.contains("17.2 GB │"), "{row}");
    let row = lines.iter().find(|l| l.contains("Goes_On-0:0")).unwrap();
    assert!(row.contains("…") && row.contains("removable │"), "{row}");
    framed(&lines);

    press(
        &mut state,
        &[KeyCode::Enter, KeyCode::Enter, KeyCode::Enter],
    );
    let lines = draw_at(&mut state, 80, 24);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("│ Extremely Verbose") && l.contains('…'))
    );
    framed(&lines);

    state.handle_event(ch('b'));
    assert!(state.confirm_is_open());
    let lines = draw_at(&mut state, 80, 24);
    let text = lines.join("\n");
    assert!(text.contains("│ very-long-image-name-very-long"), "{text}");
    assert!(
        text.contains("│ …") && text.contains("-0:0 · 17.2 GB"),
        "{text}"
    );
    assert!(
        text.contains("[ Cancel  Esc ]  [ Erase and burn  y ]"),
        "{text}"
    );
    framed(&lines);
}

#[test]
fn sizes_use_the_same_units_everywhere() {
    let dir = TempDir::populated();
    fs::write(dir.path().join("one-mebibyte.img"), vec![0u8; 1 << 20]).unwrap();
    let mut state = WizardState::new(dir.path().to_owned());
    state
        .source
        .select_by_name(Some("one-mebibyte.img".as_ref()));

    let text = screen_text(&mut state);
    assert!(text.contains("1.0 MB IMG image"), "{text}");
    assert!(
        text.contains("✓ IMG image, 1.0 MB, not compressed"),
        "{text}"
    );
    state.handle_event(key(KeyCode::Enter));
    state.set_disks(disks());
    let text = screen_text(&mut state);
    assert!(
        text.contains("1.0 MB · IMG") && text.contains("17.2 GB │"),
        "{text}"
    );
    press(
        &mut state,
        &[KeyCode::Enter, KeyCode::Enter, KeyCode::Enter],
    );
    let text = screen_text(&mut state);
    assert!(text.contains("17.2 GB · removable"), "{text}");
    state.handle_event(ch('b'));
    assert!(screen_text(&mut state).contains("/dev/sdb · 17.2 GB"));
}

#[test]
fn question_mark_opens_help_everywhere_and_any_key_closes_it() {
    let dir = TempDir::populated();
    let screens = vec![
        ("image", WizardState::new(dir.path().to_owned())),
        ("drive", on_drive(&dir, "debian.iso")),
        ("options", ready(&dir)),
        ("burn button", {
            let mut state = ready(&dir);
            press(&mut state, &[KeyCode::Up, KeyCode::Up, KeyCode::Tab]);
            state
        }),
        ("hashing", {
            let mut state = on_options(&dir, "debian.iso");
            state.handle_event(key(KeyCode::Enter));
            type_text(&mut state, &hex(&sha256(b"iso")));
            state.handle_event(key(KeyCode::Enter));
            state.handle_event(ch('b'));
            state
        }),
    ];

    for (name, mut state) in screens {
        let before = (state.section(), state.burn_is_focused());
        state.handle_event(ch('?'));
        assert!(state.help_is_open(), "{name}");

        let text = screen_text(&mut state);
        assert!(text.contains("╭ Help "), "{name}:\n{text}");
        assert!(
            text.contains("Keyboard") && text.contains("Mouse"),
            "{name}:\n{text}"
        );
        assert!(text.contains("click twice to burn"), "{name}:\n{text}");
        assert!(text.contains("any key closes help"), "{name}:\n{text}");

        // The key that closes the help does nothing else, not even `q`.
        state.handle_event(ch('q'));
        assert!(!state.help_is_open(), "{name}");
        assert!(!state.should_quit(), "{name}");
        assert_eq!((state.section(), state.burn_is_focused()), before, "{name}");

        // A click closes it too, without clicking through.
        state.handle_event(key(KeyCode::F(1)));
        assert!(state.help_is_open(), "{name}");
        state.handle_event(click(5, 3));
        assert!(!state.help_is_open(), "{name}");
        assert_eq!((state.section(), state.burn_is_focused()), before, "{name}");

        // Ctrl+C still quits with the help open.
        state.handle_event(ch('?'));
        state.handle_event(ctrl('c'));
        assert!(state.should_quit(), "{name}");
    }
}

#[test]
fn while_typing_question_mark_is_text_and_f1_opens_help() {
    let dir = TempDir::populated();

    let mut state = WizardState::new(dir.path().to_owned());
    state.handle_event(ch('/'));
    state.handle_event(ch('?'));
    assert!(!state.help_is_open());
    assert!(screen_text(&mut state).contains("Filter: ?"));
    state.handle_event(key(KeyCode::F(1)));
    assert!(state.help_is_open());
    state.handle_event(key(KeyCode::Esc));
    assert!(!state.help_is_open());
    // The filter being typed is untouched by opening and closing the help.
    assert!(screen_text(&mut state).contains("Filter: ?"));

    // The confirmation swallows `?` rather than open help over it, but F1
    // works.
    let mut state = confirming(&dir);
    state.handle_event(ch('?'));
    assert!(!state.help_is_open());
    state.handle_event(key(KeyCode::F(1)));
    assert!(state.help_is_open());
    state.handle_event(ch('y'));
    assert!(
        state.confirm_is_open(),
        "the key that closes help must not confirm"
    );
    assert!(state.take_burn().is_none());
}

// ------------------------------------------------------------ Event loop ---

#[test]
fn event_loop_runs_the_whole_flow_and_exits_with_a_burn_plan() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
    let mut backend = FakeBackend {
        disks: Some(disks()),
        hash_updates: VecDeque::from([
            HashUpdate::Progress { done: 1, total: 3 },
            HashUpdate::Finished(Ok(sha256(b"iso"))),
        ]),
        ..Default::default()
    };

    let term = |code| WizardEvent::Term(key(code));
    let events = vec![
        term(KeyCode::Enter),     // Drive: choose /dev/sdb
        term(KeyCode::Char('b')), // Options: burn, which starts the hash
        WizardEvent::Tick,        // the hash finishes, the confirmation opens
        WizardEvent::Term(Event::Resize(WIDTH, HEIGHT)),
        term(KeyCode::Right),
        term(KeyCode::Enter), // Erase and burn
        // Never reached: the loop has already ended.
        term(KeyCode::Char('q')),
    ];
    let exit = run_loop(&mut terminal, &mut state, events, &mut backend).unwrap();

    let LoopExit::Burn(plan) = exit else {
        panic!("expected the loop to end with a burn plan, got {exit:?}");
    };
    assert_eq!(plan.workflow.target.name, "sdb");
    assert_eq!(plan.root, UseSudo::Ask);
    assert!(plan.hash_verified);
    assert_eq!(backend.started.len(), 1);
    assert_eq!(backend.cancelled, 0);
    assert!(!state.should_quit());
    assert_eq!(
        state.hash_status,
        Some(HashStatus::Verified(HashAlg::Sha256))
    );
}

#[test]
fn event_loop_waits_for_disks_cancels_hash_and_stops_on_quit() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
    let mut backend = FakeBackend::default();

    // Still loading: Enter has nothing to choose.
    let events = vec![WizardEvent::Term(key(KeyCode::Enter)), WizardEvent::Tick];
    let exit = run_loop(&mut terminal, &mut state, events, &mut backend).unwrap();
    assert_eq!(exit, LoopExit::Quit);
    assert_eq!(state.section(), Section::Drive);
    assert!(
        screen_lines(&terminal)
            .join("\n")
            .contains("Looking for drives")
    );

    backend.disks = Some(disks());
    let term = |code| WizardEvent::Term(key(code));
    let events = vec![
        WizardEvent::Tick,
        term(KeyCode::Enter),
        term(KeyCode::Char('b')), // the hash starts and never finishes
        WizardEvent::Tick,
        term(KeyCode::Esc), // cancel
        WizardEvent::Tick,
        term(KeyCode::Char('q')),
        term(KeyCode::Enter),
    ];
    let exit = run_loop(&mut terminal, &mut state, events, &mut backend).unwrap();
    assert_eq!(exit, LoopExit::Quit);
    assert!(state.should_quit());
    assert_eq!(backend.started.len(), 1);
    assert_eq!(backend.cancelled, 1);
    assert!(state.take_burn().is_none());
}

#[test]
fn event_loop_reports_terminal_errors() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();

    let events = vec![WizardEvent::TermError("gone".into())];
    let err = run_loop(
        &mut terminal,
        &mut state,
        events,
        &mut FakeBackend::default(),
    )
    .unwrap_err();
    assert!(err.to_string().ends_with("gone"), "{err}");
}

// ----------------------------------------------------------------- Docs ---

/// Prints the wizard's screens as plain text, for checking the
/// pictures in `docs/images/` against:
///
/// ```sh
/// cargo test print_screens_for_docs -- --ignored --nocapture
/// ```
///
/// The folder and the drives are made up; everything else is exactly what
/// the wizard draws.
#[test]
#[ignore = "prints documentation material, checks nothing"]
fn print_screens_for_docs() {
    let dir = TempDir::populated();
    for name in ["alpha", "Zeta"] {
        fs::remove_dir_all(dir.path().join(name)).unwrap();
    }
    for name in ["debian.iso", "raspios.img.xz", ".hidden.iso"] {
        fs::remove_file(dir.path().join(name)).unwrap();
    }
    fs::create_dir(dir.path().join("Documents")).unwrap();
    fs::create_dir(dir.path().join("old-images")).unwrap();
    let image = "debian-13.2.0-amd64-netinst.iso";
    let data = vec![7u8; 1 << 16];
    fs::write(dir.path().join(image), &data).unwrap();
    fs::write(
        dir.path().join("raspios-lite-arm64.img.xz"),
        vec![1u8; 1 << 14],
    )
    .unwrap();
    write_sums_file(&dir, "SHA256SUMS", image, &data);

    let (width, height) = (96, 26);
    let show = |title: &str, state: &mut WizardState| {
        println!("=== {title} [{}]", dir.path().display());
        println!("{}", draw_at(state, width, height).join("\n"));
    };

    let mut state = WizardState::new(dir.path().to_owned());
    state.source.select_by_name(Some(image.as_ref()));
    show("image", &mut state);

    state.handle_event(key(KeyCode::Enter));
    state.set_disks(vec![
        fake_disk("sdb", "SanDisk Ultra Fit", 29, Removable::Yes),
        fake_disk("sdc", "Kingston DataTraveler 3.0", 58, Removable::Yes),
        fake_disk("nvme0n1", "Internal SSD", 931, Removable::No),
    ]);
    show("drive", &mut state);

    state.handle_event(key(KeyCode::Enter));
    show("options", &mut state);

    state.handle_event(ch('b'));
    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(&data))));
    show("confirm", &mut state);
    state.handle_event(key(KeyCode::Esc));

    state.begin_escalation("/dev/sdb".into());
    state.password_requested();
    type_text(&mut state, "not shown");
    show("password", &mut state);
    state.end_escalation();

    let now = Instant::now();
    let child = writing(now, 42, 1_800_000_000, 2_900_000_000);
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    let info = ProgressInfo {
        hash_verified: true,
        log_path: "/tmp/flashburn.log",
    };
    terminal
        .draw(|f| state.render_progress(f, &child, now, info))
        .unwrap();
    println!("=== progress [{}]", dir.path().display());
    println!("{}", screen_lines(&terminal).join("\n"));

    state.handle_event(ch('?'));
    show("help", &mut state);

    let mut compact = WizardState::new(dir.path().to_owned());
    compact.source.select_by_name(Some(image.as_ref()));
    println!("=== compact [{}]", dir.path().display());
    println!("{}", draw_at(&mut compact, 64, 20).join("\n"));
}
