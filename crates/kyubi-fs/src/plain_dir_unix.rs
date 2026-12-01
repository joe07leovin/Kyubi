//! Unix side of [`crate::PlainDir`]: `openat` with `O_NOFOLLOW | O_DIRECTORY`, and the entries
//! read and described through the open descriptor (`fstatat` without following).
use crate::{DirEntry, EntryKind};
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

pub(crate) struct PlainDir {
    fd: OwnedFd,
    entries: Option<Dir>,
}

const OPEN: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// A refusal that means "no plain folder is there": it is gone, is not a folder, or is a link
/// (`O_NOFOLLOW` answers a link with `ELOOP`, or `ENOTDIR` with `O_DIRECTORY`).
fn absent(e: Errno) -> bool {
    matches!(e, Errno::NOENT | Errno::NOTDIR | Errno::LOOP)
}

pub(crate) fn open(path: &Path) -> io::Result<Option<PlainDir>> {
    match rustix::fs::open(path, OPEN, Mode::empty()) {
        Ok(fd) => Ok(Some(PlainDir { fd, entries: None })),
        Err(e) if absent(e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl PlainDir {
    pub(crate) fn handle(&self) -> &OwnedFd {
        &self.fd
    }

    pub(crate) fn from_fd(fd: OwnedFd) -> Self {
        Self { fd, entries: None }
    }

    pub(crate) fn open_child(&self, name: &str) -> io::Result<Option<PlainDir>> {
        match rustix::fs::openat(&self.fd, name, OPEN, Mode::empty()) {
            Ok(fd) => Ok(Some(PlainDir { fd, entries: None })),
            Err(e) if absent(e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// What `name` is in this folder, as it is now, without following it.
    fn describe(&self, name: &str) -> io::Result<DirEntry> {
        let stat = rustix::fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let kind = match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => EntryKind::File,
            FileType::Directory => EntryKind::Dir,
            _ => EntryKind::Other,
        };
        let seconds = whole(stat.st_mtime);
        let millis = whole(stat.st_mtime_nsec) / 1_000_000;
        Ok(DirEntry {
            name: name.to_owned(),
            kind,
            len: u64::try_from(stat.st_size).unwrap_or_default(),
            modified_ms: seconds.saturating_mul(1000).saturating_add(millis),
        })
    }

    pub(crate) fn next(&mut self) -> Option<io::Result<DirEntry>> {
        loop {
            if self.entries.is_none() {
                match Dir::read_from(self.fd.as_fd()) {
                    Ok(dir) => self.entries = Some(dir),
                    Err(e) => return Some(Err(e.into())),
                }
            }
            let raw = self.entries.as_mut()?.next()?;
            let raw = match raw {
                Ok(raw) => raw,
                Err(e) => return Some(Err(e.into())),
            };
            let name = raw.file_name().to_bytes();
            if name == b"." || name == b".." {
                continue;
            }
            // A name that is not text is not an archive name: left out.
            let Ok(name) = std::str::from_utf8(name) else {
                continue;
            };
            return Some(self.describe(name));
        }
    }
}

/// A time field as `i64`, whatever width the platform's `stat` gives it.
fn whole<T: TryInto<i64>>(value: T) -> i64 {
    value.try_into().unwrap_or_default()
}
