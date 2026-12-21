//! Target-disk listing logic shared by the prompt-based UI and the wizard.

use crate::util::device::{Removable, Type, WriteTarget, enumerate_devices};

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

/// Device-name prefixes of block devices that are not physical disks: loop
/// devices, compressed RAM disks, RAM disks, device-mapper and MD volumes,
/// network block devices and ZFS volumes.
const VIRTUAL_DEVICE_PREFIXES: &[&str] = &["loop", "zram", "ram", "dm-", "md", "nbd", "zd"];

/// Whether `target` is a whole physical disk, as opposed to a partition, a
/// plain file or a virtual block device.
pub fn is_whole_physical_disk(target: &WriteTarget) -> bool {
    target.target_type == Type::Disk
        && !VIRTUAL_DEVICE_PREFIXES
            .iter()
            .any(|prefix| target.name.starts_with(prefix))
}

/// Like [`selectable_targets`], but never offers partitions or virtual
/// devices, even when `show_all_disks` is set.
pub fn selectable_whole_disks(
    devices: impl IntoIterator<Item = WriteTarget>,
    show_all_disks: bool,
) -> Vec<WriteTarget> {
    selectable_targets(
        devices.into_iter().filter(is_whole_physical_disk),
        show_all_disks,
    )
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
    use crate::util::device::BlockSize;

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
    fn whole_disk_listing_drops_partitions_and_virtual_devices() {
        let mut partition = fake_disk("sdb1", "Stick", 8, Removable::Unknown);
        partition.target_type = Type::Partition;
        let disks = vec![
            fake_disk("sdb", "Stick", 8, Removable::Yes),
            partition,
            fake_disk("nvme0n1", "Internal", 512, Removable::No),
            fake_disk("zram0", "", 32, Removable::No),
            fake_disk("loop3", "", 1, Removable::No),
            fake_disk("dm-0", "", 100, Removable::No),
            fake_disk("mmcblk0", "SD card", 64, Removable::No),
        ];

        let names = |show_all| -> Vec<String> {
            selectable_whole_disks(disks.clone(), show_all)
                .into_iter()
                .map(|d| d.name)
                .collect()
        };

        assert_eq!(names(false), ["sdb"]);
        assert_eq!(names(true), ["mmcblk0", "nvme0n1", "sdb"]);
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
