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
ratatui's `TestBackend` in `src/tui/wizard/tests.rs`. The plain-text screens
in the README come from one of those tests:

```sh
cargo test print_screens_for_readme -- --ignored --nocapture
```

After changing `--help` output, run `scripts/regenerate_readme.py
target/debug/flashburn` from the repository root.

## Pull request process

Once you've made your changes and have submitted your PR, **please try to ensure all checks pass!** However, if it makes sense to merge something before all checks are green (for example, due to known CI failures), that's fine.

You may merge the PR once you have the sign-off of a maintainer ([@enemyrpg](https://github.com/enemyrpg)), or if you do not have permission to do that, you may request the reviewer to merge it for you.

Other suggestions:
- Update the README.md with details of changes to the user-facing interface. This includes new (non-private) environment variables, useful file locations, CLI flags, and new behaviors.
- Feel free to refactor code, within reason. This project was hacked together in a week, and then several features were hacked on over the following month, and more features were slowly added over the next year, so there are lots of parts of the code that could use some de-crufting.

## Branching and release methodology

We currently use `main` as the primary development branch.

Anything merged into `main` should _ideally_ pass all checks and have a green CI. What's most critical is that things work when a release is made.

Releases are done periodically (though not necessarily with every PR).

### Squashes or merges?

flashburn uses a combination of both.
- Small changes (<200 LoC-ish or less) generally get squashed.
- I prefer to merge larger changes because it's good to track the development history of those changes.
