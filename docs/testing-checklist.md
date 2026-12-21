# Testing checklist before release

All are to be done with 100MB files and 1GB USBs, on a machine or VM whose disks you can afford to lose.

```bash
scripts/gen_test_files.sh 100000000 test.img
```

We should turn these into E2E tests eventually but for now this has to be done manually.

## Happy path

- [ ] Write normal file, with hash validation and invalidation
- [ ] Write compressed file, with hash validation and invalidation

## Sad path

- [ ] Cancel an operation during setup wizard
- [ ] Cancel an operation right before confirmation
- [ ] Write to a read-only file

## Wizard, with a real USB stick

Use a stick whose contents you do not need. Everything on it is erased.

- [ ] `flashburn` opens on the Image section; the image can be found with the arrow keys, with `/` and with the mouse, and the lines under the list describe the highlighted file
- [ ] Choosing the image fills the IMAGE card and moves on to Drive
- [ ] With the stick unplugged, Drive says no removable drives were found; plugging it in makes its card appear within a couple of seconds, and pulling it out makes it disappear
- [ ] The stick's device path, model and size are what `lsblk` reports; internal drives appear only after pressing `a`; no partitions are listed
- [ ] Choosing the stick fills the DRIVE card and moves on to Options; pulling the stick out afterwards empties the card again and says so
- [ ] With a `SHA256SUMS` next to the image, Options shows the checksum and where it came from; without one, Burn is refused until a checksum is typed or skipping is confirmed with Enter, Enter on the Checksum row
- [ ] A deliberately wrong checksum is reported as a mismatch when Burn is pressed, and nothing is written
- [ ] `Tab`, `1` `2` `3` and clicking the cards move between the sections in any order
- [ ] In the "Erase this drive?" pop-up the drive named is the stick; Enter cancels; burning needs `y`, or `→` then Enter, or two clicks on "Erase and burn"
- [ ] Run as a normal user with `sudo -k` done first: after confirming, an "Administrator password" pop-up appears inside flashburn (the screen is never left), the typed password shows as bullets, and after Enter the progress screen starts
- [ ] A wrong password says "Incorrect password, try again" and asks again; after sudo's limit the wizard returns with an error in the bottom line; Esc in the pop-up returns with nothing written; "Run as root: never" refuses without asking
- [ ] Right after a successful `sudo` in the same terminal (or with passwordless sudo), confirming starts the write with no pop-up at all
- [ ] The log file (its path is in the state directory under `/tmp/flashburn-*`) does not contain the password
- [ ] The progress screen moves through Write and Verify to Done; `q` during the write asks first; `q` at the end exits and the terminal is normal afterwards (typed text is visible, the mouse selects text again)
- [ ] The stick boots, or `cmp image.iso /dev/sdX -n $(stat -c %s image.iso)` (as root) reports no difference
- [ ] Pulling the stick out during a write shows a failure with the reason and the log path rather than hanging
- [ ] The colours follow the terminal's theme, in a dark and in a light one; with `NO_COLOR=1` there are none and everything is still readable
- [ ] Shrinking the terminal collapses the sidebar to single lines, then shows "Terminal too small"; enlarging it brings everything back
- [ ] `flashburn burn image.iso` still works as before, with its own progress view
