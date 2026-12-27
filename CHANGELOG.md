# Changelog

All notable changes to flashburn are recorded here. flashburn is a fork of
[Caligula](https://github.com/ifd3f/caligula); versions start again at 0.1.0.

## 0.1.0 (2026-12-27)

Forked from Caligula 0.5.0-rc.2. Compared with it:

### Added

- A full-screen wizard that opens when `flashburn` is run without a
  subcommand, or as `flashburn IMAGE` with the image already chosen.
  Everything is on one screen: a sidebar with a card each for Image, Drive and
  Options and the Burn button, and a panel for the section being worked on.
  The sections can be visited in any order.
  - **Image**: a file browser with disk images highlighted, a filter, jumping
    to a typed path, and a description of the highlighted file.
  - **Drive**: one card per drive, following drives being plugged in and
    removed, with a bar for how much of the drive the image takes. Whole
    physical disks only, never partitions or virtual devices, and internal
    drives only on request.
  - **Options**: compression, checksum, checksum file, what the hash is of,
    and root escalation, each mapping onto an existing `burn` option.
  - **Burn**: a dim outline until everything is in order (it says what
    is missing), a solid block when ready, and a box showing progress, "Done"
    or "Failed" during and after a write. It always lines up with the cards. It is refused when an uncompressed image is larger than the
    drive.
  - **Confirmation**: a pop-up naming the drive. Cancel is the default; with
    the mouse, "Erase and burn" needs two clicks.
  - **Progress**: stages, a progress bar, written/speed/time figures and a
    speed graph; a clear end state for success and for failure.
- Automatic use of a hash file found next to the image (`SHA256SUMS`,
  `IMAGE.sha256` and the like). Without one, the user has to type a hash or
  explicitly skip verification.
- The image is checked against its hash before the confirmation, with a
  progress bar and the option to cancel. A mismatch shows both values.
- The wizard asks for the `sudo` password in a pop-up of its own instead of
  leaving the screen for a terminal prompt. It runs `sudo -A` with itself as
  the askpass helper over a private socket; the password is masked, kept in
  memory that is wiped afterwards and never logged. If `sudo` needs no
  password, nothing is asked. With `doas`, `run0` or `su`, or a `sudo` that
  cannot use the pop-up, the screen is handed over for their prompt and
  taken back.
- A run removes its temporary state directory on exit if it is empty.
- Mouse support in the wizard: clicking cards, rows, drives, option values
  and buttons, and scrolling lists with the wheel.
- The wizard uses the terminal's own colours only (default foreground and
  background, named ANSI colours, bold/dim/reversed) and honours `NO_COLOR`.
- A key and mouse reference on `?` (or `F1`).
- On narrow terminals the sidebar collapses to one line per card; below 60 by
  20 a message is shown instead of a broken layout. Long names are truncated
  cleanly and sizes use one unit style.
- When standard input is not a terminal and no subcommand is given, a short
  message pointing to `burn`, with exit status 2.

### Changed

- The project, the binary, its log file and its temporary directory are named
  flashburn. The version is 0.1.0.
- The disk list behind the facade is implemented (it polls once a second).
- ratatui 0.26 → 0.30, crossterm 0.27 → 0.29, inquire 0.7 → 0.9.
- Continuous integration is a single Linux job running cargo build, test and
  clippy.
- Linux is the only supported platform.

### Unchanged

- `flashburn burn` and all of its options behave as `caligula burn` does,
  including its progress view.

### Removed

- The Nix flake, the NixOS VM checks and the Nix-based packaging. The
  Docker-based AUR packaging scripts are kept, renamed, and unused: the AUR
  package `flashburn` is built from source.
- The macOS code inherited from Caligula: the Objective-C disk enumeration
  and its build script, the `osascript` escalation, the `diskutil` unmount
  step and the macOS branches of the device and I/O code.
- The unused `nix` dependency, and `format-bytes`, `bindgen` and `cc`, which
  only the macOS code used.
