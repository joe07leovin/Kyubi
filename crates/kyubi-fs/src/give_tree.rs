//! Handing a folder and everything under it to another account, as root or an elevated
//! Administrator, without ever following a link.
//!
//! The folder is reached from a trusted root (a folder whose own path is not in the account's
//! reach): the root is opened refusing a link in its last component, and every component below
//! it is opened through its parent's handle, again refusing a link. Each entry is given through
//! its own handle (`fchown`; Windows: `SetSecurityInfo`) and checked through that same handle, so
//! what changes owner is the object that was opened, never what a path names a moment later. A
//! link of any kind (a symbolic link, a junction, a hard link: a file with more than one name)
//! or anything that is not a plain file or folder is refused and named, never entered or given.
use crate::{Account, PlainDir};
use std::io;
use std::path::{Component, Path, PathBuf};

/// Why an entry was refused.
#[derive(Debug)]
pub enum Why {
    /// A symbolic link, a junction, or a file with more than one name.
    Link,
    /// Not a plain file or folder (a pipe, a socket, a device), or a folder on the way that is
    /// not there as a plain folder.
    NotPlain,
    /// It could not be opened, given or checked.
    Failed(io::Error),
}

/// The entry that was refused, and why. Entries handed over before it stay handed over: each
/// was inside the folder.
#[derive(Debug)]
pub struct Refused {
    pub path: PathBuf,
    pub why: Why,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let path = self.path.display();
        match &self.why {
            Why::Link => write!(
                f,
                "{path} is a link, which is never followed or handed over"
            ),
            Why::NotPlain => write!(f, "{path} is not a plain file or folder"),
            Why::Failed(e) => write!(f, "{path} could not be handed to the account ({e})"),
        }
    }
}

impl std::error::Error for Refused {}

/// An entry of a folder, opened through the folder's handle without following it.
pub(crate) enum Opened {
    Missing,
    Link,
    /// Not a file or a folder (unix: a pipe, a socket, a device; Windows has none in a folder
    /// that is not a link).
    #[cfg(unix)]
    Other,
    #[cfg(unix)]
    File(std::os::fd::OwnedFd),
    #[cfg(windows)]
    File(std::fs::File),
    Dir(PlainDir),
}

/// Give `root/inside` to `account`, and when it is a folder everything under it. `inside` is
/// plain names (no `..`, no root); nothing there is not a refusal. `root` itself is never
/// given: it is the trusted start.
///
/// # Errors
/// The first entry refused (see [`Why`]).
pub fn give_within(root: &Path, inside: &Path, account: &Account) -> Result<(), Refused> {
    let (parent, at, last) = walk(root, inside)?;
    give_frames(
        vec![Frame {
            dir: parent,
            path: at,
            names: vec![last],
        }],
        account,
    )
}

/// The folder holding the last name of `inside`, reached from `root` through handles that never
/// follow a link; its path; and that last name.
pub(crate) fn walk(root: &Path, inside: &Path) -> Result<(PlainDir, PathBuf, String), Refused> {
    let refused = |path: &Path, why| Refused {
        path: path.to_path_buf(),
        why,
    };
    let whole = root.join(inside);
    let mut names = Vec::new();
    for part in inside.components() {
        let name = match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        };
        let Some(name) = name else {
            return Err(refused(
                &whole,
                Why::Failed(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a path inside the folder is plain names only",
                )),
            ));
        };
        names.push(name);
    }
    let Some((last, middle)) = names.split_last() else {
        return Err(refused(
            &whole,
            Why::Failed(io::Error::new(io::ErrorKind::InvalidInput, "nothing named")),
        ));
    };
    #[cfg(windows)]
    crate::windows_account::may_give();
    let mut parent = match PlainDir::open(root) {
        Ok(Some(dir)) => dir,
        Ok(None) => return Err(refused(root, why_not(root))),
        Err(e) => return Err(refused(root, Why::Failed(e))),
    };
    let mut at = root.to_path_buf();
    for name in middle {
        at.push(name);
        parent = match parent.open_child(name) {
            Ok(Some(dir)) => dir,
            Ok(None) => return Err(refused(&at, why_not(&at))),
            Err(e) => return Err(refused(&at, Why::Failed(e))),
        };
    }
    Ok((parent, at, (*last).to_owned()))
}

