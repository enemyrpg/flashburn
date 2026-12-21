# flashburn

_flashburn_ is a user-friendly, lightweight terminal tool for writing disk
images to USB sticks and SD cards. Run it, pick an image, pick a drive, press
Burn, and watch it write and verify.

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
anything before you confirm in a pop-up that names the drive. For scripts there
is the prompt-based [`flashburn burn`](#scripting-with-flashburn-burn) command.

## The wizard

Everything is on one screen. The sidebar on the left has a card for each of
the three things you decide – **Image**, **Drive** and **Options** – and the
**Burn** button. Each card shows what is chosen and a mark: `●` for the
section you are in, `✓` once its choice is made, `○` if not yet. The panel on
the right shows the section you are in, and the bottom line shows the keys
that do something right now.

Choosing an image moves you on to Drive, and choosing a drive to Options, but
you can visit the sections in any order with `Tab` or by clicking a card.
Burn is a dim outline until all three are in order; pressing it anyway
tells you what is missing and takes you there. Once everything is in place it
turns into a solid block whose edges follow the cards' border lines. During a write it becomes a box showing the
progress, and ends green with "Done" or red with "Failed".

The screens below are what flashburn draws, as plain text. The folder and the
drives are examples, and what plain text cannot show is described underneath.

### Image

```
 flashburn 0.1.0                                                                ? help   q quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ● ╮ ╭─────────────────────────────────────────────────────────────────╮
│ Choose an image          │ │ Image                                                   6 items │
│ /home/user/Downloads     │ │ ╭─────────────────────────────────────────────────────────────╮ │
╰──────────────────────────╯ │ │ /home/user/Downloads             / to filter or type a path │ │
╭ 2  DRIVE ───────────── ○ ╮ │ ╰─────────────────────────────────────────────────────────────╯ │
│ Not selected             │ │  ../                                                 folder     │
│ Looking for drives…      │ │  Documents/                                          folder     │
╰──────────────────────────╯ │  old-images/                                         folder     │
╭ 3  OPTIONS ─────────── ○ ╮ │ ▌debian-13.2.0-amd64-netinst.iso             65.5 KB ISO image  │
│ Defaults                 │ │  notes.txt                                       5 B            │
│ Checksum, compression, … │ │  raspios-lite-arm64.img.xz                   16.4 KB xz image   │
╰──────────────────────────╯ │  SHA256SUMS                                    179 B hash file  │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
╭──────────────────────────╮ │ ─────────────────────────────────────────────────────────────── │
│           Burn           │ │ ✓ ISO image, 65.5 KB, not compressed                            │
╰──────────────────────────╯ │ ✓ SHA-256 found in SHA256SUMS, verified before writing          │
                             ╰─────────────────────────────────────────────────────────────────╯
 ↑↓ move   Enter open/select   Bksp up   / filter/path   . hidden   Tab section   b burn
```

Folders come first and are blue; files that look like disk images (`.iso`,
`.img`, `.raw` and so on, or anything compressed with gz, bz2, xz, lz4 or zst)
are green; everything else is dim, but can still be picked. The lines at the
bottom say what flashburn knows about the highlighted file, including whether
a checksum for it was found.

Press `/` and start typing to filter the list. If what you type contains a `/`
(or starts with `~`) it is treated as a path instead: Enter jumps to that
folder or picks that file.

### Drive

```
 flashburn 0.1.0                                                                ? help   q quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ✓ ╮ ╭─────────────────────────────────────────────────────────────────╮
│ debian-13.2.0-amd64-net… │ │ Drive                                                  2 drives │
│ 65.5 KB · ISO · SHA-256  │ │ ╭─────────────────────────────────────────────────────────────╮ │
╰──────────────────────────╯ │ │ > SanDisk Ultra Fit                                 31.1 GB │ │
╭ 2  DRIVE ───────────── ● ╮ │ │   /dev/sdb                                        removable │ │
│ Not selected             │ │ │   ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ image uses <1%   │ │
│ 2 drives available       │ │ ╰─────────────────────────────────────────────────────────────╯ │
╰──────────────────────────╯ │ ╭─────────────────────────────────────────────────────────────╮ │
╭ 3  OPTIONS ─────────── ✓ ╮ │ │   Kingston DataTraveler 3.0                         62.3 GB │ │
│ Defaults                 │ │ │   /dev/sdc                                        removable │ │
│ SHA-256 from SHA256SUMS  │ │ │   ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ image uses <1%   │ │
╰──────────────────────────╯ │ ╰─────────────────────────────────────────────────────────────╯ │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │ ╭─────────────────────────────────────────────────────────────╮ │
                             │ │ 1 internal drive hidden · press a to show                   │ │
╭──────────────────────────╮ │ ╰─────────────────────────────────────────────────────────────╯ │
│           Burn           │ │ ─────────────────────────────────────────────────────────────── │
╰──────────────────────────╯ │ ! Burning erases everything on the chosen drive.                │
                             ╰─────────────────────────────────────────────────────────────────╯
 ↑↓ move   Enter choose   a all drives   Tab section   b burn
```

One card per drive, with its model, size and device path, and a bar showing
how much of it the image will take. The list updates by itself when you plug a
drive in or pull one out. Only removable drives are listed until you press
`a`; partitions and virtual devices such as loop and zram devices are never
offered. If the image is larger than a drive, its card says so and Burn is
refused.

### Options

```
 flashburn 0.1.0                                                                ? help   q quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ✓ ╮ ╭─────────────────────────────────────────────────────────────────╮
│ debian-13.2.0-amd64-net… │ │ Options                   the defaults are fine for most images │
│ 65.5 KB · ISO · SHA-256  │ │ > Compression          auto   none   gz   bz2   xz   lz4   zst  │
╰──────────────────────────╯ │   auto goes by the file name: not compressed.                   │
╭ 2  DRIVE ───────────── ✓ ╮ │                                                                 │
│ SanDisk Ultra Fit · /de… │ │   Checksum                            SHA-256 07dcb6d1…ea9b2163 │
│ 31.1 GB · removable      │ │   From SHA256SUMS next to the image. Enter to change or clear.  │
╰──────────────────────────╯ │                                                                 │
╭ 3  OPTIONS ─────────── ● ╮ │   Checksum file                                      SHA256SUMS │
│ Defaults                 │ │   Enter to pick a file that lists the image's checksum.         │
│ SHA-256 from SHA256SUMS  │ │                                                                 │
╰──────────────────────────╯ │   Run as root                             ask   always   never  │
                             │   What to do if you are not allowed to write to the drive.      │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
▗▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖ │                                                                 │
▐          Burn ↵          ▌ │                                                                 │
▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▘ │                                                                 │
                             ╰─────────────────────────────────────────────────────────────────╯
 ↑↓ option   ←→ change   Tab section   b burn
```

Everything here has a sensible default. The chosen value of each row is shown
as a solid block.

- **Compression** – `auto` goes by the file name. Change it if the image is
  compressed but not named like it, or the other way round.
- **Checksum** – the image's expected hash; see
  [Hash verification](#hash-verification). Enter lets you type one, or skip.
- **Checksum file** – pick a different file to take the hash from.
- **Hash is of** – shown for compressed images only: whether the hash is of
  the compressed file (the usual case) or of its decompressed contents.
- **Run as root** – what to do when the drive is not writable by you; see
  [Root access](#root-access).

### Burn

Press `b`, or Enter on the Burn button, or click it. If there is a checksum,
the image is checked against it first, with a progress bar you can cancel.
Then flashburn asks:

```
 flashburn 0.1.0                                                                ? help   q quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ✓ ╮ ╭─────────────────────────────────────────────────────────────────╮
│ debian-13.2.0-amd64-net… │ │ Options                   the defaults are fine for most images │
│ 65.5 KB · ISO · SHA-256  │ │ > Compression          auto   none   gz   bz2   xz   lz4   zst  │
╰──────────────────────────╯ │   auto goes by the file name: not compressed.                   │
╭ 2  DRIVE ──────╭ Erase this drive? ─────────────────────────────────────────╮                │
│ SanDisk Ultra F│                                                            │dcb6d1…ea9b2163 │
│ 31.1 GB · remov│ SanDisk Ultra Fit                                          │ange or clear.  │
╰────────────────│ /dev/sdb · 31.1 GB                                         │                │
╭ 3  OPTIONS ────│                                                            │     SHA256SUMS │
│ Defaults       │ All data on it will be replaced by                         │ecksum.         │
│ SHA-256 from SH│ debian-13.2.0-amd64-netinst.iso                            │                │
╰────────────────│ This cannot be undone.                                     │always   never  │
                 │ ✓ Image verified (SHA-256).                                │the drive.      │
                 │                                                            │                │
                 │                                                            │                │
                 │ [ Cancel  Esc ]  [ Erase and burn  y ]                     │                │
                 ╰────────────────────────────────────────────────────────────╯                │
                             │                                                                 │
                             │                                                                 │
▗▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖ │                                                                 │
▐          Burn ↵          ▌ │                                                                 │
▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▘ │                                                                 │
                             ╰─────────────────────────────────────────────────────────────────╯
 Esc cancel   y erase and burn   ←→ choose   Enter cancel
```

**Cancel** has the focus, so pressing Enter out of habit cancels. To go ahead,
press `y`, or move to **Erase and burn** and press Enter, or click it twice –
the first click only focuses it.

### Root access

Writing to a drive usually needs root, and flashburn is meant to be started as
your normal user. What happens after you confirm depends on **Run as root**:

With **ask** or **always**, flashburn uses `sudo` and stays on its own screen.
If `sudo` needs no password (it is configured that way, or you authenticated a
moment ago) the write simply starts. Otherwise a pop-up asks for it:

```
 flashburn 0.1.0                                                                    Ctrl+C quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ✓ ╮ ╭─────────────────────────────────────────────────────────────────╮
│ debian-13.2.0-amd64-net… │ │ Options                   the defaults are fine for most images │
│ 65.5 KB · ISO · SHA-256  │ │ > Compression          auto   none   gz   bz2   xz   lz4   zst  │
╰──────────────────────────╯ │   auto goes by the file name: not compressed.                   │
╭ 2  DRIVE ───────────── ✓ ╮ │                                                                 │
│ SanDisk Ultra Fit · /de… │ │   Checksum                            SHA-256 07dcb6d1…ea9b2163 │
│ 31.1 GB · remova╭ Administrator password ──────────────────────────────────╮hange or clear.  │
╰─────────────────│                                                          │                 │
╭ 3  OPTIONS ─────│ sudo needs your password to write to /dev/sdb.           │      SHA256SUMS │
│ Defaults        │                                                          │hecksum.         │
│ SHA-256 from SHA│ Password: •••••••••                                      │                 │
╰─────────────────│                                                          │ always   never  │
                  │                                                          │ the drive.      │
                  │ Enter continue    Esc cancel, nothing is written         │                 │
                  ╰──────────────────────────────────────────────────────────╯                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
                             │                                                                 │
▗▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▖ │                                                                 │
▐          Burn ↵          ▌ │                                                                 │
▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▘ │                                                                 │
                             ╰─────────────────────────────────────────────────────────────────╯
 Enter continue   Esc cancel
```

What you type is shown as bullets. A wrong password says so and lets you try
again, as often as `sudo` allows; Esc cancels with nothing written. The
confirmation was your go-ahead, so there is no separate "use sudo?" question.

With **never**, flashburn does not try, and tells you that it may not write to
the drive.

The password goes to `sudo` and nowhere else: flashburn runs `sudo -A` with
itself as the askpass helper, and the helper gets the password from the
wizard over a private socket in a directory only you can open. It is kept in
memory that is wiped afterwards and is never written to the log, to a file,
to the environment or to a command line. A `SUDO_ASKPASS` of your own is not
used by the wizard.

If there is no `sudo`, flashburn falls back to `doas`, `run0` or `su`. They
can only ask for a password on the terminal itself, so flashburn leaves its
screen for the prompt, says why, and comes back afterwards. The same happens
if your `sudo` cannot use the pop-up (for instance one built without askpass
support): it then asks on the terminal as usual. A wrong password or a cancel
in the pop-up never does this.

### Progress

```
 flashburn 0.1.0                                                                         q quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ✓ ╮ ╭─────────────────────────────────────────────────────────────────╮
│ debian-13.2.0-amd64-net… │ │ Writing                                 do not remove the drive │
│ 65.5 KB · ISO · SHA-256  │ │                                                                 │
╰──────────────────────────╯ │ ✓ Check image   ● Write   ○ Verify   ○ Done                     │
╭ 2  DRIVE ───────────── ✓ ╮ │                                                                 │
│ SanDisk Ultra Fit · /de… │ │ ████████████████████████████████████░░░░░░░░░░░░░░░░░░░░░░  62% │
│ 31.1 GB · removable      │ │                                                                 │
╰──────────────────────────╯ │ Written                 Avg. speed   Time left    Elapsed       │
╭ 3  OPTIONS ─────────── ✓ ╮ │ 1.8 GB / 2.9 GB         42.9 MB/s    0:26         0:42          │
│ Defaults                 │ │                                                                 │
│ SHA-256 from SHA256SUMS  │ │ Speed over time   ━ write                                       │
╰──────────────────────────╯ │ 42.9 MB/s│ ⡏⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉  │
                             │          │ ⡇                                                    │
                             │          │⢰⠁                                                    │
                             │          │⢸                                                     │
                             │          │⢸                                                     │
                             │          │⢸                                                     │
                             │          │⡸                                                     │
                             │          │⡇                                                     │
╭──────────────────────────╮ │ 0        │⡇                                                     │
│       Burning… 62%       │ │          └───────────────────────────────────────────────────── │
╰──────────────────────────╯ │       0:00                                                 0:42 │
                             ╰─────────────────────────────────────────────────────────────────╯
 q stop
```

flashburn writes the image and then reads the drive back to verify it. When it
says Done, press `q` to quit. Pressing `q` while a write
is running asks first, because stopping leaves the drive half written. A
failure is shown in red with the reason and the path of the log file.

### Narrow terminals

Below 80 by 22 the sidebar shrinks to one line per card above the panel:

```
 flashburn 0.1.0                                ? help   q quit
────────────────────────────────────────────────────────────────
 ● 1  IMAGE  Choose an image · /home/user/Downloads
 ○ 2  DRIVE  Not selected · Looking for drives…
 ○ 3  OPTIONS  Defaults · Checksum, compression, root
│                             Burn                             │
╭──────────────────────────────────────────────────────────────╮
│ Image                                                6 items │
│ ╭──────────────────────────────────────────────────────────╮ │
│ │ /home/user/Downloads          / to filter or type a path │ │
│ ╰──────────────────────────────────────────────────────────╯ │
│  ../                                              folder     │
│  Documents/                                       folder     │
│  old-images/                                      folder     │
│ ▌debian-13.2.0-amd64-netinst.iso          65.5 KB ISO image  │
│ ──────────────────────────────────────────────────────────── │
│ ✓ ISO image, 65.5 KB, not compressed                         │
│ ✓ SHA-256 found in SHA256SUMS, verified before writing       │
╰──────────────────────────────────────────────────────────────╯
 ↑↓ move   Enter open/select   Bksp up   / filter/path
```

Below 60 by 20 flashburn only says that the terminal is too small, and picks
up where it was when you enlarge it.

### Keys and mouse

| Key | What it does |
| --- | --- |
| `Tab`, `Shift+Tab` | Next / previous section, then the Burn button |
| `1` `2` `3` | Jump to Image, Drive, Options |
| `↑` `↓` or `k` `j` | Move in a list or between options |
| `Enter` | Open a folder, choose, or press the focused button |
| `←` `→`, `Space` | Change an option |
| `Esc`, `Backspace` | Go back a section (in the file browser: up a folder) |
| `/` | File browser: filter the list, or type a path |
| `.` | File browser: show or hide hidden files |
| `a` | Drive list: show internal drives too |
| `Del` | Checksum rows: clear the checksum |
| `b` | Burn (asks for confirmation) |
| `y` | In the confirmation: erase and burn |
| `?`, `F1` | Help (`F1` also works while typing) |
| `q`, `Ctrl+C` | Quit (`Ctrl+C` also works while typing) |

| Mouse | What it does |
| --- | --- |
| Click a card | Go to that section |
| Click a row or a drive | Select it; click it again to open or choose it |
| Click a value | Choose that value of an option |
| Click Burn | Same as `b` |
| Click Erase and burn | The first click only focuses it; the second one burns |
| Wheel | Scroll a list |

```
 flashburn 0.1.0                                                                ? help   q quit
────────────────────────────────────────────────────────────────────────────────────────────────
╭ 1  IMAGE ───────────── ✓ ╮ ╭─────────────────────────────────────────────────────────────────╮
│ debian-13.2.0-amd6╭ Help ────────────────────────────────────────────────╮ne for most images │
│ 65.5 KB · ISO · SH│ Keyboard                                             │   xz   lz4   zst  │
╰───────────────────│ Tab  Shift+Tab  next / previous section              │                   │
╭ 2  DRIVE ─────────│ 1  2  3         Image, Drive, Options                │                   │
│ SanDisk Ultra Fit │ ↑ ↓  k j        move                                 │ 07dcb6d1…ea9b2163 │
│ 31.1 GB · removabl│ Enter           open, select, press                  │ change or clear.  │
╰───────────────────│ ← →  Space      change an option                     │                   │
╭ 3  OPTIONS ───────│ Esc  Backspace  back / up a directory                │        SHA256SUMS │
│ Defaults          │ /   .           filter or type a path / hidden files │ checksum.         │
│ SHA-256 from SHA25│ a               show internal drives too             │                   │
╰───────────────────│ b               burn (asks first)                    │   always   never  │
                    │ ?  F1           help (F1 while typing)               │to the drive.      │
                    │ q  Ctrl+C       quit (Ctrl+C while typing)           │                   │
                    │ Mouse                                                │                   │
                    │ Click           select, focus, press                 │                   │
                    │ Second click    open or choose the selected row      │                   │
                    │ Erase and burn  click twice to burn                  │                   │
                    │ Wheel           scroll a list                        │                   │
▗▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄╰──────────────────────────────────────────────────────╯                   │
▐          Burn ↵          ▌ │                                                                 │
▝▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▘ │                                                                 │
                             ╰─────────────────────────────────────────────────────────────────╯
 any key closes help
```

### Colours

flashburn uses your terminal's own colours: the default foreground and
background, the named ANSI colours your theme defines, and bold, dim and
reversed text. It never sets a background colour and never uses fixed RGB or
256-colour values, so it follows light and dark themes alike.

| Meaning | Colour |
| --- | --- |
| Where you are, the focused control, the Burn button | yellow |
| Done, verified, files of the kind you are looking for | green |
| Erasing, errors | red |
| Folders, usage bars | blue |
| Secondary text, inactive borders | dim |
| Selected row, chosen value, solid buttons | reversed video |

Set the `NO_COLOR` environment variable to turn colours off altogether; bold,
dim and reversed text then carry the meaning, and the selection is marked with
`>` as well.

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

- **A single-screen wizard** with keyboard and mouse support, in your
  terminal's own colours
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
