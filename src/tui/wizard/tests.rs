//! Navigation and rendering tests for the wizard, driven through ratatui's
//! [`TestBackend`].

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend, style::Color};

use sha2::Digest as _;

use super::{
    LoopExit, WizardBackend, WizardEvent,
    chrome::text_width,
    confirm::{ConfirmFocus, ERASE_WARNING},
    run_loop,
    settings::Field,
    source::{EntryKind, SourceFocus, looks_like_hash_file, looks_like_image},
    state::{Command, HashStatus, HashUpdate, MIN_SIZE, Screen, Verification, WizardState},
    target::TargetFocus,
};
use crate::{
    codec::{compression::CompressionFormat, hash::HashAlg},
    facade::workflow::hash::HashWorkflow,
    tui::{cli::UseSudo, targets::tests::fake_disk},
    util::device::{Removable, Type, WriteTarget},
};

const WIDTH: u16 = 80;
const HEIGHT: u16 = 20;

/// A scratch directory that is deleted when dropped.
struct TempDir(PathBuf);

impl TempDir {
    /// Create a directory holding a typical mix of entries:
    ///
    /// ```text
    /// Zeta/            (directory, sorts after `alpha` only by case)
    /// alpha/inner.img
    /// .hidden.iso
    /// debian.iso       (3 bytes)
    /// notes.txt
    /// raspios.img.xz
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
        state.handle_event(key(KeyCode::Char(c)));
    }
}

fn press(state: &mut WizardState, codes: &[KeyCode]) {
    for code in codes {
        state.handle_event(key(*code));
    }
}

/// Draw the wizard once and return the terminal it was drawn on.
fn draw(state: &mut WizardState) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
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

fn screen_text(state: &mut WizardState) -> String {
    screen_lines(&draw(state)).join("\n")
}

/// Find the screen row containing `needle`.
fn row_of(state: &mut WizardState, needle: &str) -> u16 {
    screen_lines(&draw(state))
        .iter()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} is not on screen")) as u16
}

/// Find the screen column where `needle` starts on `row`.
fn column_of(state: &mut WizardState, row: u16, needle: &str) -> u16 {
    let line = &screen_lines(&draw(state))[row as usize];
    let byte = line.find(needle).expect("needle is on the row");
    line[..byte].chars().count() as u16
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

/// A wizard on the Target step with `debian.iso` picked and disks loaded.
fn on_target(dir: &TempDir) -> WizardState {
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    state.target.set_disks(disks());
    state
}

// ---------------------------------------------------------------- Source ---

#[test]
fn image_detection() {
    for name in ["a.iso", "A.ISO", "b.img", "c.img.xz", "d.raw.zst", "e.gz"] {
        assert!(looks_like_image(name), "{name}");
    }
    for name in ["notes.txt", "Makefile", ".bashrc", "archive.zip"] {
        assert!(!looks_like_image(name), "{name}");
    }
}

#[test]
fn source_lists_directories_first_and_hides_dotfiles() {
    let dir = TempDir::populated();
    let state = WizardState::new(dir.path().to_owned());

    assert_eq!(state.screen, Screen::Source);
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
            EntryKind::Image,
            EntryKind::Other,
            EntryKind::Image
        ]
    );
}

#[test]
fn source_renders_header_list_and_footer() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());
    let terminal = draw(&mut state);
    let lines = screen_lines(&terminal);

    assert!(
        lines[0].contains("1 Source ›") && lines[0].contains("5 Progress"),
        "{}",
        lines[0]
    );
    assert!(lines[2].contains("Select the image to burn"));
    assert!(lines[3].contains("Directory: "));
    assert!(lines.iter().any(|l| l.contains("alpha/")));
    assert!(
        lines
            .iter()
            .any(|l| l.contains("raspios.img.xz") && l.contains("xz image"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("debian.iso") && l.contains("3 B"))
    );
    let footer = lines.last().unwrap();
    assert!(
        footer.contains("Enter open/select") && footer.contains("q quit"),
        "{footer}"
    );

    // Images are highlighted in green, directories in blue, other files are
    // left in the default colour.
    let buffer = terminal.backend().buffer();
    let fg_of = |needle: &str| {
        let y = lines.iter().position(|l| l.contains(needle)).unwrap() as u16;
        let x = lines[y as usize].find(needle).unwrap() as u16;
        buffer[(x, y)].fg
    };
    assert_eq!(fg_of("debian.iso"), Color::Green);
    assert_eq!(fg_of("raspios.img.xz"), Color::Green);
    assert_eq!(fg_of("alpha/"), Color::Blue);
    assert_eq!(fg_of("notes.txt"), Color::Reset);
}

#[test]
fn source_enter_opens_directory_and_backspace_returns_to_it() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    press(&mut state, &[KeyCode::Down, KeyCode::Enter]);
    assert_eq!(state.source.cwd(), dir.path().join("alpha"));
    assert_eq!(names(&state), ["..", "inner.img"]);

    state.handle_event(key(KeyCode::Backspace));
    assert_eq!(state.source.cwd(), dir.path());
    // The directory we came out of is highlighted again.
    assert_eq!(state.source.selected_entry().unwrap().name, "alpha");

    // Esc goes up too, and so does Enter on the `..` row.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.source.cwd(), dir.path().parent().unwrap());
    assert_eq!(state.screen, Screen::Source);
}

#[test]
fn source_vi_keys_move_and_enter_selects_file() {
    let dir = TempDir::populated();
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
    assert_eq!(state.screen, Screen::Target);
    let chosen = state.chosen_source.as_ref().unwrap();
    assert_eq!(chosen.path, dir.path().join("debian.iso"));
    assert_eq!(chosen.size.as_u64(), 3);
}

#[test]
fn source_selection_is_clamped_to_the_list() {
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
fn source_slash_filters_the_list_as_you_type() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(key(KeyCode::Char('/')));
    assert_eq!(state.source.focus(), SourceFocus::Input);
    type_text(&mut state, "IMG");
    assert_eq!(names(&state), ["raspios.img.xz"]);
    assert!(screen_text(&mut state).contains("Filter: IMG"));

    // Enter keeps the filter and returns to the list; Enter again selects.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.source.focus(), SourceFocus::List);
    assert_eq!(names(&state), ["raspios.img.xz"]);
    assert!(screen_text(&mut state).contains("(Esc clears)"));

    // Esc clears the filter before it goes up a directory.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.source.cwd(), dir.path());
    assert_eq!(names(&state).len(), 6);
}

#[test]
fn source_typed_path_opens_directory_or_selects_file() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(key(KeyCode::Char('/')));
    type_text(&mut state, "alpha/");
    assert!(screen_text(&mut state).contains("Go to: alpha/"));
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.source.cwd(), dir.path().join("alpha"));
    assert_eq!(state.source.focus(), SourceFocus::List);

    state.handle_event(key(KeyCode::Char('/')));
    type_text(&mut state, "../nope/x.iso");
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Source);
    assert!(screen_text(&mut state).contains("Go to: "));
    state.handle_event(key(KeyCode::Esc));
    assert!(screen_text(&mut state).contains("No such file or directory"));

    state.handle_event(key(KeyCode::Char('/')));
    type_text(&mut state, &format!("{}/debian.iso", dir.path().display()));
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Target);
    assert_eq!(
        state.chosen_source.unwrap().path,
        dir.path().join("debian.iso")
    );
}

