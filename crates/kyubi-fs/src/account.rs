//! Giving a file to another account: the offline fix of a stopped service is made by root or an
//! elevated Administrator, and what it creates must belong to the account the service runs
//! as, or the service could not append or rename it afterwards.
use std::io;
use std::path::Path;

/// An operating system account, resolved to what the platform checks ownership by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    #[cfg(unix)]
    uid: u32,
    #[cfg(unix)]
    gid: u32,
    #[cfg(windows)]
    sid: Vec<u8>,
}

#[cfg(unix)]
impl Account {
    /// The account called `name` (a user name).
    ///
    /// # Errors
    /// The name is empty or holds a NUL, or the system knows no such user.
    #[allow(unsafe_code)]
    pub fn resolve(name: &str) -> io::Result<Self> {
        let c = std::ffi::CString::new(name)
            .ok()
            .filter(|_| !name.is_empty())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not an account name"))?;
        let mut buffer = vec![0_u8; 16 * 1024];
        // SAFETY: zeroed passwd is a valid out value for getpwnam_r, which fills it.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: every pointer is valid for the stated lengths and outlives the call.
        let status = unsafe {
            libc::getpwnam_r(
                c.as_ptr(),
                &mut entry,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut found,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        if found.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the system knows no such account",
            ));
        }
        Ok(Self {
            uid: entry.pw_uid,
            gid: entry.pw_gid,
        })
    }

    /// The account of this process (tests, and the container mode's own account).
    pub fn current() -> Self {
        let owner = rustix::process::getuid().as_raw();
        let group = rustix::process::getgid().as_raw();
        Self {
            uid: owner,
            gid: group,
        }
    }

    /// The account with these ids.
    pub fn from_ids(uid: u32, gid: u32) -> Self {
        Self { uid, gid }
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }

    pub fn gid(&self) -> u32 {
        self.gid
    }
}

/// Give `path` (never following a link at the last step) to `account`, to its user and group.
///
/// # Errors
/// The file is missing or the system refuses the change.
#[cfg(unix)]
pub fn give_to(path: &Path, account: &Account) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a link is not given away",
        ));
    }
    rustix::fs::chownat(
        rustix::fs::CWD,
        path,
        Some(rustix::fs::Uid::from_raw(account.uid)),
        Some(rustix::fs::Gid::from_raw(account.gid)),
        rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
    )
    .map_err(io::Error::from)
}

/// Whether `path` belongs to `account`.
///
/// # Errors
/// The file cannot be examined.
#[cfg(unix)]
pub fn owned_by(path: &Path, account: &Account) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::symlink_metadata(path)?;
    Ok(metadata.uid() == account.uid && metadata.gid() == account.gid)
}

#[cfg(windows)]
impl Account {
    /// The account called `name` (`NT SERVICE\Kyubi`, `DOMAIN\user`, or a plain user name).
    ///
    /// # Errors
    /// The name is empty or unknown to the system.
    pub fn resolve(name: &str) -> io::Result<Self> {
        crate::windows_account::resolve_account(name).map(|sid| Self { sid })
    }
    /// The account's SID, as bytes.
    pub fn sid(&self) -> &[u8] {
        &self.sid
    }
}

/// Give `path` to `account`: it becomes the owner and the file gets the protected DACL the
/// installer gives the data folder (Administrators, SYSTEM and the account, full access).
///
/// # Errors
/// The file is missing or the system refuses the change.
#[cfg(windows)]
pub fn give_to(path: &Path, account: &Account) -> io::Result<()> {
    crate::windows_account::give_to(path, account.sid())
}

/// Whether `path` is owned by `account` with the protected DACL [`give_to`] writes.
///
/// # Errors
/// The file cannot be examined.
#[cfg(windows)]
pub fn owned_by(path: &Path, account: &Account) -> io::Result<bool> {
    crate::windows_account::owned_by(path, account.sid())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_given_to_the_account_that_already_has_it_and_checked_by_owner() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("file");
        std::fs::write(&path, b"x").expect("file");
        let me = Account::current();
        assert!(owned_by(&path, &me).expect("examined"));
        give_to(&path, &me).expect("given");
        assert!(
            !owned_by(&path, &Account::from_ids(me.uid().wrapping_add(1), 0)).expect("examined")
        );
    }

    #[test]
    fn a_link_is_never_given_away_and_a_stranger_cannot_be_given_a_file_without_root() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("file");
        std::fs::write(&path, b"x").expect("file");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).expect("link");
        let me = Account::current();
        assert!(give_to(&link, &me).is_err(), "a link is not given");
        if me.uid() != 0 {
            let other = Account::from_ids(me.uid().wrapping_add(1), me.uid().wrapping_add(1));
            assert!(
                give_to(&path, &other).is_err(),
                "only root gives files away"
            );
            assert!(
                owned_by(&path, &me).expect("examined"),
                "and the file is still ours"
            );
        }
    }

    #[test]
    fn an_account_is_resolved_by_name_and_an_unknown_or_malformed_name_is_refused() {
        assert!(Account::resolve("root").is_ok_and(|a| a.uid() == 0));
        assert!(Account::resolve("kyubi-no-such-account-xyz").is_err());
        assert!(Account::resolve("").is_err());
        assert!(Account::resolve("a\0b").is_err());
    }

    #[test]
    fn a_private_save_for_an_account_names_the_file_only_after_giving_it() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("saved");
        let me = Account::current();
        crate::save_private_for(&path, b"secret", &me).expect("saved");
        assert!(owned_by(&path, &me).expect("examined"));
        assert_eq!(std::fs::read(&path).expect("read"), b"secret");
        if me.uid() != 0 {
            let other = Account::from_ids(me.uid().wrapping_add(1), me.uid().wrapping_add(1));
            let refused = dir.path().join("refused");
            assert!(crate::save_private_for(&refused, b"x", &other).is_err());
            assert!(!refused.exists(), "no file at the live name");
            assert_eq!(
                std::fs::read_dir(dir.path()).expect("dir").count(),
                1,
                "no temporary is left behind"
            );
        }
    }
}
