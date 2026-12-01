//! A folder held open by its handle, and its files made, opened, renamed and removed only
//! through that handle, for a process that runs as root or an elevated Administrator over a
//! folder another account can write.
//!
//! The folder is reached from a trusted start through handles that never follow a link (as
//! [`crate::give_within`]), and checked and handed over through the very handle that is then
//! held: there is no path between the check and the use for a link to be swapped into. Every
//! file is looked up by one plain name in the held folder; the open itself refuses a link in
//! that name, and the opened object is checked to be a regular file with one name. A file with
//! a second name (a hard link), a pipe, a device or a folder is refused, never written.
use crate::give_tree::{Opened, Refused, Why};
use crate::{Account, PlainDir};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use crate::plain_dir_unix as imp;
#[cfg(windows)]
use crate::windows as imp;

#[cfg(unix)]
type Handle = std::os::fd::OwnedFd;
#[cfg(windows)]
type Handle = std::fs::File;

/// Why an entry of a held folder was not opened: carried inside the [`io::Error`] an open
/// returns, so a caller can tell a refusal from the system's own errors ([`refusal`]).
#[derive(Debug)]
struct Refusal {
    name: String,
    link: bool,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.link {
            write!(
                f,
                "{} is a link or a file with a second name: never opened",
                self.name
            )
        } else {
            write!(f, "{} is not a plain file: never opened", self.name)
        }
    }
}

impl std::error::Error for Refusal {}

/// The error an open in a held folder gives for a link or a file with a second name (`link`),
/// or anything else that is not a regular file. Its kind is
/// [`io::ErrorKind::PermissionDenied`].
pub(crate) fn refused(name: &str, link: bool) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        Refusal {
            name: name.to_owned(),
            link,
        },
    )
}

/// Whether `error` is a held folder's refusal of an entry, and why: [`Why::Link`] for a link or
/// a file with a second name, [`Why::NotPlain`] for anything else that is not a regular file
/// (or a plain folder). `None` for every other error.
#[must_use]
pub fn refusal(error: &io::Error) -> Option<Why> {
    let refusal = error.get_ref()?.downcast_ref::<Refusal>()?;
    Some(if refusal.link {
        Why::Link
    } else {
        Why::NotPlain
    })
}

/// A plain folder held by its handle. Send and Sync: it holds a handle and a path, and every
/// operation is one system call on that handle.
#[derive(Debug)]
pub struct HeldDir {
    handle: Handle,
    path: PathBuf,
}

fn one_name(name: &str) -> io::Result<&str> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a name in a held folder is one plain component",
        ));
    }
    Ok(name)
}

fn plain_dir(opened: Opened, path: &Path) -> Result<PlainDir, Refused> {
    let refused = |why| Refused {
        path: path.to_path_buf(),
        why,
    };
    match opened {
        Opened::Dir(dir) => Ok(dir),
        Opened::Link => Err(refused(Why::Link)),
        Opened::Missing => Err(refused(Why::Failed(io::ErrorKind::NotFound.into()))),
        _ => Err(refused(Why::NotPlain)),
    }
}

#[cfg(unix)]
fn open_to_hold(parent: &PlainDir, name: &str) -> io::Result<Opened> {
    crate::give_tree::open_to_give(parent, name)
}

#[cfg(windows)]
fn open_to_hold(parent: &PlainDir, name: &str) -> io::Result<Opened> {
    parent.inner().open_to_hold(name)
}

impl HeldDir {
    /// Hold the trusted folder at `path` itself (a folder whose own path is outside every
    /// untrusted account's reach): refused when it is a link or not a folder. Nothing is given.
    ///
    /// # Errors
    /// The folder is a link, not a plain folder, or cannot be opened.
    pub fn open(path: &Path) -> Result<Self, Refused> {
        let failed = |e| Refused {
            path: path.to_path_buf(),
            why: Why::Failed(e),
        };
        #[cfg(unix)]
        let opened = match PlainDir::open(path).map_err(failed)? {
            Some(dir) => Opened::Dir(dir),
            None => match std::fs::symlink_metadata(path) {
                Ok(m) if m.file_type().is_symlink() => Opened::Link,
                Ok(_) => Opened::Other,
                Err(_) => Opened::Missing,
            },
        };
        #[cfg(windows)]
        let opened = imp::open_to_hold_path(path).map_err(failed)?;
        let dir = plain_dir(opened, path)?;
        Ok(Self {
            handle: dir.into_inner().into_handle(),
            path: path.to_path_buf(),
        })
    }