#[test]
fn source_q_is_text_while_typing_but_ctrl_c_always_quits() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(key(KeyCode::Char('/')));
    type_text(&mut state, "q");
    assert!(!state.should_quit());
    assert!(!state.key_hints().contains(&("q", "quit")));

    state.handle_event(ctrl('c'));
    assert!(state.should_quit());
}

#[test]
fn source_dot_toggles_hidden_files() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(key(KeyCode::Char('.')));
    assert!(names(&state).contains(&".hidden.iso".to_owned()));
    state.handle_event(key(KeyCode::Char('.')));
    assert!(!names(&state).contains(&".hidden.iso".to_owned()));
}

#[test]
fn source_tab_moves_between_list_and_text_field() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    state.handle_event(key(KeyCode::Tab));
    assert_eq!(state.source.focus(), SourceFocus::Input);
    state.handle_event(key(KeyCode::BackTab));
    assert_eq!(state.source.focus(), SourceFocus::List);
}

#[test]
fn source_unreadable_start_directory_falls_back_to_root() {
    let mut state = WizardState::new(PathBuf::from("/definitely/not/a/real/dir"));
    assert_eq!(state.source.cwd(), Path::new("/"));
    assert!(screen_text(&mut state).contains("Cannot open /definitely/not/a/real/dir"));
}

#[test]
fn source_mouse_click_selects_then_confirms_and_wheel_scrolls() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    let row = row_of(&mut state, "debian.iso");
    state.handle_event(click(10, row));
    assert_eq!(state.source.selected_entry().unwrap().name, "debian.iso");
    assert_eq!(state.screen, Screen::Source);

    state.handle_event(mouse(MouseEventKind::ScrollUp, 10, row));
    assert_eq!(state.source.selected_entry().unwrap().name, "..");
    state.handle_event(mouse(MouseEventKind::ScrollDown, 10, row));
    assert_eq!(state.source.selected_entry().unwrap().name, "debian.iso");

    // The row is selected again, but not by a click: one click is not
    // enough to open it. It takes two clicks on the row.
    state.handle_event(click(10, row));
    assert_eq!(state.screen, Screen::Source);
    state.handle_event(click(10, row));
    assert_eq!(state.screen, Screen::Target);

    // A key press between two clicks starts the count over.
    let mut state = WizardState::new(dir.path().to_owned());
    let row = row_of(&mut state, "debian.iso");
    state.handle_event(click(10, row));
    press(&mut state, &[KeyCode::Up, KeyCode::Down]);
    state.handle_event(click(10, row));
    assert_eq!(state.screen, Screen::Source);

    // Clicking a directory twice opens it.
    let mut state = WizardState::new(dir.path().to_owned());
    let row = row_of(&mut state, "alpha/");
    state.handle_event(click(5, row));
    state.handle_event(click(5, row));
    assert_eq!(state.source.cwd(), dir.path().join("alpha"));
}

#[test]
fn source_mouse_click_respects_scroll_offset() {
    let dir = TempDir::populated();
    for i in 0..40 {
        fs::write(dir.path().join(format!("file{i:02}.img")), b"").unwrap();
    }
    let mut state = WizardState::new(dir.path().to_owned());

    press(&mut state, &[KeyCode::End]);
    // The list is now scrolled, so screen rows no longer equal list indices.
    let row = row_of(&mut state, "file35.img");
    state.handle_event(click(10, row));
    assert_eq!(state.source.selected_entry().unwrap().name, "file35.img");
}

// ---------------------------------------------------------------- Target ---

#[test]
fn starting_with_an_image_opens_on_target() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("raspios.img.xz")).unwrap();

    assert_eq!(state.screen, Screen::Target);
    let text = screen_text(&mut state);
    assert!(text.contains("raspios.img.xz"), "{text}");
    assert!(text.contains("(2 B, xz/LZMA compressed)"), "{text}");
    assert!(text.contains("Looking for disks"), "{text}");

    // Going back shows the image highlighted in its directory.
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.screen, Screen::Source);
    assert_eq!(state.source.cwd(), dir.path());
    assert_eq!(
        state.source.selected_entry().unwrap().name,
        "raspios.img.xz"
    );

    assert!(WizardState::with_source(&dir.path().join("alpha")).is_err());
}

#[test]
fn target_renders_disks_and_hides_non_removable_until_toggled() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    let text = screen_text(&mut state);
    assert!(text.contains("Select the disk to write to"));
    assert!(
        text.contains("Source: ") && text.contains("debian.iso  (3 B)"),
        "{text}"
    );
    for heading in ["Device", "Model", "Size", "Removable"] {
        assert!(text.contains(heading), "{heading} missing in\n{text}");
    }
    assert!(text.contains("/dev/sdb") && text.contains("Cruzer Blade"));
    assert!(text.contains("/dev/sdc") && text.contains("DataTraveler"));
    assert!(!text.contains("nvme0n1"));
    assert!(text.contains("[ ] Show all disks"));
    assert!(text.contains("Only displaying removable disks."));

    state.handle_event(key(KeyCode::Char('a')));
    assert!(state.target.show_all());
    let text = screen_text(&mut state);
    assert!(text.contains("/dev/nvme0n1") && text.contains("Internal SSD"));
    assert!(text.contains("[x] Show all disks"));
    assert!(text.contains("Proceed with caution!"));
    // The highlight stays on the same disk even though a row appeared above.
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
}

#[test]
fn target_empty_states() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();

    state
        .target
        .set_disks(vec![fake_disk("sda", "Internal", 256, Removable::No)]);
    assert!(screen_text(&mut state).contains("No removable disks found."));

    // Enter with nothing to select must not move on.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Target);
    assert!(state.chosen_target.is_none());

    state.target.set_disks(vec![]);
    state.handle_event(key(KeyCode::Char('a')));
    assert!(screen_text(&mut state).contains("No disks found."));
}

#[test]
fn target_list_follows_hotplug_and_keeps_selection() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    state.handle_event(key(KeyCode::Down));
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");

    // A new stick sorts before the selected one.
    let mut plugged = disks();
    plugged.push(fake_disk("sda", "New Stick", 8, Removable::Yes));
    state.target.set_disks(plugged);
    assert_eq!(state.target.visible_disks().len(), 3);
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");
    assert!(screen_text(&mut state).contains("New Stick"));

    // The selected stick is pulled out; the highlight falls back to a
    // neighbour instead of disappearing.
    state
        .target
        .set_disks(vec![fake_disk("sdb", "Cruzer Blade", 16, Removable::Yes)]);
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
    assert!(!screen_text(&mut state).contains("DataTraveler"));
}

#[test]
fn target_tab_and_space_drive_the_checkbox() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    state.handle_event(key(KeyCode::Tab));
    assert_eq!(state.target.focus(), TargetFocus::ShowAll);
    state.handle_event(key(KeyCode::Char(' ')));
    assert!(state.target.show_all());
    state.handle_event(key(KeyCode::Char(' ')));
    assert!(!state.target.show_all());

    // Enter on the checkbox toggles it rather than selecting a disk.
    state.handle_event(key(KeyCode::Enter));
    assert!(state.target.show_all());
    assert_eq!(state.screen, Screen::Target);

    state.handle_event(key(KeyCode::BackTab));
    assert_eq!(state.target.focus(), TargetFocus::List);
}

