//! Target-disk listing logic shared by the prompt-based UI and the wizard.

use crate::util::device::{Removable, WriteTarget, enumerate_devices};

/// Hint shown while only removable disks are listed.
pub const ONLY_REMOVABLE_HINT: &str = "Only displaying removable disks.";

/// Warning shown while every disk is listed, removable or not.
pub const SHOW_ALL_WARNING: &str = "Showing all disks. Proceed with caution!";

/// Reduce `devices` to the ones the user may pick as a burn target, sorted by
/// device path.
///
/// Unless `show_all_disks` is set, only disks the system reports as removable
/// are kept.
pub fn selectable_targets(
    devices: impl IntoIterator<Item = WriteTarget>,
    show_all_disks: bool,
) -> Vec<WriteTarget> {
    let mut targets: Vec<WriteTarget> = devices
        .into_iter()
        .filter(|d| show_all_disks || d.removable == Removable::Yes)
        .collect();
    targets.sort();
    targets
}

/// Enumerate the disks currently attached to the system and reduce them with
/// [`selectable_targets`].
pub fn enumerate_selectable_targets(show_all_disks: bool) -> Vec<WriteTarget> {
    selectable_targets(enumerate_devices(), show_all_disks)
}

#[cfg(test)]
pub(crate) mod tests {
    use bytesize::ByteSize;

    use super::*;
    use crate::util::device::{BlockSize, Type};

    /// Build a fake disk for tests.
    pub(crate) fn fake_disk(
        name: &str,
        model: &str,
        gib: u64,
        removable: Removable,
    ) -> WriteTarget {
        WriteTarget {
            name: name.into(),
            devnode: format!("/dev/{name}").into(),
            size: Some(ByteSize::gib(gib)).into(),
            model: Some(model.to_owned()).into(),
            removable,
            target_type: Type::Disk,
            block_size: BlockSize(Some(ByteSize::b(512))),
        }
    }

    #[test]
    fn hides_non_removable_disks_by_default() {
        let disks = vec![
            fake_disk("sdb", "Stick", 8, Removable::Yes),
            fake_disk("nvme0n1", "Internal", 512, Removable::No),
            fake_disk("sda", "Unknown", 16, Removable::Unknown),
        ];

        let names = |show_all| -> Vec<String> {
            selectable_targets(disks.clone(), show_all)
                .into_iter()
                .map(|d| d.name)
                .collect()
        };

        assert_eq!(names(false), ["sdb"]);
        assert_eq!(names(true), ["nvme0n1", "sda", "sdb"]);
    }
}
