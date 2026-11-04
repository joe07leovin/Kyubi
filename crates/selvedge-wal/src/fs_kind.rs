//! Which file system a WAL directory is on, and whether it can be trusted
//! with durability (ADR 0003).
//!
//! Only local, journaling file systems whose sync semantics are known are
//! trusted by default. Network file systems, FUSE, memory-backed file systems
//! and container overlays are not: their sync may not reach a disk, or the
//! data does not outlive the machine or container. Opening on one of those
//! needs `allow_unsafe_storage`.

use std::io;
use std::path::Path;

/// File systems trusted with durability by default.
#[cfg(windows)]
pub const TRUSTED: [&str; 6] = ["ext4", "xfs", "btrfs", "zfs", "apfs", "ntfs"];
/// File systems trusted with durability by default on Unix.
#[cfg(not(windows))]
pub const TRUSTED: [&str; 5] = ["ext4", "xfs", "btrfs", "zfs", "apfs"];

/// Whether the file system named `name` is trusted with durability.
pub fn is_trusted(name: &str) -> bool {
    TRUSTED.contains(&name)
}

/// The file system type of `dir`.
pub fn probe(dir: &Path) -> io::Result<String> {
    platform::probe(dir)
}

#[cfg(target_os = "linux")]
mod platform {
    use std::io;
    use std::path::Path;

    pub fn probe(dir: &Path) -> io::Result<String> {
        let dir = dir.canonicalize()?;
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo")?;
        Ok(super::filesystem_from_mountinfo(&mountinfo, &dir).unwrap_or_else(|| "unknown".into()))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::io;
    use std::path::Path;

    pub fn probe(dir: &Path) -> io::Result<String> {
        let stat = nix::sys::statfs::statfs(dir).map_err(io::Error::from)?;
        Ok(stat.filesystem_type_name().to_owned())
    }
}

#[cfg(windows)]
mod platform {
    pub fn probe(dir: &std::path::Path) -> std::io::Result<String> {
        selvedge_fs::filesystem(dir)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use std::io;
    use std::path::Path;

    pub fn probe(_dir: &Path) -> io::Result<String> {
        Ok("unknown".into())
    }
}

/// The file system type of the mount containing `path`, from the text of
/// Linux's `/proc/self/mountinfo`. `path` must be canonical.
///
/// Each line is `id parent major:minor root mount-point options [optional…] - fstype source super-options`.
/// The deepest mount point containing `path` wins; for equal mount points,
/// the later line (mounted on top) wins.
pub fn filesystem_from_mountinfo(mountinfo: &str, path: &Path) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in mountinfo.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        let Some(sep) = fields.iter().position(|f| *f == "-") else {
            continue;
        };
        let (Some(mount_point), Some(fstype)) = (fields.get(4), fields.get(sep + 1)) else {
            continue;
        };
        let mount_point = unescape(mount_point);
        if !path.starts_with(&mount_point) {
            continue;
        }
        let depth = Path::new(&mount_point).components().count();
        if best.as_ref().is_none_or(|(d, _)| depth >= *d) {
            best = Some((depth, (*fstype).to_owned()));
        }
    }
    best.map(|(_, fstype)| fstype)
}

/// Undoes mountinfo's octal escapes (`\040` space, `\011` tab, `\012` newline, `\134` backslash).
fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if let [b'\\', a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7', ..] = bytes[i..] {
            out.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
            i += 4;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
23 22 0:21 / /proc rw,nosuid shared:5 - proc proc rw
30 22 0:26 / /tmp rw,nosuid shared:9 - tmpfs tmpfs rw
40 22 0:40 / /var/lib/selvedge rw,relatime shared:20 - xfs /dev/sdb1 rw
41 40 0:41 / /var/lib/selvedge/nfs rw,relatime shared:21 - nfs4 server:/export rw
42 22 0:42 / /data\\040disk rw - btrfs /dev/sdc1 rw
43 22 0:43 / /srv rw - ext4 /dev/sdd1 rw
44 22 0:44 / /srv rw - fuse.sshfs host:/srv rw
";

    fn fs(path: &str) -> Option<String> {
        filesystem_from_mountinfo(MOUNTINFO, Path::new(path))
    }

    #[test]
    fn deepest_mount_point_wins() {
        assert_eq!(fs("/var/lib/selvedge/wal").as_deref(), Some("xfs"));
        assert_eq!(fs("/var/lib/selvedge/nfs/wal").as_deref(), Some("nfs4"));
        assert_eq!(fs("/home/selvedge").as_deref(), Some("ext4"));
        assert_eq!(fs("/tmp/x").as_deref(), Some("tmpfs"));
    }

    #[test]
    fn mount_points_match_whole_components() {
        assert_eq!(fs("/var/lib/selvedge-other").as_deref(), Some("ext4"));
    }

    #[test]
    fn later_mount_on_the_same_point_wins() {
        assert_eq!(fs("/srv/wal").as_deref(), Some("fuse.sshfs"));
    }

    #[test]
    fn escaped_mount_points_are_decoded() {
        assert_eq!(fs("/data disk/wal").as_deref(), Some("btrfs"));
    }

    #[test]
    fn malformed_lines_are_skipped() {
        assert_eq!(
            filesystem_from_mountinfo("garbage\n1 2 3\n", Path::new("/x")),
            None
        );
    }

    #[test]
    fn only_known_durable_file_systems_are_trusted() {
        for name in ["ext4", "xfs", "btrfs", "zfs", "apfs"] {
            assert!(is_trusted(name), "{name}");
        }
        assert_eq!(is_trusted("ntfs"), cfg!(windows));
        for name in [
            "refs",
            "fat32",
            "exfat",
            "remote-or-removable",
            "nfs",
            "nfs4",
            "cifs",
            "smb3",
            "fuse.sshfs",
            "tmpfs",
            "ramfs",
            "overlay",
            "9p",
            "unknown",
            "",
        ] {
            assert!(!is_trusted(name), "{name}");
        }
    }

    /// Known answers from the running Linux kernel's mount table.
    #[cfg(target_os = "linux")]
    #[test]
    fn probe_reads_known_linux_mounts() {
        assert_eq!(probe(Path::new("/proc")).unwrap(), "proc");
        let shm = probe(Path::new("/dev/shm")).unwrap();
        assert_eq!(shm, "tmpfs");
        assert!(
            !is_trusted(&shm),
            "memory-backed storage must not be trusted"
        );
    }

    #[test]
    fn probe_reads_this_machine() {
        let dir = std::env::temp_dir();
        let name = probe(&dir).unwrap();
        assert!(!name.is_empty());
    }
}
