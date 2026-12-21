# flashburn

_flashburn_ is a user-friendly, lightweight terminal tool for writing disk
images to USB sticks and SD cards. Run it, pick an image, pick a disk, confirm,
and watch it write and verify.

> **flashburn is a fork of [Caligula](https://github.com/ifd3f/caligula)** by
> Astrid Yu, and is distributed under the same GPL-3.0 licence. All credit for
> the original tool goes to its author and contributors. Please do not report
> flashburn problems to the Caligula project.

**Linux is the only supported platform.**

## Quick start

```sh
flashburn              # open the wizard
flashburn image.iso    # open the wizard with the image already chosen
```

The wizard is the primary way to use flashburn. It works with the keyboard and
the mouse, needs a terminal of at least 60 by 20 characters, and never writes
anything before you press the Burn button on the last screen. For scripts there
is the prompt-based [`flashburn burn`](#scripting-with-flashburn-burn) command.

## The wizard

The header shows the five steps and where you are. The footer shows the keys
that do something right now. Press `?` at any time for a key and mouse
reference.

The screens below are what flashburn draws, as plain text; the directory and
the disks are examples.

### 1. Source

Browse for the image to burn. Directories come first, and files that look like
disk images (`.iso`, `.img`, `.raw` and so on, or anything compressed with gz,
bz2, xz, lz4 or zst) are shown in green. Any file can be picked, though.

```
 flashburn  1 Source › 2 Target › 3 Settings › 4 Confirm › 5 Progress
────────────────────────────────────────────────────────────────────────────────
┌ Select the image to burn ────────────────────────────────────────────────────┐
│Directory: /home/user/Downloads                                               │
│Name                                                           Size Type      │
│../                                                                 directory │
│Documents/                                                          directory │
│old-images/                                                         directory │
│debian-13.2.0-amd64-netinst.iso                             65.5 KB image     │
│notes.txt                                                       5 B           │
│raspios-lite-arm64.img.xz                                   16.4 KB xz image  │
│SHA256SUMS                                                    179 B           │
│                                                                              │
│6 items. Disk images are shown in green.                                      │
└──────────────────────────────────────────────────────────────────────────────┘
 ↑↓ move  Enter open/select  Bksp up  / path/filter  . hidden    ? help  q quit
```

Press `/` and start typing to filter the list. If what you type contains a `/`
(or starts with `~`) it is treated as a path instead: Enter jumps to that
directory or picks that file.

### 2. Target

Pick the disk to write to. The list updates by itself when you plug a disk in
or pull one out. Only removable disks are listed until you tick "Show all
disks" (`a`), and partitions and virtual devices such as loop and zram devices
are never offered.

```
 flashburn  1 Source › 2 Target › 3 Settings › 4 Confirm › 5 Progress
────────────────────────────────────────────────────────────────────────────────
┌ Select the disk to write to ─────────────────────────────────────────────────┐
│Source: /home/user/Downloads/debian-13.2.0-amd64-netinst.iso  (65.5 KB)       │
│                                                                              │
│Device           Model                                  Size         Removable│
│/dev/sdb         SanDisk Ultra Fit                      31.1 GB      yes      │
│/dev/sdc         Kingston DataTraveler 3.0              62.3 GB      yes      │
│                                                                              │
│[ ] Show all disks  Only displaying removable disks.                          │
└──────────────────────────────────────────────────────────────────────────────┘
 ↑↓ move  Enter select  a all disks  Tab next field  Esc back    ? help  q quit
```

### 3. Settings

Everything here has a sensible default, so most of the time you only look at
the Hash field.

```
 flashburn  1 Source › 2 Target › 3 Settings › 4 Confirm › 5 Progress
────────────────────────────────────────────────────────────────────────────────
┌ Settings ────────────────────────────────────────────────────────────────────┐
│Source: /home/user/Downloads/debian-13.2.0-amd64-netinst.iso  (65.5 KB)       │
│Target: /dev/sdb  (SanDisk Ultra Fit, 31.1 GB)                                │
│                                                                              │
│> Compression ‹ auto (detected: not compressed) ›                             │
│  Hash        07dcb6d11a03624831513672ffdb84d6b1730f54e90aaace444fe3a8ea9b2163│
│              SHA-256 hash found in SHA256SUMS                                │
│  Hash file   SHA256SUMS  (Enter to choose a file)                            │
│  Become root ‹ ask if needed ›                                               │
│                                                                              │
│  [ Back ]  [ Next ]                                                          │
│                                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
 ↑↓ field  ←→ change  Esc back                                   ? help  q quit
```

- **Compression** – `auto` goes by the file name. Change it if the image is
  compressed but not named like it, or the other way round.
- **Hash** – the image's expected hash; see
  [Hash verification](#hash-verification).
- **Hash file** – pick a different file to take the hash from.
- **Hash is of** – shown for compressed images only: whether the hash is of
  the compressed file (the usual case) or of its decompressed contents.
- **Become root** – what to do when the disk is not writable by you: ask
  first, always use sudo/doas/su, or never.

If there is a hash, the image is checked against it when you press Next, with
a progress bar. A mismatch shows both values and does not let you continue
until you correct or clear the hash.

### 4. Confirm

A summary of what is about to happen. The focus starts on **Back**, so pressing
Enter out of habit takes you back, not forward. To burn, move to **Burn** and
press Enter, or click Burn twice.

```
 flashburn  1 Source › 2 Target › 3 Settings › 4 Confirm › 5 Progress
────────────────────────────────────────────────────────────────────────────────
┌ Confirm ─────────────────────────────────────────────────────────────────────┐
│Image                                                                         │
│  File         /home/user/Downloads/debian-13.2.0-amd64-netinst.iso           │
│  Size         65.5 KB                                                        │
│  Compression  no compression                                                 │
│  Hash         SHA-256 verified                                               │
│Target                                                                        │
│  Device       /dev/sdb                                                       │
│  Model        SanDisk Ultra Fit                                              │
│  Size         31.1 GB                                                        │
│                                                                              │
│⚠ ALL DATA ON THE TARGET WILL BE ERASED!                                      │
│                                                                              │
│  [ Back ]  [ Burn ]                                                          │
│                                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
 ←→ choose  Enter go back  Esc back                              ? help  q quit
```

If an uncompressed image is larger than the disk, Burn is disabled.

### 5. Progress

flashburn writes the image and then reads the disk back to verify it, showing
a progress bar, a speed graph and the average speeds. If the disk needed root,
the password prompt appears on the normal terminal screen before this step.
When it says "Done!", press `q` to quit. Quitting while a write is in progress
asks for confirmation first.

### Keys and mouse

| Key | What it does |
| --- | --- |
| `↑` `↓` or `k` `j` | Move in a list or between fields |
| `Enter` | Open a directory, select, or press the focused button |
| `Esc`, `Backspace` | Go back a step (in the file browser: up a directory) |
| `Tab`, `Shift+Tab` | Next / previous field |
| `←` `→`, `Space` | Change a choice, tick a checkbox |
| `/` | File browser: filter the list, or type a path |
| `.` | File browser: show or hide hidden files |
| `a` | Disk list: show all disks |
| `?`, `F1` | Help (`F1` also works while typing) |
| `q`, `Ctrl+C` | Quit (`Ctrl+C` also works while typing) |

| Mouse | What it does |
| --- | --- |
| Click | Select a row, focus a field, change a choice, press a button |
| Second click on a row | Open the directory, or choose the file or disk |
| Click on Burn | The first click only focuses it; the second one burns |
| Click a step in the header | Go back to a step you have completed |
| Wheel | Scroll a list |

```
 flashburn  1 Source › 2 Target › 3 Settings › 4 Confirm › 5 Progress
────────────────┌ Help ────────────────────────────────────────┐────────────────
┌ Confirm ──────│Keyboard                                      │───────────────┐
│Image          │ ↑ ↓  k j        move                         │               │
│  File         │ Enter           open, select, press          │64-netinst.iso │
│  Size         │ Esc  Backspace  back / up a directory        │               │
│  Compression  │ Tab  Shift+Tab  next / previous field        │               │
│  Hash         │ ← →  Space      change a choice              │               │
│Target         │ /               filter files or type a path  │               │
│  Device       │ .               show hidden files            │               │
│  Model        │ a               show all disks               │               │
│  Size         │ ?  F1           help (F1 while typing)       │               │
│               │ q  Ctrl+C       quit (Ctrl+C while typing)   │               │
│⚠ ALL DATA ON T│Mouse                                         │               │
│               │ Click           select, focus, press         │               │
│  [ Back ]  [ B│ Second click    open the selected row        │               │
│               │ Burn button     click twice to burn          │               │
│               │ Step in header  go back to that step         │               │
│               │ Wheel           scroll a list                │               │
│               └ any key closes ──────────────────────────────┘               │
└──────────────────────────────────────────────────────────────────────────────┘
 any key closes help
```

## Hash verification

When you reach Settings, flashburn looks for a hash file in the same directory
as the image:

1. a file with one of the usual names – `md5sum.txt`, `md5sums.txt`, `MD5SUM`,
   `MD5SUMS`, and the same four spellings for `sha1`, `sha224`, `sha256`,
   `sha384` and `sha512`;
2. failing that, a file named after the image with the algorithm as an extra
   extension, such as `image.iso.sha256`.

The first of these that contains a line of the form `HASH  IMAGE-FILE-NAME` for
your image wins, and its hash is used automatically. The Settings screen shows
which file it came from and which algorithm it is.

If no such file is found, the Hash field is focused and you have to decide:
type or paste the hash, or press Enter on the empty field to skip verification.
You can type a plain hex or base64 hash (the algorithm is worked out from its
length) or prefix it with the algorithm, as in `sha256-…`.

For a compressed image the hash is assumed to be that of the compressed file,
which is what download pages publish. Change "Hash is of" if yours is of the
decompressed contents.

## Scripting with `flashburn burn`

`flashburn burn IMAGE` is the prompt-based interface inherited from Caligula.
It asks its questions one at a time on the normal terminal screen, and every
question can be answered up front with an option, which makes it suitable for
scripts. It behaves exactly as it does in Caligula.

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

## Features

- **A full-screen wizard** with keyboard and mouse support
- **Listing attached disks** as they come and go, with their size and model
- **Decompressing** your input file for a variety of formats, including gz,
  bz2, xz, lz4 and zst
- **Validating your input file against a hash before burning**, found
  automatically when there is a hash file next to the image, with support for
  md5, sha1, sha256, and more
- **Running sudo/doas/su** if you forgot to run as `root` earlier
- **A confirmation step that is hard to trigger by accident**
- **Verifying your disk after writing** to make sure it was written correctly
- **Graphs** that show you how fast you're writing

## How to install

flashburn is not packaged anywhere yet. Build it from source with a recent
stable Rust toolchain:

```sh
git clone https://github.com/enemyrpg/flashburn
cd flashburn
cargo build --release
# the binary is at target/release/flashburn
```

### Platform support

flashburn supports **Linux only**. The macOS code paths are inherited from
Caligula and are neither built nor tested in this fork.

The scripts for building an Arch Linux (AUR) package live in
[packaging/aur](./packaging/aur). They are adapted from Caligula and have not
been used to publish a flashburn package yet.

See [CHANGELOG.md](./CHANGELOG.md) for what flashburn adds to Caligula.

## FAQ

_This FAQ is taken from the original Caligula README and is written in the
voice of its author, Astrid Yu. It has only been adapted where the command
name appears._

### Why did you make this?

Because I had to image one too many USB drives and wanted a nice, user-friendly `dd` alternative that wasn't ~~90~~ ~~95~~ **413 MB.**

No really. A certain other tool doing the same exact thing has ballooned to 413 MB now.

```
% unzip balenaEtcher-linux-x64-2.1.4.zip
% du -sh balenaEtcher-linux-x64
413M	balenaEtcher-linux-x64
```

### Why is it called "Caligula"?

There used to be a tool called Nero Burning ROM, so I chose another crazy Roman emperor to name this software after. It's a very uncreative name. I was originally planning on changing it later, but it's stuck.

### Why is `dd` not good enough for you? Do you not know how to use it?

I know how `dd` works. In fact, to prove it, I have written a tutorial on it here, without using any AI.

#### How most people use `dd` to write ISOs to a USB drive or SD card

First, take a hash of your file, just to make sure that it didn't get corrupted in transit or bitrotted while living on your disk, because that happens occasionally. Most people forget to do this step, or are too lazy to. Most tutorials neglect to mention this step as well.

```sh
$ sha256sum some-image-file.iso.gz
```

After you have verified that the hashes match, you can finally unzip your file, if it came zipped.

```sh
$ gunzip some-image-file.iso.gz
```

Once that's done, you can finally start typing out your `dd` command. Using `bs=4M` because someone online recommended it and you forgot why, you type:

```sh
$ dd bs=4M if=some-image-file.iso of=/dev/
```

You get to this point in typing it out before realizing you forgot to consult `lsblk`!

```sh
$ lsblk
```

```
NAME        MAJ:MIN RM   SIZE RO TYPE MOUNTPOINTS
sda           8:0    0   1.8T  0 disk
└─sda1        8:1    0   1.8T  0 part
sdb           8:16   1   3.6G  0 disk
└─sdb1        8:17   1   3.6G  0 part
sdc           8:32   1    60G  0 disk
nvme0n1     259:0    0 931.5G  0 disk
├─nvme0n1p1 259:1    0   550M  0 part /boot
└─nvme0n1p2 259:2    0   931G  0 part
```

You probably want the disk here either called **sdc.** Make sure you _don't confuse it with any of the other disks plugged into your computer, removable or otherwise._ That would be bad, because you might overwrite important data.

```sh
$ dd bs=4M if=some-image-file.iso of=/dev/sdc
```

Pause here _one more time,_ cross referencing what you typed in with the output of `lsblk`, to _double-confirm_ that you are indeed typing in the **correct disk** and not the **wrong disk** so that you don't **nuke any important disks storing important data such as your /home or your OS.**

Then, open a new terminal and type

```sh
$ lsblk
```

again to **triple-confirm** that you are indeed typing in the **correct disk** and not the **wrong disk** so that you don't **nuke any important disks storing important data such as your /home or your OS.** Doing so would **really ruin your day.**

Once you have **quadruple-confirmed** that you are indeed typing in the **correct disk** and not the **wrong disk** so that you don't **nuke any important disks storing important data such as your /home or your OS**, you can hit the enter key and finally actually run `dd`.

```
dd: failed to open '/dev/sdc': Permission denied
```

Of course, you probably forgot to type sudo. Make sure you do that.

```sh
$ sudo dd bs=4M if=some-image-file.iso of=/dev/sdc
```

By default, `dd` does not have any output. If you want to see the progress, you will need to cancel the command and add `status=progress` on.

```sh
^C^C^C
$ sudo dd bs=4M if=some-image-file.iso of=/dev/sdc status=progress
2684354560 bytes (2.7 GB, 2.5 GiB) copied, 1 s, 2.7 GB/s
```

Now, it's finally written!

At this point, it's probably a good idea to verify that the disk was written correctly. I personally don't know the command to do that. Do you know the command to do that? If you ask most pro sysadmins this, could they name the command? If you look at any tutorial online, do they list the command? **The answer to all of these is no, because nobody bothers to do this.**

While `dd` is nice for scripting, after doing this process manually hundreds of times with hundreds of files and tens of drives, why don't you try using a simpler, more user-friendly process?

#### How most people use `flashburn` to write ISOs to a USB drive or SD card

Typically, you would run

```
$ flashburn burn some-image-file.iso.gz
```

and follow prompts in the terminal to allow the computer to fill in the blanks. In general, computers are good at filling in blanks. In fact, that was a big part of why we invented them.

### Why Rust?

Because it's 🚀🚀🚀 BLAZING FAST 🚀🚀🚀 and 💾💾💾 MEMORY SAFE 💾💾💾 and 🦀🦀🦀 CRAB 🦀🦀🦀

On a serious note, I just like the language.

### Why so many other dependencies?

To be fair, Rust doesn't have a very comprehensive standard library, and I only use one or two functions in most of those dependencies. Thanks to dead code elimination, inlining, and other optimizations, they don't end up contributing much to the overall binary size.

### Why do you have to type in `burn`? Will you add other subcommands later?

_(In flashburn you no longer have to: running it without a subcommand opens the
wizard. The answer below is the original author's.)_

Yes. I Eventually™ plan on adding other capabilities, like [Windows install disk support](https://github.com/ifd3f/caligula/issues/14) and [secure disk erasure](https://github.com/ifd3f/caligula/issues/195), and those will end up in their own subcommands.

### Why does it take so long for new things to be added?

I have a full-time job that is not working on Caligula. If you would like to help with this problem, [contributions are appreciated](./CONTRIBUTING.md).
