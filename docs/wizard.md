[← Back to the README](../README.md)

# The wizard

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
turns into a solid block whose edges follow the cards' border lines. During a
write it becomes a box showing the progress, and ends green with "Done" or red
with "Failed".

The folder, the drives and the figures in the pictures below are examples. The
colours are those of the terminal; yours will follow your own theme.

## Image

![The Image section: a file browser with a Debian image highlighted](images/image.png)

Folders come first and are blue; files that look like disk images (`.iso`,
`.img`, `.raw` and so on, or anything compressed with gz, bz2, xz, lz4 or zst)
are green; everything else is dim, but can still be picked. The lines at the
bottom say what flashburn knows about the highlighted file, including whether
a checksum for it was found.

Press `/` and start typing to filter the list. If what you type contains a `/`
(or starts with `~`) it is treated as a path instead: Enter jumps to that
folder or picks that file.

## Drive

![The Drive section: a card for each of two USB sticks](images/drive.png)

One card per drive, with its model, size and device path, and a bar showing
how much of it the image will take. The list updates by itself when you plug a
drive in or pull one out. Only removable drives are listed until you press
`a`; partitions and virtual devices such as loop and zram devices are never
offered. If the image is larger than a drive, its card says so and Burn is
refused.

## Options

![The Options section: compression, checksum, checksum file and root](images/options.png)

Everything here has a sensible default. The chosen value of each row is shown
as a solid block.

- **Compression** – `auto` goes by the file name. Change it if the image is
  compressed but not named like it, or the other way round.
- **Checksum** – the image's expected hash; see
  [Hash verification](../README.md#hash-verification). Enter lets you type one,
  or skip.
- **Checksum file** – pick a different file to take the hash from.
- **Hash is of** – shown for compressed images only: whether the hash is of
  the compressed file (the usual case) or of its decompressed contents.
- **Run as root** – what to do when the drive is not writable by you; see
  [Root access](#root-access).

## Burn

Press `b`, or Enter on the Burn button, or click it. If there is a checksum,
the image is checked against it first, with a progress bar you can cancel.
Then flashburn asks:

![The confirmation pop-up, naming the drive and the image](images/confirm.png)

**Cancel** has the focus, so pressing Enter out of habit cancels. To go ahead,
press `y`, or move to **Erase and burn** and press Enter, or click it twice –
the first click only focuses it.

## Root access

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

## Progress

![The progress screen, 62% through writing](images/writing.png)

flashburn writes the image and then reads the drive back to verify it:

![The finished screen: written and read back correctly](images/done.png)

When it says Done, press `q` to quit. Pressing `q` while a write is running
asks first, because stopping leaves the drive half written. A failure is shown
in red with the reason and the path of the log file.

## Narrow terminals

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

## Keys and mouse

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

## Colours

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