#[test]
fn target_enter_leads_to_settings_and_back_keys_return() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    press(&mut state, &[KeyCode::Char('j'), KeyCode::Enter]);
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.chosen_target.as_ref().unwrap().name, "sdc");

    let text = screen_text(&mut state);
    assert!(
        text.contains("/dev/sdc") && text.contains("debian.iso"),
        "{text}"
    );
    assert!(!state.can_visit(Screen::Confirm));
    assert!(!state.can_visit(Screen::Progress));

    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.screen, Screen::Target);
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.screen, Screen::Source);
}

#[test]
fn target_lists_whole_disks_only_plus_pinned_targets() {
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
    state.target.set_disks(all);
    state.handle_event(key(KeyCode::Char('a')));

    let listed: Vec<&str> = state
        .target
        .visible_disks()
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(listed, ["nvme0n1", "sdb", "sdc"]);

    let file = WriteTarget::try_from(dir.path().join("notes.txt").as_path()).unwrap();
    state.target.set_pinned_targets(vec![file.clone()]);
    state.handle_event(key(KeyCode::Char('a')));
    assert_eq!(state.target.visible_disks().last(), Some(&file));
    assert_eq!(state.target.visible_disks().len(), 3);
}

#[test]
fn target_mouse_click_selects_confirms_and_toggles() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    let row = row_of(&mut state, "/dev/sdc");
    state.handle_event(click(20, row));
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");
    assert_eq!(state.screen, Screen::Target);

    let toggle_row = row_of(&mut state, "Show all disks");
    state.handle_event(click(3, toggle_row));
    assert!(state.target.show_all());
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");

    state.handle_event(mouse(MouseEventKind::ScrollUp, 20, row));
    assert_eq!(state.target.selected_disk().unwrap().name, "nvme0n1");
    state.handle_event(mouse(MouseEventKind::ScrollDown, 20, row));
    assert_eq!(state.target.selected_disk().unwrap().name, "sdc");

    let row = row_of(&mut state, "/dev/sdc");
    state.handle_event(click(20, row));
    assert_eq!(state.screen, Screen::Target);
    state.handle_event(click(20, row));
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.chosen_target.unwrap().name, "sdc");
}

#[test]
fn one_click_on_the_preselected_disk_does_not_choose_it() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    // The first disk is highlighted without the user having done anything.
    assert_eq!(state.target.selected_disk().unwrap().name, "sdb");
    let row = row_of(&mut state, "/dev/sdb");
    state.handle_event(click(20, row));
    assert_eq!(state.screen, Screen::Target);
    assert!(state.chosen_target.is_none());

    // A disk appearing between the clicks starts the count over, so a
    // second click cannot land on a row that has just moved.
    let mut plugged = disks();
    plugged.push(fake_disk("sda", "New Stick", 8, Removable::Yes));
    state.target.set_disks(plugged);
    state.handle_event(click(20, row));
    assert_eq!(state.screen, Screen::Target);
    assert!(state.chosen_target.is_none());
}

// ----------------------------------------------------------------- Frame ---

#[test]
fn header_highlights_current_step_and_clicks_navigate_only_to_reachable_steps() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());

    let terminal = draw(&mut state);
    let buffer = terminal.backend().buffer();
    let source_x = column_of(&mut state, 0, "1 Source");
    let target_x = column_of(&mut state, 0, "2 Target");
    let settings_x = column_of(&mut state, 0, "3 Settings");
    let confirm_x = column_of(&mut state, 0, "4 Confirm");
    use ratatui::style::Modifier;
    assert!(buffer[(source_x, 0)].modifier.contains(Modifier::REVERSED));
    assert!(!buffer[(target_x, 0)].modifier.contains(Modifier::REVERSED));
    assert_eq!(buffer[(target_x, 0)].fg, Color::DarkGray);

    // Nothing is picked yet, so later steps cannot be clicked.
    state.handle_event(click(target_x, 0));
    assert_eq!(state.screen, Screen::Source);

    let mut state = on_target(&dir);
    draw(&mut state);
    state.handle_event(click(settings_x, 0));
    assert_eq!(state.screen, Screen::Target);
    state.handle_event(click(source_x, 0));
    assert_eq!(state.screen, Screen::Source);
    draw(&mut state);
    state.handle_event(click(target_x, 0));
    assert_eq!(state.screen, Screen::Target);

    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Settings);
    draw(&mut state);
    state.handle_event(click(confirm_x, 0));
    assert_eq!(state.screen, Screen::Settings);
    state.handle_event(click(target_x, 0));
    assert_eq!(state.screen, Screen::Target);
    draw(&mut state);
    state.handle_event(click(settings_x, 0));
    assert_eq!(state.screen, Screen::Settings);
}

#[test]
fn q_quits_from_every_screen() {
    let dir = TempDir::populated();

    let mut state = WizardState::new(dir.path().to_owned());
    state.handle_event(key(KeyCode::Char('q')));
    assert!(state.should_quit());

    let mut state = on_target(&dir);
    state.handle_event(key(KeyCode::Char('q')));
    assert!(state.should_quit());

    // On Settings the Hash field has the focus, where `q` is text.
    let mut state = on_target(&dir);
    press(&mut state, &[KeyCode::Enter, KeyCode::Char('q')]);
    assert!(!state.should_quit());
    press(&mut state, &[KeyCode::Tab, KeyCode::Char('q')]);
    assert!(state.should_quit());
}

// --------------------------------------------------------- Scripted backend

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

/// A wizard on the Settings step for `image`, with `/dev/sdb` as the target.
fn on_settings(dir: &TempDir, image: &str) -> WizardState {
    let mut state = WizardState::with_source(&dir.path().join(image)).unwrap();
    state.target.set_disks(disks());
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Settings);
    state
}

/// Move the focus to `field` with Tab.
fn focus_field(state: &mut WizardState, field: Field) {
    for _ in 0..10 {
        if state.settings.focus() == field {
            return;
        }
        state.handle_event(key(KeyCode::Tab));
    }
    panic!("{field:?} is not on the form");
}

fn press_next(state: &mut WizardState) {
    focus_field(state, Field::Next);
    state.handle_event(key(KeyCode::Enter));
}

/// A wizard on the Confirm step for `debian.iso`, verification skipped.
fn on_confirm(dir: &TempDir) -> WizardState {
    let mut state = on_settings(dir, "debian.iso");
    state.handle_event(key(KeyCode::Enter)); // empty hash: skip
    press_next(&mut state);
    assert_eq!(state.screen, Screen::Confirm);
    state
}

// -------------------------------------------------------------- Settings ---

#[test]
fn hash_file_name_detection() {
    for name in ["SHA256SUMS", "sha256sum.txt", "image.iso.sha512", "MD5SUMS"] {
        assert!(looks_like_hash_file(name), "{name}");
    }
    for name in ["image.iso", "notes.txt"] {
        assert!(!looks_like_hash_file(name), "{name}");
    }
}

#[test]
fn settings_uses_hash_file_found_next_to_the_image() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_settings(&dir, "debian.iso");

    let found = state.settings.hash_file().expect("hash file is discovered");
    assert_eq!(found.file_name, "SHA256SUMS");
    assert_eq!(found.expected_hash, sha256(b"iso"));
    // Nothing needs deciding, so the focus starts at the top of the form.
    assert_eq!(state.settings.focus(), Field::Compression);

    let text = screen_text(&mut state);
    assert!(text.contains(" Settings "), "{text}");
    assert!(text.contains(&hex(&sha256(b"iso"))), "{text}");
    assert!(text.contains("SHA-256 hash found in SHA256SUMS"), "{text}");
    assert!(text.contains("Hash file   SHA256SUMS"), "{text}");
    assert!(text.contains("auto (detected: not compressed)"), "{text}");
    assert!(text.contains("Become root ‹ ask if needed ›"), "{text}");
    assert!(text.contains("[ Back ]  [ Next ]"), "{text}");
    assert!(text.contains("Target: /dev/sdb"), "{text}");
    // An uncompressed image has nothing to choose under "Hash is of".
    assert!(!text.contains("Hash is of"), "{text}");
}

