# Changelog

All notable changes to flashburn are recorded here. flashburn is a fork of
[Caligula](https://github.com/ifd3f/caligula); versions start again at 0.1.0.

## 0.1.0 (unreleased)

Forked from Caligula 0.5.0-rc.2. Compared with it:

### Added

- A full-screen wizard that opens when `flashburn` is run without a
  subcommand, or as `flashburn IMAGE` with the image already chosen. It has
  five steps: Source, Target, Settings, Confirm and Progress.
  - **Source**: a file browser with disk images highlighted, a filter, and
    jumping to a typed path.
  - **Target**: a list of disks that follows disks being plugged in and
    removed. It shows whole physical disks only, never partitions or virtual
    devices, and non-removable disks only on request.
  - **Settings**: compression, expected hash, hash file, what the hash is of,
    and root escalation, each mapping onto an existing `burn` option.
  - **Confirm**: a summary and an erase warning. Burn is never the default
    choice, and it is refused when an uncompressed image is larger than the
    target.
  - **Progress**: the existing write and verify view, under the step header.
- Automatic use of a hash file found next to the image (`SHA256SUMS`,
  `IMAGE.sha256` and the like). Without one, the user has to type a hash or
  explicitly skip verification.
- The image is checked against its hash before the Confirm step, with a
  progress bar and the option to cancel. A mismatch shows both values.
- Mouse support in the wizard: clicking rows, fields, buttons and completed
  steps, and scrolling lists with the wheel.
- A key and mouse reference on `?` (or `F1`).
- A message instead of a broken layout when the terminal is smaller than 60
  by 20, and consistent size units and clean truncation of long names.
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

- `flashburn burn` and all of its options behave as `caligula burn` does.

### Removed

- The Nix flake, the NixOS VM checks and the Nix-based packaging. The
  Docker-based AUR packaging scripts are kept, renamed, and untested.
- The unused `nix` dependency. `format-bytes` is now only pulled in on macOS,
  where the inherited (unsupported) code uses it.
