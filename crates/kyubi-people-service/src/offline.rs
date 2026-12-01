//! The offline path: the service is stopped, so the command (run as root or an elevated
//! Administrator) takes the store's lease, applies the change and seals it in the access log
//! itself. Everything it creates is given to the service account before it is renamed into
//! place, then every file it touched is checked, so the service can append and rename
//! afterwards.

use crate::changer::{self, Changer, Ctx, Start};
use crate::protocol::{Reply, Request};
use crate::seal::Seal;
use kyubi_security::local::{ChannelError, Peer};
use kyubi_security::people::store::{PeopleError, StoreFiles};
use kyubi_security::people::{By, LocalAdmin, Policy};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum OfflineError {
    /// The service holds the store: use the local channel, never write the files.
    #[error("the service is running and holds the people store; use the local channel")]
    ServiceRunning,
    /// Not root and not an elevated Administrator.
    #[error("{0}")]
    NotAllowed(ChannelError),
    /// The service account named in the installed places is not known to this system. Nothing
    /// was changed.
    #[error("the service account {0:?} cannot be resolved; nothing was changed ({1})")]
    NoAccount(String, std::io::Error),
    /// A change could not be made; the store and the log are as they were.
    #[error("{0}")]
    Change(PeopleError),
    /// The change was made and sealed, but a file it touched is not the service account's: the
    /// service may not be able to use it. The files are named.
    #[error("the change counts as not done: {0} is not owned by the service account")]
    NotOwned(PathBuf),
}

/// What an offline change is made with.
pub struct Offline<'a> {
    /// The state folder (the people store is `people.json` in it).
    pub dir: &'a Path,
    pub policy: Policy,
    /// The access log, opened so that files it creates are given to the service account.
    pub seal: &'a dyn Seal,
    /// The service account's name, from the installed places.
    pub account: &'a str,
    /// Proves, from the operating system, that this process is root or elevated, and who it is.
    pub identity: &'a dyn Fn() -> Result<Peer, ChannelError>,
    /// Files the access log made or changed (the segments, the index, the checkpoint), to be
    /// checked after the change.
    pub log_files: &'a dyn Fn() -> Vec<PathBuf>,
}

impl Offline<'_> {
    /// Apply `request`.
    ///
    /// # Errors
    /// See [`OfflineError`]. A refusal of the request itself (no such person) is a `Reply`.
    pub fn run(&self, request: &Request, now_ms: i64) -> Result<Reply, OfflineError> {
        let peer = (self.identity)().map_err(OfflineError::NotAllowed)?;
        // Resolved before anything is created: an unknown account leaves every byte as it was.
        let account = kyubi_fs::Account::resolve(self.account)
            .map_err(|e| OfflineError::NoAccount(self.account.to_owned(), e))?;
        let files = StoreFiles::new(self.dir, &self.policy);
        // Read-only needs no lease; a change does.
        let reading = matches!(request, Request::List {});
        let lease = if reading {
            None
        } else {
            ensure_lock(&lock_path(&files.path()), &account)
                .map_err(|_| OfflineError::Change(PeopleError::Unavailable))?;
            let lease = kyubi_fs::FileLease::acquire(&files.path()).map_err(|e| {
                if e.kind() == std::io::ErrorKind::WouldBlock {
                    OfflineError::ServiceRunning
                } else {
                    OfflineError::Change(PeopleError::Unavailable)
                }
            })?;
            Some(lease)
        };
        let (how, store, current) = if reading {
            let (store, current) =
                files
                    .load()
                    .map_err(OfflineError::Change)?
                    .unwrap_or_else(|| {
                        (
                            Default::default(),
                            kyubi_security::people::store::digest(&[]),
                        )
                    });
            (Start::Agree, store, current)
        } else {
            changer::recover(&files, self.seal).map_err(OfflineError::Change)?
        };
        let by = By::BoxLocal {
            os_account: peer.os_account,
            os_id: peer.os_id,
            how: "offline".into(),
        };
        let change = Changer {
            files: &files,
            seal: self.seal,
            account: Some(&account),
        };
        let (reply, next) = changer::admin(
            &change,
            &Ctx {
                store: &store,
                current: &current,
                held: how == Start::Changed,
                weaker: self.policy.local_admin == LocalAdmin::ServiceAccount,
                policy: &self.policy,
            },
            request,
            &by,
            now_ms,
        );
        if next.is_some() {
            let mut touched = vec![files.path(), lock_path(&files.path())];
            touched.extend((self.log_files)());
            for path in touched {
                match kyubi_fs::owned_by(&path, &account) {
                    Ok(true) => {}
                    _ => return Err(OfflineError::NotOwned(path)),
                }
            }
        }
        drop(lease);
        Ok(reply)
    }
}

/// Whether a running service holds the store (its lease is taken). A lock file that does not
/// exist is no service: the offline path makes it, given to the service account. Never creates
/// anything.
pub fn service_holds_store(dir: &Path) -> bool {
    let lock = lock_path(&dir.join(kyubi_security::people::store::FILE));
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock)
    else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(_) => false,
    }
}

fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    path.with_file_name(name)
}

/// Make the lock file if there is none, under a temporary name given to the service account
/// before it is renamed into place: it is never at its own name owned by root.
fn ensure_lock(lock: &Path, account: &kyubi_fs::Account) -> std::io::Result<()> {
    if lock.exists() {
        return Ok(());
    }
    // The one safe-save, given to the account before it is named.
    kyubi_fs::save_private_for(lock, b"", account)
}