    /// Hold the folder `root/inside`, making it through its parent's handle when it is not
    /// there. It and everything in it are handed to `account` through their own handles and
    /// checked, as [`crate::give_within`] does, before it is returned: a link, a file with a
    /// second name, or anything that is not a plain file or folder anywhere in it is refused.
    /// `root` is the trusted start and is never given.
    ///
    /// # Errors
    /// The first entry refused.
    pub fn make_within(root: &Path, inside: &Path, account: &Account) -> Result<Self, Refused> {
        let (parent, at, last) = crate::give_tree::walk(root, inside)?;
        let path = at.join(&last);
        let failed = |e| Refused {
            path: path.clone(),
            why: Why::Failed(e),
        };
        let mut opened = open_to_hold(&parent, &last).map_err(failed)?;
        if matches!(opened, Opened::Missing) {
            match make_child(&parent, &last) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(e)),
            }
            opened = open_to_hold(&parent, &last).map_err(failed)?;
        }
        let dir = plain_dir(opened, &path)?;
        let handle = dir.into_inner().into_handle();
        let again = imp::again(&handle).map_err(failed)?;
        crate::give_tree::give_open(PlainDir::from_inner(again), path.clone(), account)?;
        Ok(Self { handle, path })
    }

    /// Hold the plain folder `name` inside this one, opened through this folder's handle.
    ///
    /// # Errors
    /// [`io::ErrorKind::NotFound`] when nothing is there; [`io::ErrorKind::PermissionDenied`]
    /// for a link or anything that is not a plain folder.
    pub fn open_child(&self, name: &str) -> io::Result<Self> {
        let name = one_name(name)?;
        let parent = PlainDir::from_inner(imp::again(&self.handle)?);
        match open_to_hold(&parent, name)? {
            Opened::Dir(dir) => Ok(Self {
                handle: dir.into_inner().into_handle(),
                path: self.path.join(name),
            }),
            Opened::Missing => Err(io::ErrorKind::NotFound.into()),
            Opened::Link => Err(refused(name, true)),
            _ => Err(refused(name, false)),
        }
    }

    /// Make the folder `name` inside this one (refused when anything is there), private to its
    /// owner, and hand it to `account` through its handle.
    ///
    /// # Errors
    /// Something is there, or the folder cannot be made or handed over.
    pub fn make_child(&self, name: &str, account: &Account) -> io::Result<()> {
        let name = one_name(name)?;
        imp::make_child(&self.handle, name)?;
        let made = self.open_child(name)?;
        crate::give_tree::give(&made.handle, account, true)
    }

    /// The path the folder was held at. Only for messages and for telling which folder a caller
    /// names: nothing is ever opened through it.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Make the file `name` (refused when anything, a link too, is there), readable and
    /// writable, private to its owner, and hand it to `account` through its handle before it
    /// is returned. A file that cannot be handed over is removed again.
    ///
    /// # Errors
    /// Something is there, or the file cannot be made or handed over.
    pub fn create_new(&self, name: &str, account: &Account) -> io::Result<std::fs::File> {
        let name = one_name(name)?;
        let file = imp::create_file(&self.handle, name)?;
        if let Err(e) = crate::give_tree::give(&file, account, false) {
            drop(file);
            let _ = imp::remove_in(&self.handle, name);
            return Err(e);
        }
        Ok(file)
    }

    /// Open the plain file `name`, for reading and, when `write`, writing.
    ///
    /// # Errors
    /// [`io::ErrorKind::NotFound`] when nothing is there; [`io::ErrorKind::PermissionDenied`]
    /// for a link, a file with a second name, or anything that is not a regular file.
    pub fn open_file(&self, name: &str, write: bool) -> io::Result<std::fs::File> {
        imp::open_file(&self.handle, one_name(name)?, write)
    }

    /// Rename `from` to `to` inside the folder, replacing what is at `to` (a link there is
    /// replaced, never written through).
    ///
    /// # Errors
    /// The rename failed.
    pub fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        imp::rename_in(&self.handle, one_name(from)?, one_name(to)?)
    }

    /// Rename `from` to `to` inside the folder, refused when anything (a link too) is at `to`:
    /// a file made under a temporary name and handed over is named only if the name is free.
    ///
    /// # Errors
    /// [`io::ErrorKind::AlreadyExists`] when something is at `to`, or the rename failed.
    pub fn rename_new(&self, from: &str, to: &str) -> io::Result<()> {
        imp::rename_new(&self.handle, one_name(from)?, one_name(to)?)
    }

    /// Remove the entry `name` (a link is removed itself).
    ///
    /// # Errors
    /// It is not there or cannot be removed.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        imp::remove_in(&self.handle, one_name(name)?)
    }

    /// Make the folder's entries (creations, renames, removals) durable.
    ///
    /// # Errors
    /// The flush failed.
    pub fn sync(&self) -> io::Result<()> {
        imp::sync(&self.handle)
    }

    /// The names in the folder, read through its handle (a name that is not text is left out).
    ///
    /// # Errors
    /// The folder cannot be read.
    pub fn names(&self) -> io::Result<Vec<String>> {
        PlainDir::from_inner(imp::again(&self.handle)?)
            .map(|entry| entry.map(|e| e.name))
            .collect()
    }
}

