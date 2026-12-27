# How to contribute

Thank you for your interest in contributing!

Development of flashburn is done around the [GitHub repository](https://github.com/enemyrpg/flashburn). When contributing to the repository, if the change is relatively trivial, feel free to submit a pull request directly without opening an issue. However, for anything that may require larger changes, please first discuss the change you wish to make by [creating an issue](https://github.com/enemyrpg/flashburn/issues/new/choose).

## Developer environment

This is a standard Cargo project, so the usual Rust tooling is all you need:

```sh
cargo build
cargo test
cargo clippy --all-targets
```

To perform linting checks locally, you can run `scripts/lint.sh`. It needs [taplo](https://taplo.tamasfe.dev/) and a nightly `rustfmt`.

### Trying the wizard without a real disk

Debug builds (plain `cargo build` / `cargo run`) understand two environment
variables that release builds ignore:

- `FLASHBURN_DEV_FILE_TARGET=/path/to/file` adds that file to the wizard's
  list of targets, so the whole flow, including the write and the
  verification, can be run against a scratch file. The path must be an
  existing regular file; device nodes are refused.

  ```sh
  truncate -s 0 /tmp/target.img
  FLASHBURN_DEV_FILE_TARGET=/tmp/target.img cargo run -- some-image.iso
  ```

- `FLASHBURN_DEV_PANIC=1` makes the wizard panic right after its first draw,
  to check that a panic gives the terminal back (alternate screen, mouse
  capture and raw mode all off).

The wizard's screens are pure functions of its state and are tested against
ratatui's `TestBackend` in `src/tui/wizard/tests.rs`. The pictures in
`docs/images/` are drawn from that state too, with made-up files, drives and
speeds. Never use pictures that show a real user name, host name or drive.

One of the tests prints the same kind of screens as plain text, which helps to
see whether the pictures are out of date:

```sh
cargo test print_screens_for_docs -- --ignored --nocapture
```

After changing `--help` output, run `scripts/regenerate_readme.py
target/debug/flashburn` from the repository root.

## Pull request process

Once you've made your changes and have submitted your PR, **please try to ensure all checks pass!** However, if it makes sense to merge something before all checks are green (for example, due to known CI failures), that's fine.

You may merge the PR once you have the sign-off of a maintainer ([@enemyrpg](https://github.com/enemyrpg)), or if you do not have permission to do that, you may request the reviewer to merge it for you.

Other suggestions:
- Update the README.md, and docs/wizard.md for the wizard, with details of changes to the user-facing interface. This includes new (non-private) environment variables, useful file locations, CLI flags, and new behaviors.
- Feel free to refactor code, within reason. Keep in mind that changes to code shared with Caligula make later merges from upstream harder (see [Keeping up with Caligula](#keeping-up-with-caligula)); a fix that also applies to Caligula is best proposed there as well.

## Branching and release methodology

We currently use `main` as the primary development branch.

Anything merged into `main` should _ideally_ pass all checks and have a green CI. What's most critical is that things work when a release is made.

Releases are done periodically (though not necessarily with every PR).

### Squashes or merges?

flashburn uses a combination of both.
- Small changes (<200 LoC-ish or less) generally get squashed.
- Larger changes are merged, because it's good to keep their development history.

## Keeping up with Caligula

flashburn is a fork of [Caligula](https://github.com/ifd3f/caligula) and shares its history, so upstream changes are brought in with ordinary merges. This is a maintainer task.

One-time setup of the `upstream` remote, fetch-only and without Caligula's `v0.x` tags (flashburn has its own version numbers):

```sh
git remote add upstream https://github.com/ifd3f/caligula.git
git remote set-url --push upstream DISABLED
git config remote.upstream.tagOpt --no-tags
```

To see what upstream has added, and to merge it:

```sh
git fetch upstream --no-tags
git log --oneline --no-merges main..upstream/main

git switch -c sync-caligula main
git merge upstream/main
# resolve conflicts, then:
cargo test
cargo clippy --all-targets
```

Then merge the branch into `main` with a merge commit, as for any larger change.

- **Merge, never rebase or squash.** A merge commit records which upstream commit flashburn is up to date with, so the next merge only has to deal with what is new. Rebasing or squashing loses that and brings the same conflicts back every time.
- Expect conflicts where flashburn has changed inherited code: `src/main.rs`, `src/facade/` and `src/tui/simple_ui/`, as well as `Cargo.toml`, `Cargo.lock` and `README.md`.
- Upstream changes to files flashburn has deleted show up as modify/delete conflicts. Keep them deleted with `git rm <path>`. This applies to the Nix flake and checks, the macOS CI, Caligula's README images, and the macOS code: `native/darwin/`, `build.rs`, `src/native.rs` and `src/facade/escalation/darwin.rs`.
- flashburn has also removed the `#[cfg(target_os = "macos")]` branches from files it shares with Caligula (`src/util/device.rs`, `src/util/legacy_io/`, `src/herder_daemon/writer_process.rs`, `src/facade/escalation/mod.rs`) and the macOS-only dependencies from `Cargo.toml`. If a merge brings macOS branches or dependencies back, remove them again; the `#[cfg(target_os = "linux")]` attributes are kept on purpose so these files stay close to upstream.
- Upstream uses the name `caligula` throughout. After a merge, search for new occurrences in code, messages and file names that should say `flashburn`.
- Try the wizard and `flashburn burn` against a scratch file (see above) before merging to `main`, and note the upstream commit or version in `CHANGELOG.md`.