#[test]
fn settings_finds_per_image_hash_file_too() {
    let dir = TempDir::populated();
    fs::write(
        dir.path().join("debian.iso.sha256"),
        format!("{}  debian.iso\n", hex(&sha256(b"iso"))),
    )
    .unwrap();
    let state = on_settings(&dir, "debian.iso");
    assert_eq!(
        state.settings.hash_file().unwrap().file_name,
        "debian.iso.sha256"
    );
}

#[test]
fn settings_without_hash_file_requires_an_explicit_choice() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");

    assert!(state.settings.hash_file().is_none());
    assert_eq!(state.settings.focus(), Field::Hash);
    let text = screen_text(&mut state);
    assert!(text.contains("leave empty to skip verification"), "{text}");
    assert!(
        text.contains("No hash file found next to the image."),
        "{text}"
    );

    // Next without having decided is refused and points back at the field.
    press_next(&mut state);
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.settings.focus(), Field::Hash);
    assert!(screen_text(&mut state).contains("press Enter on the empty Hash field"));

    // Enter on the empty field is the explicit "skip".
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.focus(), Field::HashFile);
    assert!(screen_text(&mut state).contains("The image will not be verified before writing."));

    press_next(&mut state);
    assert_eq!(state.screen, Screen::Confirm);
    assert_eq!(state.hash_status, Some(HashStatus::Skipped));
    assert!(
        state.take_commands().is_empty(),
        "nothing is hashed when skipping"
    );
    assert!(screen_text(&mut state).contains("not verified (skipped)"));
}

#[test]
fn settings_typed_hash_is_validated_inline() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");

    // Every printable key is text here, including `q`.
    type_text(&mut state, "q!");
    assert!(!state.should_quit());
    assert!(!state.key_hints().contains(&("q", "quit")));
    let text = screen_text(&mut state);
    assert!(
        text.contains("not a hash algorithm, SRI-style hash"),
        "{text}"
    );

    // An invalid hash holds the focus and blocks Next.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.focus(), Field::Hash);
    press_next(&mut state);
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.settings.focus(), Field::Hash);
    assert!(screen_text(&mut state).contains("Fix or clear the hash before continuing."));

    // A digest of the wrong length for the named algorithm says so.
    press(&mut state, &[KeyCode::Backspace, KeyCode::Backspace]);
    type_text(&mut state, "sha256-abcd");
    assert!(screen_text(&mut state).contains("expected a digest of length 32, but got length 2"));

    state.handle_event(key(KeyCode::Delete));
    type_text(&mut state, &hex(&sha256(b"iso")));
    let text = screen_text(&mut state);
    assert!(text.contains("SHA-256 hash"), "{text}");
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.settings.focus(), Field::HashFile);
}

#[test]
fn settings_compression_choice_controls_hash_of_field() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "raspios.img.xz");

    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Xz
    );
    let text = screen_text(&mut state);
    assert!(text.contains("auto (detected: xz/LZMA)"), "{text}");
    assert!(
        text.contains("Hash is of  ‹ the compressed file ›"),
        "{text}"
    );

    focus_field(&mut state, Field::HashOf);
    state.handle_event(key(KeyCode::Right));
    assert!(screen_text(&mut state).contains("‹ the decompressed contents ›"));

    // auto -> none: the image is treated as uncompressed, so the field goes.
    focus_field(&mut state, Field::Compression);
    state.handle_event(key(KeyCode::Right));
    assert_eq!(
        state.settings.effective_compression(),
        CompressionFormat::Identity
    );
    let text = screen_text(&mut state);
    assert!(text.contains("Compression ‹ none ›"), "{text}");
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
}

#[test]
fn settings_root_choice_cycles_and_is_kept_across_images() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");

    focus_field(&mut state, Field::Root);
    assert_eq!(state.settings.root(), UseSudo::Ask);
    state.handle_event(key(KeyCode::Char(' ')));
    assert_eq!(state.settings.root(), UseSudo::Always);
    state.handle_event(key(KeyCode::Right));
    assert_eq!(state.settings.root(), UseSudo::Never);
    assert!(screen_text(&mut state).contains("Become root ‹ never ›"));
    state.handle_event(key(KeyCode::Left));
    assert_eq!(state.settings.root(), UseSudo::Always);
}

#[test]
fn settings_are_kept_for_the_same_image_and_reset_for_another() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");
    type_text(&mut state, "abc");

    // Back to Target and forward again: what was typed is still there.
    press(&mut state, &[KeyCode::Esc, KeyCode::Enter]);
    assert_eq!(state.screen, Screen::Settings);
    assert!(screen_text(&mut state).contains("Hash        abc"));

    // Pick a different image: the form starts over.
    state.handle_event(key(KeyCode::Esc));
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.screen, Screen::Source);
    state.source.select_by_name(Some("raspios.img.xz".as_ref()));
    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]);
    assert_eq!(state.screen, Screen::Settings);
    let text = screen_text(&mut state);
    assert!(!text.contains("Hash        abc"), "{text}");
    assert!(text.contains("leave empty to skip verification"), "{text}");
}

#[test]
fn settings_hash_file_can_be_picked_with_the_browser() {
    let dir = TempDir::populated();
    fs::create_dir(dir.path().join("sums")).unwrap();
    fs::write(
        dir.path().join("sums/release.sha256"),
        format!("{}  debian.iso\n", hex(&sha256(b"iso"))),
    )
    .unwrap();
    let mut state = on_settings(&dir, "debian.iso");

    focus_field(&mut state, Field::HashFile);
    state.handle_event(key(KeyCode::Enter));
    let text = screen_text(&mut state);
    assert!(text.contains(" Select a hash file "), "{text}");
    assert!(text.contains("Hash files are shown in green."), "{text}");

    // `q` does not quit from inside the browser, and Esc only closes it.
    state.handle_event(key(KeyCode::Char('q')));
    assert!(!state.should_quit());
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.screen, Screen::Settings);
    assert!(screen_text(&mut state).contains(" Settings "));

    // A file that does not list the image is rejected with a message.
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(key(KeyCode::Char('/')));
    type_text(&mut state, "notes.txt");
    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]);
    assert!(state.settings.hash_file().is_none());
    assert!(screen_text(&mut state).contains("has no hash for debian.iso."));

    // One that does is used.
    state.handle_event(key(KeyCode::Enter));
    state.handle_event(key(KeyCode::Char('/')));
    type_text(&mut state, "sums/release.sha256");
    state.handle_event(key(KeyCode::Enter));
    let found = state
        .settings
        .hash_file()
        .expect("picked hash file is used");
    assert_eq!(found.file_name, "release.sha256");
    assert!(screen_text(&mut state).contains("SHA-256 hash found in release.sha256"));

    // Delete on the field forgets it again.
    state.handle_event(key(KeyCode::Delete));
    assert!(state.settings.hash_file().is_none());
}