/// Why a folder on the way did not open as a plain folder; only for the report, the open
/// itself has already refused it.
fn why_not(path: &Path) -> Why {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Why::Link,
        _ => Why::NotPlain,
    }
}

struct Frame {
    dir: PlainDir,
    path: PathBuf,
    names: Vec<String>,
}

/// The open folder `dir` (at `path`) and everything under it given to `account`, each entry
/// through its own handle: the folder that was opened, never what its path names a moment later.
pub(crate) fn give_open(
    mut dir: PlainDir,
    path: PathBuf,
    account: &Account,
) -> Result<(), Refused> {
    let failed = |e| Refused {
        path: path.clone(),
        why: Why::Failed(e),
    };
    give(dir.inner().handle(), account, true).map_err(failed)?;
    let names = (&mut dir)
        .map(|entry| entry.map(|e| e.name))
        .collect::<io::Result<Vec<_>>>()
        .map_err(failed)?;
    give_frames(vec![Frame { dir, path, names }], account)
}

/// Depth first, one open folder per level: a deep tree holds one handle per level, a wide one
/// only its names.
fn give_frames(mut stack: Vec<Frame>, account: &Account) -> Result<(), Refused> {
    loop {
        let Some(frame) = stack.last_mut() else {
            return Ok(());
        };
        let Some(name) = frame.names.pop() else {
            stack.pop();
            continue;
        };
        let path = frame.path.join(&name);
        let failed = |e| Refused {
            path: path.clone(),
            why: Why::Failed(e),
        };
        match open_to_give(&frame.dir, &name).map_err(failed)? {
            Opened::Missing => {}
            Opened::Link => {
                return Err(Refused {
                    path,
                    why: Why::Link,
                });
            }
            #[cfg(unix)]
            Opened::Other => {
                return Err(Refused {
                    path,
                    why: Why::NotPlain,
                });
            }
            Opened::File(file) => give(&file, account, false).map_err(failed)?,
            Opened::Dir(mut dir) => {
                give(dir.inner().handle(), account, true).map_err(failed)?;
                // A name that is not text is left out by the listing: never entered, never
                // given (the log makes no such name).
                let names = (&mut dir)
                    .map(|entry| entry.map(|e| e.name))
                    .collect::<io::Result<Vec<_>>>()
                    .map_err(failed)?;
                stack.push(Frame { dir, path, names });
            }
        }
    }
}

#[cfg(windows)]
pub(crate) fn open_to_give(parent: &PlainDir, name: &str) -> io::Result<Opened> {
    parent.inner().open_to_give(name)
}

/// Give the open object, unless it already is the account's, and check it through the handle.
#[cfg(windows)]
pub(crate) fn give(file: &std::fs::File, account: &Account, directory: bool) -> io::Result<()> {
    use crate::windows_account::{give_handle, handle_owned_by};
    if handle_owned_by(file, account.sid())? {
        return Ok(());
    }
    give_handle(file, account.sid(), directory)?;
    if handle_owned_by(file, account.sid())? {
        Ok(())
    } else {
        Err(io::Error::other(
            "still not the account's after it was given",
        ))
    }
}

