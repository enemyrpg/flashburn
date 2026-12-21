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

- [ ] `flashburn` opens on Source; the image can be found with the arrow keys, with `/` and with the mouse
- [ ] With the stick unplugged, Target says no removable disks were found; plugging it in makes it appear within a couple of seconds, and pulling it out makes it disappear
- [ ] The stick's device path, model and size are what `lsblk` reports; internal disks appear only after pressing `a`; no partitions are listed
- [ ] With a `SHA256SUMS` next to the image, Settings shows the hash and where it came from; without one, Next is refused until a hash is typed or the empty field is confirmed with Enter
- [ ] A deliberately wrong hash is reported as a mismatch and blocks Confirm
- [ ] On Confirm, Enter goes back; Burn needs `→` then Enter, or two clicks
- [ ] Run as a normal user: the sudo (or doas/su) prompt appears on the normal screen, and after the password the progress view starts
- [ ] Declining or failing the password returns to Confirm with an error; "Become root: never" does so without prompting
- [ ] The write and the verification finish with "Done!"; `q` exits and the terminal is normal afterwards (typed text is visible, the mouse selects text again)
- [ ] The stick boots, or `cmp image.iso /dev/sdX -n $(stat -c %s image.iso)` (as root) reports no difference
- [ ] Pulling the stick out during a write shows an error in the progress view rather than hanging
- [ ] `flashburn burn image.iso` still works as before