#[test]
fn settings_mouse_focuses_cycles_and_presses_buttons() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");

    let row = row_of(&mut state, "Become root");
    state.handle_event(click(20, row));
    assert_eq!(state.settings.focus(), Field::Root);
    assert_eq!(state.settings.root(), UseSudo::Always);

    let row = row_of(&mut state, "leave empty to skip");
    state.handle_event(click(20, row));
    assert_eq!(state.settings.focus(), Field::Hash);

    // Next is refused until the hash question is settled, also by mouse.
    let row = row_of(&mut state, "[ Next ]");
    let next_x = column_of(&mut state, row, "[ Next ]") + 2;
    let back_x = column_of(&mut state, row, "[ Back ]") + 2;
    state.handle_event(click(next_x, row));
    assert_eq!(state.screen, Screen::Settings);
    state.handle_event(key(KeyCode::Enter));
    let row = row_of(&mut state, "[ Next ]");
    state.handle_event(click(next_x, row));
    assert_eq!(state.screen, Screen::Confirm);

    let mut state = on_settings(&dir, "debian.iso");
    let row = row_of(&mut state, "[ Back ]");
    state.handle_event(click(back_x, row));
    assert_eq!(state.screen, Screen::Target);
}

// ----------------------------------------------------------- Verification ---

#[test]
fn matching_hash_is_verified_before_confirm_and_not_recomputed() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_settings(&dir, "debian.iso");

    press_next(&mut state);
    // Not on Confirm yet: the image is being hashed first.
    assert_eq!(state.screen, Screen::Settings);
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
    assert!(text.contains(" Verifying the image "), "{text}");
    assert!(
        text.contains("Computing the SHA-256 hash of the image: 2 B of 3 B"),
        "{text}"
    );
    assert!(text.contains("Esc cancel"), "{text}");

    // Keys other than cancel and quit do nothing while hashing.
    press(
        &mut state,
        &[KeyCode::Enter, KeyCode::Tab, KeyCode::Char(' ')],
    );
    assert_eq!(state.screen, Screen::Settings);

    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    assert_eq!(state.screen, Screen::Confirm);
    assert_eq!(
        state.hash_status,
        Some(HashStatus::Verified(HashAlg::Sha256))
    );
    assert!(screen_text(&mut state).contains("SHA-256 verified"));

    // Back and forth without changing anything does not hash again.
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Settings);
    press_next(&mut state);
    assert_eq!(state.screen, Screen::Confirm);
    assert!(state.take_commands().is_empty());
}

#[test]
fn compressed_image_hash_of_choice_reaches_the_hasher() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "raspios.img.xz", b"xz");
    let mut state = on_settings(&dir, "raspios.img.xz");

    // Default: the hash is of the compressed file, so hash it as stored.
    press_next(&mut state);
    let [Command::StartHash(workflow)] = &state.take_commands()[..] else {
        panic!("expected one hash to start");
    };
    assert_eq!(workflow.compression, CompressionFormat::Identity);
    state.handle_event(key(KeyCode::Esc));

    focus_field(&mut state, Field::HashOf);
    state.handle_event(key(KeyCode::Right));
    press_next(&mut state);
    let commands = state.take_commands();
    let Some(Command::StartHash(workflow)) = commands.last() else {
        panic!("expected a hash to start");
    };
    assert_eq!(workflow.compression, CompressionFormat::Xz);
}

#[test]
fn mismatching_hash_shows_both_values_and_blocks_confirm() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");
    let wrong = sha256(b"something else");
    type_text(&mut state, &hex(&wrong));
    press_next(&mut state);
    assert_eq!(state.take_commands().len(), 1);

    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    assert_eq!(state.screen, Screen::Settings);
    assert!(matches!(
        state.verification,
        Some(Verification::Mismatch { .. })
    ));
    let text = screen_text(&mut state);
    assert!(text.contains("The SHA-256 hash does not match!"), "{text}");
    assert!(
        text.contains(&format!("Expected: {}", hex(&wrong))),
        "{text}"
    );
    assert!(
        text.contains(&format!("Actual:   {}", hex(&sha256(b"iso")))),
        "{text}"
    );

    // The only way on is back to the form, with the hash field focused.
    for code in [KeyCode::Tab, KeyCode::Right, KeyCode::Char(' ')] {
        state.handle_event(key(code));
        assert!(state.verification.is_some());
    }
    state.handle_event(click(40, 0));
    assert!(state.verification.is_some());
    state.handle_event(key(KeyCode::Enter));
    assert!(state.verification.is_none());
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.settings.focus(), Field::Hash);
    assert!(!state.can_visit(Screen::Confirm));
    assert!(state.hash_status.is_none());

    // Trying again with the same wrong hash runs the check again.
    press_next(&mut state);
    assert_eq!(state.take_commands().len(), 1);
    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    state.handle_event(key(KeyCode::Esc));

    // Clearing the hash and explicitly skipping is the way through.
    press(&mut state, &[KeyCode::Delete, KeyCode::Enter]);
    press_next(&mut state);
    assert_eq!(state.screen, Screen::Confirm);
    assert_eq!(state.hash_status, Some(HashStatus::Skipped));
}

#[test]
fn hash_check_can_be_cancelled_and_late_results_are_ignored() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_settings(&dir, "debian.iso");
    press_next(&mut state);
    state.take_commands();

    state.handle_event(key(KeyCode::Esc));
    assert!(state.verification.is_none());
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.take_commands(), [Command::CancelHash]);

    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(b"iso"))));
    assert_eq!(state.screen, Screen::Settings);
    assert!(state.hash_status.is_none());
}

#[test]
fn hashing_failure_is_reported() {
    let dir = TempDir::populated();
    write_sums_file(&dir, "SHA256SUMS", "debian.iso", b"iso");
    let mut state = on_settings(&dir, "debian.iso");
    press_next(&mut state);

    state.handle_hash_update(HashUpdate::Finished(Err("disk on fire".into())));
    let text = screen_text(&mut state);
    assert!(text.contains("The image could not be hashed."), "{text}");
    assert!(text.contains("disk on fire"), "{text}");
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Settings);
    assert!(state.verification.is_none());
}

// --------------------------------------------------------------- Confirm ---

#[test]
fn confirm_renders_summary_and_erase_warning() {
    let dir = TempDir::populated();
    let mut state = on_confirm(&dir);

    let text = screen_text(&mut state);
    assert!(text.contains(" Confirm "), "{text}");
    assert!(text.contains("debian.iso"), "{text}");
    assert!(text.contains("Size         3 B"), "{text}");
    assert!(text.contains("Compression  no compression"), "{text}");
    assert!(
        text.contains("Hash         not verified (skipped)"),
        "{text}"
    );
    assert!(text.contains("Device       /dev/sdb"), "{text}");
    assert!(text.contains("Model        Cruzer Blade"), "{text}");
    assert!(text.contains("Size         17.2 GB"), "{text}");
    assert!(text.contains(ERASE_WARNING), "{text}");
    assert!(text.contains("[ Back ]  [ Burn ]"), "{text}");
    assert!(text.contains("Enter go back"), "{text}");
}