#[cfg(unix)]
pub(crate) fn open_to_give(parent: &PlainDir, name: &str) -> io::Result<Opened> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags};
    use rustix::io::Errno;
    const DIR: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);
    // Non-blocking and no controlling terminal: a pipe swapped in for the file opens at once
    // and is then refused by its type.
    const FILE: OFlags = OFlags::RDONLY
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK)
        .union(OFlags::NOCTTY)
        .union(OFlags::CLOEXEC);
    let at = parent.inner().handle();
    let stat = match rustix::fs::statat(at, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => stat,
        Err(Errno::NOENT) => return Ok(Opened::Missing),
        Err(e) => return Err(e.into()),
    };
    // What the name was a moment ago only picks the open; the open refuses a link itself and
    // the opened object is checked again.
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::Symlink => Ok(Opened::Link),
        FileType::Directory => match rustix::fs::openat(at, name, DIR, Mode::empty()) {
            Ok(fd) => Ok(Opened::Dir(PlainDir::from_inner(
                crate::plain_dir_unix::PlainDir::from_fd(fd),
            ))),
            Err(Errno::NOENT) => Ok(Opened::Missing),
            Err(Errno::LOOP) => Ok(Opened::Link),
            Err(Errno::NOTDIR) => Ok(Opened::Other),
            Err(e) => Err(e.into()),
        },
        FileType::RegularFile => match rustix::fs::openat(at, name, FILE, Mode::empty()) {
            Ok(fd) => {
                let opened = rustix::fs::fstat(&fd)?;
                Ok(
                    if FileType::from_raw_mode(opened.st_mode) != FileType::RegularFile {
                        Opened::Other
                    } else if opened.st_nlink != 1 {
                        Opened::Link
                    } else {
                        Opened::File(fd)
                    },
                )
            }
            Err(Errno::NOENT) => Ok(Opened::Missing),
            Err(Errno::LOOP) => Ok(Opened::Link),
            Err(e) => Err(e.into()),
        },
        _ => Ok(Opened::Other),
    }
}

