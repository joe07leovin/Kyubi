//! Folders listed without ever following a link.
//!
//! A folder is opened as a handle that refuses a link in its last component (unix: `O_NOFOLLOW`
//! with `O_DIRECTORY`; Windows: the reparse point itself is opened, then the handle is checked),
//! and is listed, and its children opened, through that handle. There is no moment between a
//! check and the open for a link to be swapped in: a folder that is a link at the instant it is
//! opened is not opened, whatever it was a moment before.
use std::io;
use std::path::Path;

#[cfg(unix)]
use crate::plain_dir_unix as imp;
#[cfg(windows)]
use crate::windows as imp;

/// What an entry of a folder is, without following it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file (a Windows reparse point that keeps its own bytes, such as a cloud
    /// placeholder, is one).
    File,
    /// A plain folder: not a link (on Windows, not a reparse point that stands for another path).
    Dir,
    /// A link of any kind, or anything that is not a file or a folder.
    Other,
}

/// One entry of a listed folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub kind: EntryKind,
    /// Bytes of a file; not meaningful for other kinds.
    pub len: u64,
    /// Last modified, in milliseconds since the Unix epoch (0 when not known).
    pub modified_ms: i64,
}

/// Whether a folder flagged a reparse point (or not) is a link to skip: only a name surrogate
/// tag is. A tag that cannot be read is skipped too (a folder not known to be plain is not
/// entered). The tag is read only for a flagged folder, through `tag`: the seam a test gives
/// tags on any platform.
pub fn stands_for_another_path(
    flagged: bool,
    tag: impl FnOnce() -> io::Result<Option<u32>>,
) -> bool {
    flagged
        && match tag() {
            Ok(Some(tag)) => crate::is_name_surrogate_tag(tag),
            Ok(None) => false,
            Err(_) => true,
        }
}

/// An open plain folder: not a link, and on Windows not a reparse point that stands for another
/// path (a junction, a mount point, a symbolic link). Other reparse points (a OneDrive
/// placeholder, a deduplicated folder) keep their own entries and are opened.
///
/// It is an iterator over its entries (`.` and `..` left out), in the order the filesystem gives
/// them, read a few at a time and never all at once.
pub struct PlainDir(imp::PlainDir);

impl PlainDir {
    pub(crate) fn from_inner(inner: imp::PlainDir) -> Self {
        Self(inner)
    }

    pub(crate) fn inner(&self) -> &imp::PlainDir {
        &self.0
    }

    pub(crate) fn into_inner(self) -> imp::PlainDir {
        self.0
    }

    /// Open the plain folder at `path`. `None` when there is none: it is gone, is not a folder,
    /// or is a link (the last component of the path is never followed).
    ///
    /// # Errors
    /// The folder exists and is plain but cannot be opened (permission denied, a read error).
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        imp::open(path).map(|dir| dir.map(Self))
    }

    /// Open the plain folder `name` inside this one, through this folder's handle. `None` as
    /// for [`PlainDir::open`]: gone, not a folder, or a link.
    ///
    /// # Errors
    /// `name` is not one plain component, or the folder cannot be opened.
    pub fn open_child(&self, name: &str) -> io::Result<Option<Self>> {
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a folder name is one plain component",
            ));
        }
        self.0.open_child(name).map(|dir| dir.map(Self))
    }
}