#[test]
fn burn_is_not_the_default_focus_and_enter_goes_back() {
    let dir = TempDir::populated();
    let mut state = on_confirm(&dir);

    assert_eq!(state.confirm.focus(), ConfirmFocus::Back);
    state.handle_event(key(KeyCode::Enter));
    assert_eq!(state.screen, Screen::Settings);
    assert!(state.take_burn().is_none());

    // Space on the default focus goes back as well.
    press_next(&mut state);
    state.handle_event(key(KeyCode::Char(' ')));
    assert_eq!(state.screen, Screen::Settings);
    assert!(state.take_burn().is_none());

    // Having focused Burn on an earlier visit does not carry over.
    press_next(&mut state);
    state.handle_event(key(KeyCode::Right));
    assert_eq!(state.confirm.focus(), ConfirmFocus::Burn);
    state.handle_event(key(KeyCode::Esc));
    press_next(&mut state);
    assert_eq!(state.confirm.focus(), ConfirmFocus::Back);
    assert!(state.take_burn().is_none());
}

#[test]
fn burn_button_produces_the_same_workflow_the_prompts_build() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "raspios.img.xz");
    state.handle_event(key(KeyCode::Enter)); // skip hash
    focus_field(&mut state, Field::Root);
    state.handle_event(key(KeyCode::Left)); // ask -> never
    press_next(&mut state);

    press(&mut state, &[KeyCode::Tab]);
    assert!(screen_text(&mut state).contains("Enter BURN"));
    state.handle_event(key(KeyCode::Enter));

    let plan = state.take_burn().expect("Burn was pressed");
    assert_eq!(plan.root, UseSudo::Never);
    assert_eq!(plan.workflow.input_file, dir.path().join("raspios.img.xz"));
    assert_eq!(plan.workflow.input_file_size.as_u64(), 2);
    assert_eq!(plan.workflow.compression, CompressionFormat::Xz);
    assert_eq!(plan.workflow.target, disks()[1]);
    // It is handed out once.
    assert!(state.take_burn().is_none());
}

#[test]
fn confirm_mouse_needs_two_clicks_on_burn() {
    let dir = TempDir::populated();
    let mut state = on_confirm(&dir);

    let row = row_of(&mut state, "[ Burn ]");
    let burn_x = column_of(&mut state, row, "[ Burn ]") + 2;
    let back_x = column_of(&mut state, row, "[ Back ]") + 2;

    state.handle_event(click(burn_x, row));
    assert_eq!(state.confirm.focus(), ConfirmFocus::Burn);
    assert!(state.take_burn().is_none(), "the first click only focuses");
    state.handle_event(click(burn_x, row));
    assert!(state.take_burn().is_some());

    let mut state = on_confirm(&dir);
    draw(&mut state);
    state.handle_event(click(back_x, row));
    assert_eq!(state.screen, Screen::Settings);
}

#[test]
fn confirm_refuses_an_image_larger_than_the_target() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    // A "disk" of zero bytes cannot hold the 3-byte image.
    state
        .target
        .set_disks(vec![fake_disk("sdz", "Tiny", 0, Removable::Yes)]);
    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]);
    press_next(&mut state);
    assert_eq!(state.screen, Screen::Confirm);

    let text = screen_text(&mut state);
    assert!(
        text.contains("The image (3 B) is larger than the target (0 B)."),
        "{text}"
    );
    assert!(!text.contains(ERASE_WARNING), "{text}");

    press(&mut state, &[KeyCode::Right, KeyCode::Enter]);
    assert!(state.take_burn().is_none());
    assert_eq!(state.screen, Screen::Confirm);

    let row = row_of(&mut state, "[ Burn ]");
    let burn_x = column_of(&mut state, row, "[ Burn ]") + 2;
    state.handle_event(click(burn_x, row));
    state.handle_event(click(burn_x, row));
    assert!(state.take_burn().is_none());
}

#[test]
fn start_failure_returns_to_confirm_with_the_reason() {
    let dir = TempDir::populated();
    let mut state = on_confirm(&dir);
    press(&mut state, &[KeyCode::Right, KeyCode::Enter]);
    assert!(state.take_burn().is_some());

    state.report_start_failure("Not allowed to escalate".into());
    assert_eq!(state.screen, Screen::Confirm);
    assert_eq!(state.confirm.focus(), ConfirmFocus::Back);
    assert!(screen_text(&mut state).contains("Could not start writing: Not allowed to escalate"));
}

#[test]
fn confirm_cannot_be_reached_from_the_header() {
    let dir = TempDir::populated();
    let mut state = on_settings(&dir, "debian.iso");
    let confirm_x = column_of(&mut state, 0, "4 Confirm");
    let progress_x = column_of(&mut state, 0, "5 Progress");

    state.handle_event(click(confirm_x, 0));
    assert_eq!(state.screen, Screen::Settings);
    state.handle_event(click(progress_x, 0));
    assert_eq!(state.screen, Screen::Settings);

    // From Confirm, earlier steps can be clicked.
    let mut state = on_confirm(&dir);
    let settings_x = column_of(&mut state, 0, "3 Settings");
    state.handle_event(click(settings_x, 0));
    assert_eq!(state.screen, Screen::Settings);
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
        term(KeyCode::Enter),   // Target: pick /dev/sdb
        term(KeyCode::BackTab), // Settings: wrap from Compression to Next
        term(KeyCode::Enter),   // Next: starts the hash
        WizardEvent::Tick,      // hash finishes, Confirm appears
        WizardEvent::Term(Event::Resize(WIDTH, HEIGHT)),
        term(KeyCode::Right),
        term(KeyCode::Enter), // Burn
        // Never reached: the loop has already ended.
        term(KeyCode::Char('q')),
    ];
    let exit = run_loop(&mut terminal, &mut state, events, &mut backend).unwrap();

    let LoopExit::Burn(plan) = exit else {
        panic!("expected the loop to end with a burn plan, got {exit:?}");
    };
    assert_eq!(plan.workflow.target.name, "sdb");
    assert_eq!(plan.root, UseSudo::Ask);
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

    // Still loading: Enter has nothing to select.
    let events = vec![WizardEvent::Term(key(KeyCode::Enter)), WizardEvent::Tick];
    let exit = run_loop(&mut terminal, &mut state, events, &mut backend).unwrap();
    assert_eq!(exit, LoopExit::Quit);
    assert_eq!(state.screen, Screen::Target);
    assert!(
        screen_lines(&terminal)
            .join("\n")
            .contains("Looking for disks")
    );

    backend.disks = Some(disks());
    let term = |code| WizardEvent::Term(key(code));
    let events = vec![
        WizardEvent::Tick,
        term(KeyCode::Enter),
        term(KeyCode::BackTab),
        term(KeyCode::Enter), // hash starts and never finishes
        WizardEvent::Tick,
        term(KeyCode::Esc), // cancel
        WizardEvent::Tick,
        term(KeyCode::Tab), // off the text field, so q quits
        term(KeyCode::Char('q')),
        term(KeyCode::Enter),
    ];
    let exit = run_loop(&mut terminal, &mut state, events, &mut backend).unwrap();
    assert_eq!(exit, LoopExit::Quit);
    assert!(state.should_quit());
    assert_eq!(backend.started.len(), 1);
    assert_eq!(backend.cancelled, 1);
    assert_eq!(state.screen, Screen::Settings);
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

// ------------------------------------------------------- Sizes and help ---

fn draw_at(state: &mut WizardState, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    screen_lines(&terminal)
}