/// Give the open object, unless it already is the account's, and check it through the
/// descriptor.
#[cfg(unix)]
pub(crate) fn give(
    fd: impl std::os::fd::AsFd,
    account: &Account,
    _directory: bool,
) -> io::Result<()> {
    let fd = fd.as_fd();
    let owned = |fd: std::os::fd::BorrowedFd<'_>| {
        rustix::fs::fstat(fd).map(|s| s.st_uid == account.uid() && s.st_gid == account.gid())
    };
    if owned(fd)? {
        return Ok(());
    }
    rustix::fs::fchown(
        fd,
        Some(rustix::fs::Uid::from_raw(account.uid())),
        Some(rustix::fs::Gid::from_raw(account.gid())),
    )?;
    if owned(fd)? {
        Ok(())
    } else {
        Err(io::Error::other(
            "still not the account's after it was given",
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// The account the tests give to: as root, an account that is not root ("nobody"'s ids), so
    /// an owner that changed is seen; otherwise the current account (only it can be given to).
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

    /// Whether `path` is the target's, read through the path without following it.
    fn is_targets(path: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let m = std::fs::symlink_metadata(path).expect("examined");
            let t = target();
            m.uid() == t.uid() && m.gid() == t.gid()
        }
        #[cfg(windows)]
        {
            crate::owned_by(path, &target()).expect("examined")
        }
    }

    /// Something outside the folder is untouched: as root on unix, still root's; on Windows,
    /// never given the protected owner and list `give_to` writes. (Unprivileged on unix the
    /// owner cannot change at all; the refusal itself is what is checked there.)
    fn untouched(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if rustix::process::geteuid().is_root() {
                let m = std::fs::metadata(path).expect("examined");
                assert_eq!(m.uid(), 0, "{} changed owner", path.display());
            }
        }
        #[cfg(windows)]
        assert!(
            !crate::owned_by(path, &target()).expect("examined"),
            "{} was handed over",
            path.display()
        );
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

    /// root/state (the trusted start) with log/ holding a file and a sub-folder with a file, and
    /// an outside folder with a secret file.
    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let log = state.join("log");
        std::fs::create_dir_all(log.join("sub")).unwrap();
        std::fs::write(log.join("segment"), b"x").unwrap();
        std::fs::write(log.join("sub").join("index"), b"x").unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(outside.join("log")).unwrap();
        std::fs::write(outside.join("secret"), b"x").unwrap();
        std::fs::write(outside.join("log").join("secret"), b"x").unwrap();
        (temp, state, outside)
    }

    #[test]
    fn a_plain_folder_and_everything_under_it_is_handed_over() {
        let (_temp, state, _) = layout();
        give_within(&state, Path::new("log"), &target()).expect("handed over");
        for path in ["log", "log/segment", "log/sub", "log/sub/index"] {
            assert!(is_targets(&state.join(path)), "{path}");
        }
        // Nothing there is nothing to give.
        give_within(&state, Path::new("gone"), &target()).expect("nothing to give");
    }

    #[test]
    fn a_planted_link_to_a_folder_is_refused_and_its_target_is_untouched() {
        let (_temp, state, outside) = layout();
        folder_link(&state.join("log").join("planted"), &outside);
        let e = give_within(&state, Path::new("log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::Link), "{e}");
        assert!(e.path.ends_with("planted"), "{e}");
        untouched(&outside);
        untouched(&outside.join("secret"));
    }

    #[test]
    fn a_link_as_the_folder_itself_is_refused() {
        let (_temp, state, outside) = layout();
        folder_link(&state.join("linked-log"), &outside);
        let e = give_within(&state, Path::new("linked-log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::Link), "{e}");
        untouched(&outside);
        untouched(&outside.join("secret"));
    }

    #[test]
    fn a_link_in_a_middle_component_is_refused_and_nothing_behind_it_changes() {
        let (_temp, state, outside) = layout();
        folder_link(&state.join("middle"), &outside);
        let e = give_within(&state, Path::new("middle/log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::Link), "{e}");
        assert!(e.path.ends_with("middle"), "{e}");
        untouched(&outside.join("log"));
        untouched(&outside.join("log").join("secret"));
    }

    #[test]
    fn a_hard_link_to_a_file_outside_is_refused() {
        let (_temp, state, outside) = layout();
        std::fs::hard_link(outside.join("secret"), state.join("log").join("hard")).unwrap();
        let e = give_within(&state, Path::new("log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::Link), "{e}");
        assert!(e.path.ends_with("hard"), "{e}");
        untouched(&outside.join("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn a_planted_link_to_a_file_is_refused_and_its_target_is_untouched() {
        let (_temp, state, outside) = layout();
        std::os::unix::fs::symlink(
            outside.join("secret"),
            state.join("log").join("sub").join("link"),
        )
        .unwrap();
        let e = give_within(&state, Path::new("log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::Link), "{e}");
        assert!(e.path.ends_with("sub/link"), "{e}");
        untouched(&outside.join("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_not_a_plain_file() {
        let (_temp, state, _) = layout();
        let made = std::process::Command::new("mkfifo")
            .arg(state.join("log").join("pipe"))
            .status()
            .unwrap();
        assert!(made.success());
        let e = give_within(&state, Path::new("log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::NotPlain), "{e}");
    }

    #[test]
    fn a_path_inside_is_plain_names_only() {
        let (_temp, state, _) = layout();
        for bad in ["", "..", "log/../..", "/etc"] {
            let e = give_within(&state, Path::new(bad), &target()).expect_err(bad);
            assert!(matches!(e.why, Why::Failed(_)), "{bad}: {e}");
        }
    }

    /// The tree's root must be a plain folder: a link there is refused before anything inside
    /// is opened.
    #[test]
    fn a_trusted_root_that_is_a_link_is_refused() {
        let (temp, state, _) = layout();
        let linked = temp.path().join("linked-state");
        folder_link(&linked, &state);
        let e = give_within(&linked, Path::new("log"), &target()).expect_err("refused");
        assert!(matches!(e.why, Why::Link), "{e}");
    }
}
