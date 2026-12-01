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

/// Opening a file by name in a held folder: the name itself is never followed, and a pipe swapped
/// in opens at once (non-blocking, no controlling terminal) to be refused by its type.
const FILE: OFlags = OFlags::NOFOLLOW
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY)
    .union(OFlags::CLOEXEC);

/// Files and folders a held folder makes are its owner's only (the access log is private).
const PRIVATE_FILE: u32 = 0o600;
const PRIVATE_DIR: u32 = 0o700;

/// The folder itself, opened again through its own handle (`.` is never a link).
pub(crate) fn again(fd: &OwnedFd) -> io::Result<PlainDir> {
    rustix::fs::openat(fd, ".", OPEN, Mode::empty())
        .map(PlainDir::from_fd)
        .map_err(Into::into)
}

pub(crate) fn make_child(dir: &OwnedFd, name: &str) -> io::Result<()> {
    rustix::fs::mkdirat(dir, name, Mode::from_raw_mode(PRIVATE_DIR)).map_err(Into::into)
}

/// Make `name`, failing if anything (a link too) is there.
pub(crate) fn create_file(dir: &OwnedFd, name: &str) -> io::Result<std::fs::File> {
    let flags = OFlags::RDWR
        .union(OFlags::CREATE)
        .union(OFlags::EXCL)
        .union(FILE);
    let fd = rustix::fs::openat(dir, name, flags, Mode::from_raw_mode(PRIVATE_FILE))?;
    Ok(std::fs::File::from(fd))
}

/// Open the plain file `name`: a link, a file with a second name, or anything that is not a
/// regular file is refused (`crate::held_dir::refusal`), checked on the object that was opened.
pub(crate) fn open_file(dir: &OwnedFd, name: &str, write: bool) -> io::Result<std::fs::File> {
    let access = if write { OFlags::RDWR } else { OFlags::RDONLY };
    let fd = match rustix::fs::openat(dir, name, access.union(FILE), Mode::empty()) {
        Ok(fd) => fd,
        Err(Errno::LOOP) => return Err(crate::held_dir::refused(name, true)),
        Err(e) => return Err(e.into()),
    };
    let stat = rustix::fs::fstat(&fd)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(crate::held_dir::refused(name, false));
    }
    if stat.st_nlink != 1 {
        return Err(crate::held_dir::refused(name, true));
    }
    Ok(std::fs::File::from(fd))
}

/// Rename within the folder; neither name is followed (a link at `to` is replaced, not written
/// through).
pub(crate) fn rename_in(dir: &OwnedFd, from: &str, to: &str) -> io::Result<()> {
    rustix::fs::renameat(dir, from, dir, to).map_err(Into::into)
}

/// Rename within the folder, refused when anything (a link too) is at `to`.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
pub(crate) fn rename_new(dir: &OwnedFd, from: &str, to: &str) -> io::Result<()> {
    rustix::fs::renameat_with(dir, from, dir, to, rustix::fs::RenameFlags::NOREPLACE)
        .map_err(Into::into)
}

/// Rename within the folder, refused when anything (a link too) is at `to`: a second name made
/// (which fails when one is there), then the first removed.
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
pub(crate) fn rename_new(dir: &OwnedFd, from: &str, to: &str) -> io::Result<()> {
    rustix::fs::linkat(dir, from, dir, to, AtFlags::empty())?;
    rustix::fs::unlinkat(dir, from, AtFlags::empty()).map_err(Into::into)
}

/// Remove the entry `name` (a link is removed itself, never what it names).
pub(crate) fn remove_in(dir: &OwnedFd, name: &str) -> io::Result<()> {
    rustix::fs::unlinkat(dir, name, AtFlags::empty()).map_err(Into::into)
}

pub(crate) fn sync(dir: &OwnedFd) -> io::Result<()> {
    rustix::fs::fsync(dir).map_err(Into::into)
}

impl PlainDir {
    pub(crate) fn into_handle(self) -> OwnedFd {
        self.fd
    }
}