impl Iterator for PlainDir {
    type Item = io::Result<DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A link to a folder: a symbolic link on unix, a junction (which needs no privilege) on
    /// Windows.
    fn link(at: &Path, to: &Path) {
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

    fn unlink(at: &Path) {
        #[cfg(unix)]
        std::fs::remove_file(at).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(at).unwrap();
    }

    fn names(dir: PlainDir) -> Vec<(String, EntryKind)> {
        let mut all: Vec<_> = dir
            .map(|e| {
                let e = e.unwrap();
                (e.name, e.kind)
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// Only a reparse point that stands for another path is skipped: a OneDrive placeholder or a
    /// deduplicated folder carries the flag too and is listed. The tag is read only for a flagged
    /// folder, and a folder whose tag cannot be read is not entered.
    #[test]
    fn only_a_reparse_point_that_stands_for_another_path_is_skipped() {
        let tag = |t: u32| move || Ok(Some(t));
        assert!(
            stands_for_another_path(true, tag(0xA000_000C)),
            "symbolic link"
        );
        assert!(stands_for_another_path(true, tag(0xA000_0003)), "junction");
        assert!(
            !stands_for_another_path(true, tag(0x9000_701A)),
            "OneDrive placeholder"
        );
        assert!(
            !stands_for_another_path(true, tag(0x8000_0013)),
            "deduplicated"
        );
        assert!(
            !stands_for_another_path(true, || Ok(None)),
            "no longer a reparse point"
        );
        assert!(
            stands_for_another_path(true, || Err(io::ErrorKind::PermissionDenied.into())),
            "an unreadable tag is not entered"
        );
        assert!(
            !stands_for_another_path(false, || panic!("the tag of an unflagged folder is read")),
            "a plain folder"
        );
    }

    #[test]
    fn a_plain_folder_is_listed_with_what_each_entry_is() {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("file"), b"abc").unwrap();
        link(&root.join("linked"), &outside);
        let dir = PlainDir::open(&root).unwrap().unwrap();
        let listed: Vec<_> = dir.map(Result::unwrap).collect();
        let file = listed.iter().find(|e| e.name == "file").unwrap();
        assert_eq!((file.kind, file.len), (EntryKind::File, 3));
        assert!(file.modified_ms > 1_500_000_000_000, "{}", file.modified_ms);
        let mut kinds: Vec<_> = listed.iter().map(|e| (e.name.as_str(), e.kind)).collect();
        kinds.sort_by_key(|k| k.0);
        assert_eq!(
            kinds,
            [
                ("file", EntryKind::File),
                ("linked", EntryKind::Other),
                ("sub", EntryKind::Dir)
            ]
        );
    }

    #[test]
    fn a_link_a_file_or_nothing_is_not_a_plain_folder() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("file"), b"x").unwrap();
        let linked = temp.path().join("linked");
        link(&linked, &real);
        assert!(PlainDir::open(&real).unwrap().is_some());
        assert!(PlainDir::open(&linked).unwrap().is_none(), "a link");
        assert!(
            PlainDir::open(&real.join("file")).unwrap().is_none(),
            "a file"
        );
        assert!(
            PlainDir::open(&real.join("gone")).unwrap().is_none(),
            "nothing"
        );
        // The same through a parent's handle.
        link(&real.join("child-link"), temp.path());
        std::fs::create_dir_all(real.join("child")).unwrap();
        let parent = PlainDir::open(&real).unwrap().unwrap();
        assert!(parent.open_child("child").unwrap().is_some());
        assert!(parent.open_child("child-link").unwrap().is_none());
        assert!(parent.open_child("file").unwrap().is_none());
        assert!(parent.open_child("gone").unwrap().is_none());
    }

    #[test]
    fn a_child_name_is_one_plain_component() {
        let temp = tempfile::tempdir().unwrap();
        let dir = PlainDir::open(temp.path()).unwrap().unwrap();
        for bad in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
            let e = dir.open_child(bad).err().unwrap();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
    }

    /// The folder was a folder when the listing showed it, and a link when it is opened: it is
    /// not entered, because the open itself refuses a link, with no check before it to be
    /// outrun.
    #[test]
    fn a_folder_swapped_for_a_link_after_it_was_listed_is_not_entered() {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), b"x").unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let mut dir = PlainDir::open(&root).unwrap().unwrap();
        let first = dir.next().unwrap().unwrap();
        assert_eq!((first.name.as_str(), first.kind), ("sub", EntryKind::Dir));
        std::fs::remove_dir(root.join("sub")).unwrap();
        link(&root.join("sub"), &outside);
        assert!(dir.open_child("sub").unwrap().is_none());
        unlink(&root.join("sub"));
        assert!(outside.join("secret").exists());
    }

    /// The parent was swapped for a link after it was opened: a child is looked up in the folder
    /// the handle holds, never through the path, so the link's target is not entered.
    #[test]
    fn a_parent_swapped_for_a_link_after_it_was_opened_keeps_children_inside() {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(outside.join("child")).unwrap();
        std::fs::write(outside.join("child").join("escaped"), b"x").unwrap();
        let parent = temp.path().join("parent");
        std::fs::create_dir_all(parent.join("child")).unwrap();
        std::fs::write(parent.join("child").join("inside"), b"x").unwrap();
        let dir = PlainDir::open(&parent).unwrap().unwrap();
        let moved = temp.path().join("moved");
        std::fs::rename(&parent, &moved).unwrap();
        link(&parent, &outside);
        let child = dir.open_child("child").unwrap().unwrap();
        let listed: Vec<String> = names(child).into_iter().map(|(n, _)| n).collect();
        assert_eq!(listed, ["inside"], "the opened parent's own child");
        unlink(&parent);
    }

    #[test]
    fn an_empty_folder_lists_nothing() {
        let temp = tempfile::tempdir().unwrap();
        assert!(names(PlainDir::open(temp.path()).unwrap().unwrap()).is_empty());
    }
}