fn make_child(parent: &PlainDir, name: &str) -> io::Result<()> {
    imp::make_child(parent.inner().handle(), name)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// As root, an account that is not root ("nobody" by its ids), so a change of owner is
    /// seen; otherwise the current account.
    #[cfg(unix)]
    fn target() -> Account {
        if rustix::process::geteuid().is_root() {
            Account::from_ids(65534, 65534)
        } else {
            Account::current()
        }
    }

    #[cfg(windows)]
    fn target() -> Account {
        let user = std::env::var("USERNAME").expect("USERNAME");
        Account::resolve(&user).expect("the current user resolves")
    }

    /// A link to a folder: a symbolic link on unix, a junction (no privilege needed) on Windows.
    fn folder_link(at: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(at)
                .arg(to)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    /// state/ (the trusted start) with log/ holding a file; outside/ with a secret file.
    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        std::fs::create_dir_all(state.join("log")).unwrap();
        std::fs::write(state.join("log").join("segment"), b"inside").unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), b"secret").unwrap();
        (temp, state, outside)
    }

    fn listing(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap_or_default(),
                )
            })
            .collect();
        all.sort();
        all
    }

    fn write(file: &mut std::fs::File, bytes: &[u8]) {
        use std::io::Write as _;
        file.write_all(bytes).unwrap();
    }

    #[test]
    fn files_are_made_opened_renamed_removed_and_listed_through_the_held_folder() {
        let (_temp, state, _) = layout();
        let held = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap();
        assert_eq!(held.path(), state.join("log"));
        let mut made = held.create_new("new.tmp", &target()).unwrap();
        write(&mut made, b"made");
        drop(made);
        assert!(crate::owned_by(&state.join("log").join("new.tmp"), &target()).unwrap());
        let e = held.create_new("new.tmp", &target()).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        held.create_new("other", &target()).unwrap();
        let e = held.rename_new("new.tmp", "other").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
        held.remove("other").unwrap();
        held.rename_new("new.tmp", "other").unwrap();
        held.rename("other", "segment").unwrap();
        held.sync().unwrap();
        let mut names = held.names().unwrap();
        names.sort();
        assert_eq!(names, ["segment"]);
        let mut read = String::new();
        std::io::Read::read_to_string(&mut held.open_file("segment", false).unwrap(), &mut read)
            .unwrap();
        assert_eq!(read, "made");
        held.remove("segment").unwrap();
        assert!(held.names().unwrap().is_empty());
        assert_eq!(
            held.open_file("segment", true).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        for bad in ["", ".", "..", "a/b", "a\\b"] {
            assert_eq!(
                held.open_file(bad, false).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_missing_folder_is_made_through_its_parent_and_handed_over() {
        let (_temp, state, _) = layout();
        let held = HeldDir::make_within(&state, Path::new("made"), &target()).unwrap();
        assert!(state.join("made").is_dir());
        assert!(crate::owned_by(&state.join("made"), &target()).unwrap());
        held.create_new("a", &target()).unwrap();
        assert!(state.join("made").join("a").is_file());
    }

    /// A file with a second name (here one outside) is refused when opened, and nothing is
    /// written through it.
    #[test]
    fn a_hard_link_in_the_held_folder_is_never_opened() {
        let (_temp, state, outside) = layout();
        let held = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap();
        std::fs::hard_link(outside.join("secret"), state.join("log").join("planted")).unwrap();
        for write in [false, true] {
            let e = held.open_file("planted", write).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
            assert!(matches!(crate::refusal(&e), Some(Why::Link)), "{e}");
        }
        assert_eq!(std::fs::read(outside.join("secret")).unwrap(), b"secret");
        // The system's own errors are not refusals.
        let missing = held.open_file("gone", false).unwrap_err();
        assert!(crate::refusal(&missing).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_in_the_held_folder_is_never_opened_or_made_through() {
        let (_temp, state, outside) = layout();
        let held = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap();
        let log = state.join("log");
        std::os::unix::fs::symlink(outside.join("secret"), log.join("planted")).unwrap();
        std::os::unix::fs::symlink(outside.join("new"), log.join("dangling")).unwrap();
        for write in [false, true] {
            let e = held.open_file("planted", write).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        }
        let e = held.create_new("dangling", &target()).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
        // A rename onto a link replaces the link; removing a link removes the link.
        held.create_new("next", &target()).unwrap();
        held.rename("next", "planted").unwrap();
        held.remove("dangling").unwrap();
        assert!(
            !outside.join("new").exists(),
            "a file was made through a link"
        );
        assert_eq!(listing(&outside), [("secret".into(), b"secret".to_vec())]);
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_in_the_held_folder_is_not_a_plain_file() {
        let (_temp, state, _) = layout();
        let fifo = |path: PathBuf| {
            let made = std::process::Command::new("mkfifo")
                .arg(path)
                .status()
                .unwrap();
            assert!(made.success());
        };
        fifo(state.join("log").join("pipe"));
        // Refused when the folder is held: a pipe is not a plain file.
        let e = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap_err();
        assert!(matches!(e.why, Why::NotPlain), "{e}");
        // And when it is swapped in after: the open refuses it by its type, without blocking.
        std::fs::remove_file(state.join("log").join("pipe")).unwrap();
        let held = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap();
        fifo(state.join("log").join("pipe"));
        for write in [false, true] {
            let e = held.open_file("pipe", write).unwrap_err();
            assert!(matches!(crate::refusal(&e), Some(Why::NotPlain)), "{e}");
        }
    }

    /// The folder was swapped for a link to a folder outside after it was held: every file is
    /// still made, written and removed in the folder that was held, never behind the link.
    #[test]
    fn a_held_folder_swapped_for_a_link_keeps_every_change_inside() {
        let (temp, state, outside) = layout();
        let held = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap();
        let moved = temp.path().join("moved");
        std::fs::rename(state.join("log"), &moved).unwrap();
        folder_link(&state.join("log"), &outside);
        let before = listing(&outside);
        let mut made = held.create_new("made", &target()).unwrap();
        write(&mut made, b"x");
        drop(made);
        let mut opened = held.open_file("segment", true).unwrap();
        write(&mut opened, b"y");
        drop(opened);
        held.rename("made", "renamed").unwrap();
        held.remove("renamed").unwrap();
        assert_eq!(listing(&outside), before, "a change went behind the link");
        assert_eq!(std::fs::read(moved.join("segment")).unwrap(), b"ynside");
    }

    #[test]
    fn a_link_as_the_folder_or_inside_it_is_refused_before_anything_is_held() {
        let (_temp, state, outside) = layout();
        folder_link(&state.join("linked"), &outside);
        let e = HeldDir::make_within(&state, Path::new("linked"), &target()).unwrap_err();
        assert!(matches!(e.why, Why::Link), "{e}");
        folder_link(&state.join("log").join("planted"), &outside);
        let e = HeldDir::make_within(&state, Path::new("log"), &target()).unwrap_err();
        assert!(matches!(e.why, Why::Link), "{e}");
        assert!(e.path.ends_with("planted"), "{e}");
        let e = HeldDir::open(&state.join("linked")).unwrap_err();
        assert!(matches!(e.why, Why::Link), "{e}");
        assert!(HeldDir::open(&state).is_ok());
        assert_eq!(listing(&outside), [("secret".into(), b"secret".to_vec())]);
    }
}
