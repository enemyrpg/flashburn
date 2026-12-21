//! Navigation and rendering tests for the wizard, driven through ratatui's
//! [`TestBackend`].

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend, style::Color};

use super::{
    WizardEvent, run_loop,
    settings::PLACEHOLDER_TITLE,
    source::{EntryKind, SourceFocus, looks_like_image},
    state::{Screen, WizardState},
    target::TargetFocus,
};
use crate::{
    tui::targets::tests::fake_disk,
    util::device::{Removable, WriteTarget},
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
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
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
            .any(|l| l.contains("raspios.img.xz") && l.contains("xz/LZMA image"))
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

    // A second click on the selected row confirms it.
    state.handle_event(click(10, row));
    assert_eq!(state.screen, Screen::Target);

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
fn target_enter_leads_to_settings_placeholder_which_cannot_proceed() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);

    press(&mut state, &[KeyCode::Char('j'), KeyCode::Enter]);
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.chosen_target.as_ref().unwrap().name, "sdc");

    let text = screen_text(&mut state);
    assert!(text.contains(PLACEHOLDER_TITLE.trim()), "{text}");
    assert!(text.contains("PLACEHOLDER"));
    assert!(text.contains("/dev/sdc") && text.contains("debian.iso"));

    // Nothing leads past the placeholder.
    for code in [
        KeyCode::Enter,
        KeyCode::Char(' '),
        KeyCode::Tab,
        KeyCode::Right,
    ] {
        state.handle_event(key(code));
        assert_eq!(state.screen, Screen::Settings);
    }
    assert!(!state.can_visit(Screen::Confirm));
    assert!(!state.can_visit(Screen::Progress));

    state.handle_event(key(KeyCode::Backspace));
    assert_eq!(state.screen, Screen::Target);
    state.handle_event(key(KeyCode::Esc));
    assert_eq!(state.screen, Screen::Source);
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
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.chosen_target.unwrap().name, "sdc");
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

    let mut state = on_target(&dir);
    press(&mut state, &[KeyCode::Enter, KeyCode::Char('q')]);
    assert!(state.should_quit());
}

#[test]
fn tiny_terminal_shows_a_message_instead_of_panicking() {
    let dir = TempDir::populated();
    let mut state = on_target(&dir);
    for (w, h) in [(1, 1), (20, 5), (39, 30), (80, 9), (40, 10)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| state.render(f)).unwrap();
        state.screen = Screen::Source;
        terminal.draw(|f| state.render(f)).unwrap();
        state.screen = Screen::Target;
    }
    let mut terminal = Terminal::new(TestBackend::new(30, 8)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    assert!(screen_lines(&terminal)[0].contains("Terminal too small."));
}

#[test]
fn event_loop_draws_polls_disks_and_stops_on_quit() {
    let dir = TempDir::populated();
    let mut state = WizardState::with_source(&dir.path().join("debian.iso")).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();

    // The disk list is "loading" for the first two polls, then appears.
    let mut polls = 0;
    let poll_disks = || {
        polls += 1;
        (polls > 2).then(disks)
    };

    let events = vec![
        WizardEvent::Tick,
        WizardEvent::Tick,
        WizardEvent::Term(key(KeyCode::Down)),
        WizardEvent::Term(key(KeyCode::Enter)),
        WizardEvent::Term(Event::Resize(WIDTH, HEIGHT)),
        WizardEvent::Term(key(KeyCode::Char('q'))),
        // Never reached: the loop has already stopped.
        WizardEvent::Term(key(KeyCode::Esc)),
    ];
    run_loop(&mut terminal, &mut state, events, poll_disks).unwrap();

    assert!(state.should_quit());
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(state.chosen_target.as_ref().unwrap().name, "sdc");
    assert!(screen_lines(&terminal).join("\n").contains("PLACEHOLDER"));
}

#[test]
fn event_loop_reports_terminal_errors() {
    let dir = TempDir::populated();
    let mut state = WizardState::new(dir.path().to_owned());
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();

    let events = vec![WizardEvent::TermError("gone".into())];
    let err = run_loop(&mut terminal, &mut state, events, || None).unwrap_err();
    assert!(err.to_string().ends_with("gone"), "{err}");
}
