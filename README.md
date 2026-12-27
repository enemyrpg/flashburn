# flashburn

[![AUR version](https://img.shields.io/aur/version/flashburn)](https://aur.archlinux.org/packages/flashburn)
[![CI](https://github.com/enemyrpg/flashburn/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/enemyrpg/flashburn/actions/workflows/ci.yml)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](./LICENSE)

_flashburn_ is a user-friendly, lightweight terminal tool for writing disk
images to USB sticks and SD cards. Run it, pick an image, pick a drive, press
Burn, and watch it write and verify. **Linux is the only supported platform.**

![flashburn writing an image to a USB stick, with a progress bar and a speed graph](docs/images/writing.png)

> flashburn is a fork of [Caligula](https://github.com/ifd3f/caligula) by
> Astrid Yu; see [Relationship to Caligula](#relationship-to-caligula).

## Install

On Arch Linux, CachyOS and other Arch-based distributions, install
[`flashburn`](https://aur.archlinux.org/packages/flashburn) from the AUR:

```sh
paru -S flashburn      # or: yay -S flashburn
```

or by hand:

```sh
git clone https://aur.archlinux.org/flashburn.git
cd flashburn
makepkg -si
```

The package builds flashburn from source on your machine. On any other
distribution, [build it yourself](#building-from-source).

## Quick start

```sh
flashburn              # open the wizard
flashburn image.iso    # open the wizard with the image already chosen
```

Start it as your normal user; it asks for root itself when the drive requires
it (see [Root access](docs/wizard.md#root-access)).

The wizard is the primary way to use flashburn. It works with the keyboard and
the mouse, needs a terminal of at least 60 by 20 characters, and never writes
anything before you confirm in a pop-up that names the drive.
**[The wizard, screen by screen](docs/wizard.md)** describes every section and
lists all keys. For scripts there is the prompt-based
[`flashburn burn`](#scripting-with-flashburn-burn) command.

## Features

- **A single-screen wizard** with keyboard and mouse support, in your
  terminal's own colours
- **Listing attached drives** as they come and go, with their size and model
- **Decompressing** the image while writing: gz, bz2, xz, lz4 and zst
- **Checking the image against a hash before burning**, found automatically
  when there is a hash file next to the image: md5, sha1, sha224, sha256,
  sha384 and sha512
- **Becoming root when needed** with `sudo` (asked for inside the wizard),
  `doas`, `run0` or `su`
- **A confirmation step that is hard to trigger by accident**
- **Verifying the drive after writing** to make sure it was written correctly
- **A speed graph** while writing and verifying

## Hash verification

When you choose an image, flashburn looks for a hash file in the same folder:

1. a file with one of the usual names – `md5sum.txt`, `md5sums.txt`, `MD5SUM`,
   `MD5SUMS`, and the same four spellings for `sha1`, `sha224`, `sha256`,
   `sha384` and `sha512`;
2. failing that, a file named after the image with the algorithm as an extra
   extension, such as `image.iso.sha256`.

The first of these that contains a line of the form `HASH  IMAGE-FILE-NAME` for
your image wins, and its hash is used automatically. The Options section shows
which file it came from and which algorithm it is.

If no such file is found, Burn stays disabled until you decide. On the Checksum
row, press Enter and type or paste the hash, or press Enter again on the empty
field to skip verification. You can type a plain hex or base64 hash (the
algorithm is worked out from its length) or prefix it with the algorithm, as in
`sha256-…`.

The image is checked against the hash when you press Burn, before you are asked
to confirm. A mismatch shows both values and nothing is written.

For a compressed image the hash is assumed to be that of the compressed file,
which is what download pages publish. Change "Hash is of" if yours is of the
decompressed contents.

## Scripting with `flashburn burn`

`flashburn burn IMAGE` is the prompt-based interface. It asks its questions
one at a time on the normal terminal screen, and every question can be
answered up front with an option, which makes it suitable for scripts. It is
inherited from Caligula and behaves exactly as `caligula burn` does.

```sh
flashburn burn image.iso.gz                                 # ask about everything
flashburn burn image.iso -o /dev/sdX --hash skip --force    # ask nothing
```

Running `flashburn` without a subcommand when standard input is not a terminal
prints a pointer to `burn` and exits with status 2.

<!-- BEGIN GENERATED HELP OUTPUT -->

```
$ flashburn
A lightweight, user-friendly disk imaging tool

Usage: flashburn [IMAGE]
       flashburn burn [OPTIONS] <IMAGE>
       flashburn help [COMMAND]...

Arguments:
  [IMAGE]  Image to preselect in the interactive wizard

Options:
  -h, --help     Print help (see more with '--help')
  -V, --version  Print version

flashburn burn:
A lightweight, user-friendly disk imaging tool
  <IMAGE>                          Input image to burn
  -o <OUT>                         Where to write the output. If not supplied, we will search for possible disks and ask you for where you want to burn
  -z, --compression <COMPRESSION>  What compression format the input file is in [default: ask] [possible values: ask, auto, none, gz, bz2, xz, lz4, zst]
  -s, --hash <HASH>                The hash of the input file. For more information, see long help (--help) [default: ask]
      --hash-file <HASH_FILE>      Where to look for the hash of the input file
      --hash-of <HASH_OF>          Is the hash calculated from the raw file, or the compressed file? [possible values: raw, compressed]
      --show-all-disks             If provided, we will show all disks, removable or not
      --interactive <INTERACTIVE>  If we should run in interactive mode or not [default: auto] [possible values: auto, always, never]
  -f, --force                      If supplied, we will not ask for confirmation before destroying your disk
      --root <ROOT>                If we don't have permissions on the output file, should we try to become root? [default: ask] [possible values: ask, always, never]
  -h, --help                       Print help (see more with '--help')
  -V, --version                    Print version

flashburn help:
Print this message or the help of the given subcommand(s)
  [COMMAND]...  Print help for the subcommand(s)

Run flashburn without a subcommand to open the interactive wizard.
Use `flashburn burn` for prompts and scripting.
```

<!-- END GENERATED HELP OUTPUT -->

## Building from source

You need a stable Rust toolchain with support for the 2024 edition (Rust 1.85
or newer) and a C compiler:

```sh
git clone https://github.com/enemyrpg/flashburn
cd flashburn
cargo build --release
# the binary is at target/release/flashburn
```

Copy the binary to a directory on your `PATH`, for example `~/.local/bin`.

## Relationship to Caligula

flashburn is a fork of [Caligula](https://github.com/ifd3f/caligula) by Astrid
Yu, taken from Caligula's `main` branch at 0.5.0-rc.2 in December 2026. The
engine that decompresses, writes and verifies images is Caligula's, and so is
the `burn` command. flashburn adds the single-screen wizard and its `sudo`
password dialog, and drops macOS support; [CHANGELOG.md](./CHANGELOG.md) lists
the differences in full.

Credit for the original tool goes to its author and contributors. flashburn is
a separate project, so please report flashburn problems
[here](https://github.com/enemyrpg/flashburn/issues) and not to Caligula.

Like Caligula, flashburn is licensed under the [GPL-3.0](./LICENSE).
Contributions are welcome; see [CONTRIBUTING.md](./CONTRIBUTING.md).