/// One wizard per distinct screen, including the modal ones.
fn every_screen(dir: &TempDir) -> Vec<(&'static str, WizardState)> {
    let mut screens = vec![
        ("source", WizardState::new(dir.path().to_owned())),
        ("target", on_target(dir)),
        ("settings", on_settings(dir, "raspios.img.xz")),
        ("confirm", on_confirm(dir)),
    ];

    let mut typing = WizardState::new(dir.path().to_owned());
    typing.handle_event(key(KeyCode::Char('/')));
    type_text(&mut typing, "deb");
    screens.push(("source filter", typing));

    let mut refused = on_settings(dir, "debian.iso");
    press_next(&mut refused);
    screens.push(("settings with message", refused));

    let mut picker = on_settings(dir, "debian.iso");
    focus_field(&mut picker, Field::HashFile);
    picker.handle_event(key(KeyCode::Enter));
    screens.push(("hash file picker", picker));

    let hashing = |update: Option<HashUpdate>| {
        let mut state = on_settings(dir, "debian.iso");
        type_text(&mut state, &hex(&sha256(b"nope")));
        press_next(&mut state);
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

    let mut failed = on_confirm(dir);
    failed.report_start_failure("Not allowed to escalate".into());
    screens.push(("confirm with error", failed));

    let mut help = on_target(dir);
    help.handle_event(key(KeyCode::Char('?')));
    screens.push(("help", help));

    screens
}

#[test]
fn no_screen_panics_at_any_terminal_size() {
    let dir = TempDir::populated();
    fs::write(dir.path().join(format!("{}.iso", "long".repeat(60))), b"").unwrap();
    fs::write(
        dir.path()
            .join("日本語のファイル名-とても長い名前のディスクイメージ.img"),
        b"",
    )
    .unwrap();

    for (name, mut state) in every_screen(&dir) {
        for width in (0..=130).step_by(9).chain([MIN_SIZE.0 - 1, MIN_SIZE.0, 80]) {
            for height in (0..=40).step_by(5).chain([MIN_SIZE.1 - 1, MIN_SIZE.1, 24]) {
                let lines = draw_at(&mut state, width, height);
                // Nothing may ever be drawn outside the terminal or leave
                // the frame ragged.
                for line in &lines {
                    assert!(
                        text_width(line) <= width as usize,
                        "{name} at {width}x{height}: {line:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn too_small_terminal_shows_a_message_and_recovers_on_resize() {
    let dir = TempDir::populated();
    let mut state = on_confirm(&dir);

    for (width, height) in [(MIN_SIZE.0 - 1, 40), (120, MIN_SIZE.1 - 1), (30, 8)] {
        let lines = draw_at(&mut state, width, height);
        assert!(lines[0].contains("Terminal too small."), "{lines:?}");
        let text = lines.join("\n");
        assert!(
            text.contains(&format!("Need 60x20, have {width}x{height}.")),
            "{text}"
        );
        assert!(!text.contains("Burn"), "{text}");
    }

    // While nothing can be seen, nothing can be done either, except quit.
    press(&mut state, &[KeyCode::Right, KeyCode::Enter, KeyCode::Esc]);
    state.handle_event(click(5, 5));
    assert_eq!(state.screen, Screen::Confirm);
    assert!(state.take_burn().is_none());
    assert_eq!(state.confirm.focus(), ConfirmFocus::Back);

    // Growing the terminal brings the screen back as it was.
    let text = draw_at(&mut state, MIN_SIZE.0, MIN_SIZE.1).join("\n");
    assert!(
        text.contains(" Confirm ") && text.contains("[ Burn ]"),
        "{text}"
    );
    state.handle_event(key(KeyCode::Right));
    assert_eq!(state.confirm.focus(), ConfirmFocus::Burn);

    draw_at(&mut state, 10, 3);
    state.handle_event(key(KeyCode::Char('q')));
    assert!(state.should_quit());
}

#[test]
fn everything_essential_fits_in_the_minimum_size() {
    let dir = TempDir::populated();
    let (w, h) = MIN_SIZE;

    let mut source = WizardState::new(dir.path().to_owned());
    let lines = draw_at(&mut source, w, h);
    assert!(
        lines[0].contains("1 Source") && lines[0].contains("5 Progress"),
        "{}",
        lines[0]
    );
    let footer = lines.last().unwrap();
    // Hints that do not fit are dropped, but never the global ones.
    assert!(
        footer.contains("↑↓ move") && footer.ends_with("? help  q quit"),
        "{footer}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("raspios.img.xz") && l.contains("xz image"))
    );

    let mut target = on_target(&dir);
    target.handle_event(key(KeyCode::Char('a')));
    let text = draw_at(&mut target, w, h).join("\n");
    assert!(
        text.contains("/dev/nvme0n1") && text.contains("Internal SSD"),
        "{text}"
    );
    assert!(
        text.contains("549.8 GB") && text.contains("Removable"),
        "{text}"
    );
    assert!(text.contains("[x] Show all disks"), "{text}");

    // Settings with every optional row present and a message showing.
    let mut settings = on_settings(&dir, "raspios.img.xz");
    press_next(&mut settings);
    let text = draw_at(&mut settings, w, h).join("\n");
    for needle in [
        "Compression",
        "Hash file",
        "Hash is of",
        "Become root",
        "[ Back ]  [ Next ]",
        "Type the image's hash, or press Enter",
    ] {
        assert!(text.contains(needle), "{needle} missing in\n{text}");
    }

    // The whole help overlay, frame included.
    let mut help = on_target(&dir);
    help.handle_event(key(KeyCode::Char('?')));
    let lines = draw_at(&mut help, w, h);
    let text = lines.join("\n");
    assert!(
        text.contains("┌ Help ") && text.contains("└ any key closes "),
        "{text}"
    );
    for needle in [
        "quit (Ctrl+C while typing)",
        "click twice to burn",
        "scroll a list",
    ] {
        let line = lines.iter().find(|l| l.contains(needle));
        assert!(
            line.is_some_and(|l| l.contains(&format!("{needle} "))),
            "{needle}\n{text}"
        );
    }

    let mut confirm = on_confirm(&dir);
    confirm.report_start_failure("Not allowed to escalate".into());
    let text = draw_at(&mut confirm, w, h).join("\n");
    for needle in [
        "Device       /dev/sdb",
        "Size         17.2 GB",
        ERASE_WARNING,
        "[ Back ]  [ Burn ]",
        "Could not start writing: Not allowed to escalate",
    ] {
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
        deep.join("日本語のファイル名-とても長い名前のディスクイメージ-その二.img"),
        b"",
    )
    .unwrap();

    let mut state = WizardState::new(deep.clone());
    let lines = draw_at(&mut state, 80, 20);
    let text = lines.join("\n");
    // The directory keeps its end, the file name its beginning, and the
    // columns to the right of the name stay where they belong.
    assert!(text.contains("Directory: …"), "{text}");
    assert!(
        lines[3].ends_with("a-rather-long-directory-name│"),
        "{}",
        lines[3]
    );
    let row = lines
        .iter()
        .find(|l| l.contains("very-long-image-name-"))
        .unwrap();
    assert!(row.contains("…") && row.contains("10 B image"), "{row}");
    let row = lines.iter().find(|l| l.contains("日本語")).unwrap();
    assert!(row.contains("…") && row.contains("0 B image"), "{row}");

    // The same image all the way to Confirm.
    state.source.select_by_name(Some(long_name.as_ref()));
    state.handle_event(key(KeyCode::Enter));
    let mut long_model = fake_disk(
        "sdb",
        &"Extremely Verbose Vendor ".repeat(6),
        16,
        Removable::Yes,
    );
    long_model.devnode = "/dev/disk/by-id/usb-Some_Very_Long_Identifier-0:0".into();
    state.target.set_disks(vec![long_model]);
    let lines = draw_at(&mut state, 80, 20);
    assert!(
        lines[3].starts_with("│Source: …") && lines[3].ends_with("(10 B)│"),
        "{}",
        lines[3]
    );
    let row = lines
        .iter()
        .find(|l| l.contains("Extremely Verbose"))
        .unwrap();
    assert!(
        row.starts_with("│…") && row.contains("… 17.2 GB") && row.ends_with("yes      │"),
        "{row}"
    );

    press(&mut state, &[KeyCode::Enter, KeyCode::Enter]);
    let lines = draw_at(&mut state, 80, 20);
    assert!(lines[3].starts_with("│Source: …"), "{}", lines[3]);
    // Path and details share the line; both are shortened, neither is lost.
    assert!(
        lines[4].starts_with("│Target: …") && lines[4].contains("Identifier-0:0  (Extremely"),
        "{}",
        lines[4]
    );
    assert!(lines[4].ends_with("…)│"), "{}", lines[4]);
    press_next(&mut state);
    let lines = draw_at(&mut state, 80, 20);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("File         …") && l.ends_with(".iso │")),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Model        Extremely") && l.contains("…")),
        "{lines:#?}"
    );

    // Every body row is still closed by the frame.
    for line in &lines[3..lines.len() - 2] {
        assert!(line.starts_with('│') && line.ends_with('│'), "{line}");
        assert_eq!(text_width(line), 80, "{line}");
    }
}

#[test]
fn sizes_use_the_same_units_on_every_screen() {
    let dir = TempDir::populated();
    fs::write(dir.path().join("one-mebibyte.img"), vec![0u8; 1 << 20]).unwrap();
    let mut state = WizardState::new(dir.path().to_owned());

    let text = screen_text(&mut state);
    assert!(text.contains("1.0 MB image"), "{text}");
    state
        .source
        .select_by_name(Some("one-mebibyte.img".as_ref()));
    state.handle_event(key(KeyCode::Enter));
    state.target.set_disks(disks());
    let text = screen_text(&mut state);
    assert!(
        text.contains("(1.0 MB)") && text.contains("17.2 GB"),
        "{text}"
    );
    state.handle_event(key(KeyCode::Enter));
    let text = screen_text(&mut state);
    assert!(
        text.contains("(1.0 MB)") && text.contains("(Cruzer Blade, 17.2 GB)"),
        "{text}"
    );
    state.handle_event(key(KeyCode::Enter));
    press_next(&mut state);
    let text = screen_text(&mut state);
    assert!(
        text.contains("Size         1.0 MB") && text.contains("Size         17.2 GB"),
        "{text}"
    );
}

#[test]
fn question_mark_opens_help_on_every_screen_and_any_key_closes_it() {
    let dir = TempDir::populated();
    let screens = vec![
        ("source", WizardState::new(dir.path().to_owned())),
        ("target", on_target(&dir)),
        ("confirm", on_confirm(&dir)),
        ("settings", {
            let mut state = on_settings(&dir, "debian.iso");
            state.handle_event(key(KeyCode::Tab)); // off the text field
            state
        }),
        ("hashing", {
            let mut state = on_settings(&dir, "debian.iso");
            type_text(&mut state, &hex(&sha256(b"iso")));
            press_next(&mut state);
            state
        }),
    ];

    for (name, mut state) in screens {
        let before = state.screen;
        assert!(state.key_hints().contains(&("?", "help")), "{name}");
        state.handle_event(key(KeyCode::Char('?')));
        assert!(state.help_is_open(), "{name}");

        let text = screen_text(&mut state);
        assert!(
            text.contains(" Help ") && text.contains("any key closes"),
            "{name}:\n{text}"
        );
        assert!(
            text.contains("Keyboard") && text.contains("Mouse"),
            "{name}:\n{text}"
        );
        assert!(text.contains("click twice to burn"), "{name}:\n{text}");
        assert!(text.contains("any key closes help"), "{name}:\n{text}");

        // The key that closes the help does nothing else, not even `q`.
        state.handle_event(key(KeyCode::Char('q')));
        assert!(!state.help_is_open(), "{name}");
        assert!(!state.should_quit(), "{name}");
        assert_eq!(state.screen, before, "{name}");
        assert!(!screen_text(&mut state).contains(" Help "), "{name}");

        // A click closes it too, without clicking through.
        state.handle_event(key(KeyCode::F(1)));
        assert!(state.help_is_open(), "{name}");
        state.handle_event(click(15, 0));
        assert!(!state.help_is_open(), "{name}");
        assert_eq!(state.screen, before, "{name}");

        // Ctrl+C still quits with the help open.
        state.handle_event(key(KeyCode::Char('?')));
        state.handle_event(ctrl('c'));
        assert!(state.should_quit(), "{name}");
    }
}

#[test]
fn while_typing_question_mark_is_text_and_f1_opens_help() {
    let dir = TempDir::populated();

    let mut state = WizardState::new(dir.path().to_owned());
    state.handle_event(key(KeyCode::Char('/')));
    state.handle_event(key(KeyCode::Char('?')));
    assert!(!state.help_is_open());
    assert!(screen_text(&mut state).contains("Filter: ?"));
    assert_eq!(state.key_hints().last(), Some(&("F1", "help")));
    state.handle_event(key(KeyCode::F(1)));
    assert!(state.help_is_open());
    state.handle_event(key(KeyCode::Esc));
    assert!(!state.help_is_open());
    // The filter being typed is untouched by opening and closing the help.
    assert!(screen_text(&mut state).contains("Filter: ?"));

    let mut state = on_settings(&dir, "debian.iso");
    state.handle_event(key(KeyCode::Char('?')));
    assert!(!state.help_is_open());
    state.handle_event(key(KeyCode::F(1)));
    assert!(state.help_is_open());
}

// ----------------------------------------------------------------- Docs ---

/// Prints the wizard's screens as plain text, for pasting into the README:
///
/// ```sh
/// cargo test print_screens_for_readme -- --ignored --nocapture
/// ```
///
/// The directory and the disks are made up; everything else is exactly what
/// the wizard draws.
#[test]
#[ignore = "prints documentation material, checks nothing"]
fn print_screens_for_readme() {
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

    let show = |title: &str, state: &mut WizardState| {
        println!("=== {title} [{}]", dir.path().display());
        println!("{}", draw_at(state, 80, 22).join("\n"));
    };

    let mut state = WizardState::new(dir.path().to_owned());
    state.source.select_by_name(Some(image.as_ref()));
    show("source", &mut state);

    state.handle_event(key(KeyCode::Enter));
    state.target.set_disks(vec![
        fake_disk("sdb", "SanDisk Ultra Fit", 29, Removable::Yes),
        fake_disk("sdc", "Kingston DataTraveler 3.0", 58, Removable::Yes),
        fake_disk("nvme0n1", "Internal SSD", 931, Removable::No),
    ]);
    show("target", &mut state);

    state.handle_event(key(KeyCode::Enter));
    show("settings", &mut state);

    press_next(&mut state);
    state.handle_hash_update(HashUpdate::Finished(Ok(sha256(&data))));
    show("confirm", &mut state);

    state.handle_event(key(KeyCode::Char('?')));
    show("help", &mut state);
}
