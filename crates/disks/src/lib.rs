//! How full the disks are, for rToday and rRemote, counted as `df` counts: what only root may use is
//! neither free nor in the percentage.

use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub path: String,
    pub size: u64,
    pub free: u64,
    /// From 0 to 1.
    pub used: f64,
}

/// The disks that hold `paths`, or every mounted one but the boot partition.
pub fn read(paths: &[PathBuf]) -> Vec<Disk> {
    let paths = if paths.is_empty() {
        mounted(&fs::read_to_string("/proc/self/mounts").unwrap_or_default())
    } else {
        paths.iter().map(|path| path.to_string_lossy().into_owned()).collect()
    };
    paths.into_iter().filter_map(disk).collect()
}

fn disk(path: String) -> Option<Disk> {
    let stat = rustix::fs::statvfs(&path).ok()?;
    let used = stat.f_blocks.saturating_sub(stat.f_bfree);
    let usable = used + stat.f_bavail;
    if usable == 0 {
        return None;
    }
    Some(Disk {
        path,
        size: stat.f_blocks * stat.f_frsize,
        free: stat.f_bavail * stat.f_frsize,
        used: used as f64 / usable as f64,
    })
}

/// Where each disk in `/proc/self/mounts` is mounted: its shortest path, as
/// one disk is mounted once for each of its btrfs subvolumes.
fn mounted(mounts: &str) -> Vec<String> {
    let mut disks: Vec<(&str, String)> = Vec::new();
    for line in mounts.lines() {
        let mut fields = line.split(' ');
        let (Some(device), Some(path)) = (fields.next(), fields.next()) else { continue };
        // The kernel writes a space in a path as \040.
        let path = path.replace("\\040", " ");
        let boots = ["/boot", "/efi"].iter().any(|boot| path == *boot || path.starts_with(&format!("{boot}/")));
        if !device.starts_with("/dev/") || device.starts_with("/dev/loop") || boots {
            continue;
        }
        match disks.iter_mut().find(|(known, _)| *known == device) {
            Some((_, known)) if path.len() < known.len() => *known = path,
            Some(_) => {}
            None => disks.push((device, path)),
        }
    }
    disks.into_iter().map(|(_, path)| path).collect()
}

/// `412 GB`, in the units disks are sold in.
pub fn size(bytes: u64) -> String {
    let gigabytes = bytes as f64 / 1e9;
    match gigabytes {
        1000.0.. => format!("{:.1} TB", gigabytes / 1000.0),
        10.0.. => format!("{gigabytes:.0} GB"),
        _ => format!("{gigabytes:.1} GB"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_disk_is_listed_once_by_its_shortest_path() {
        let mounts = "proc /proc proc rw 0 0\n\
            /dev/nvme0n1p2 /home btrfs rw,subvol=/@home 0 0\n\
            /dev/nvme0n1p2 / btrfs rw,subvol=/@ 0 0\n\
            /dev/nvme0n1p1 /boot vfat rw 0 0\n\
            /dev/loop0 /var/lib/image squashfs ro 0 0\n\
            tmpfs /tmp tmpfs rw 0 0\n\
            /dev/sda1 /run/media/me/My\\040Disk ext4 rw 0 0\n";
        assert_eq!(mounted(mounts), ["/", "/run/media/me/My Disk"]);
    }

    #[test]
    fn the_root_disk_is_read_and_a_missing_folder_left_out() {
        let disks = read(&["/".into(), "/nowhere/at/all".into()]);
        assert_eq!(disks.len(), 1);
        assert!(disks[0].size > disks[0].free && (0.0..=1.0).contains(&disks[0].used));
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!([4_200_000_000, 412_300_000_000, 1_960_000_000_000].map(size), ["4.2 GB", "412 GB", "2.0 TB"]);
    }
}
