//! The offline path: the service is stopped, so the command (run as root or an elevated
//! Administrator) takes the store's lease, opens the access log itself, applies the change and
//! seals it. In this order:
//!
//! 1. Who is asking, from the operating system: before anything is opened, repaired or made.
//! 2. The service account, resolved; the lease taken.
//! 3. The access log opened (its recovery may repair files, as root); every file of the log, the
//!    lock and the store given back to the service account and checked. A file that cannot be
//!    is a refusal before anything is sealed.
//! 4. The next store staged (given to the account before it is named), its record sealed.
//! 5. The log closed (its `ACKED` written), every file given back and checked again; only then
//!    is the next store renamed into place. A file that is not the account's leaves the live
//!    store as it was.

use crate::changer::{self, Changer, Ctx, Start};
use crate::protocol::{Reply, Request};
use crate::seal::{Seal, SealError};
use kyubi_security::local::{ChannelError, Peer};
use kyubi_security::people::store::{PeopleError, StoreFiles};
use kyubi_security::people::{By, LocalAdmin, Policy};
use std::cell::RefCell;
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
    /// The access log cannot be opened. Nothing was changed.
    #[error("the access log cannot be opened; nothing was changed ({0})")]
    Log(SealError),
    /// A change could not be made; the store and the log are as they were.
    #[error("{0}")]
    Change(PeopleError),
    /// A file the change touched is not the service account's and could not be given back: the
    /// service could not use it. The people store is as it was.
    #[error("the change was not made: {0} is not owned by the service account")]
    NotOwned(PathBuf),
}

/// The access log as the offline path holds it: it seals, names its files, and closes.
pub trait OfflineLog: Seal {
    /// Every folder and file of the log.
    fn files(&self) -> Vec<PathBuf>;

    /// Write what the log keeps for its next open (`ACKED`) and close it; no seal after.
    ///
    /// # Errors
    /// The log could not be closed cleanly.
    fn close(&self) -> Result<(), SealError>;
}

/// Opens the access log, its new files given to the account.
pub type OpenLog<'a> =
    dyn Fn(&kyubi_fs::Account) -> Result<Box<dyn OfflineLog + 'a>, SealError> + 'a;

/// What an offline change is made with.
pub struct Offline<'a> {
    /// The state folder (the people store is `people.json` in it).
    pub dir: &'a Path,
    pub policy: Policy,
    /// The service account's name, from the installed places.
    pub account: &'a str,
    /// Proves, from the operating system, that this process is root or elevated, and who it is.
    pub identity: &'a dyn Fn() -> Result<Peer, ChannelError>,
    /// Opens the access log; called only after the identity, the account and the lease, and
    /// only for a change.
    pub open_log: &'a OpenLog<'a>,
}

/// Give every path back to the account where it is not the account's, and check it: the first
/// that still is not.
fn owned(paths: &[PathBuf], account: &kyubi_fs::Account) -> Result<(), PathBuf> {
    for path in paths {
        let mine = matches!(kyubi_fs::owned_by(path, account), Ok(true));
        if !mine
            && (kyubi_fs::give_to(path, account).is_err()
                || !matches!(kyubi_fs::owned_by(path, account), Ok(true)))
        {
            return Err(path.clone());
        }
    }
    Ok(())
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
        let weaker = self.policy.local_admin == LocalAdmin::ServiceAccount;
        // Read-only needs no lease and no log: nothing is opened, repaired or sealed.
        if matches!(request, Request::List {}) {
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
            let unused = crate::seal::MemorySeal::default();
            let (reply, _) = changer::admin(
                &Changer {
                    files: &files,
                    seal: &unused,
                    account: None,
                    ready: None,
                },
                &Ctx {
                    store: &store,
                    current: &current,
                    held: false,
                    weaker,
                    policy: &self.policy,
                },
                request,
                &by(peer),
                now_ms,
            );
            return Ok(reply);
        }
        let lock = lock_path(&files.path());
        ensure_lock(&lock, &account).map_err(|_| OfflineError::Change(PeopleError::Unavailable))?;
        let lease = kyubi_fs::FileLease::acquire(&files.path()).map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock {
                OfflineError::ServiceRunning
            } else {
                OfflineError::Change(PeopleError::Unavailable)
            }
        })?;
        let log = (self.open_log)(&account).map_err(OfflineError::Log)?;
        let touched = || {
            let mut all = vec![lock.clone()];
            all.extend(
                [files.path(), files.next_path()]
                    .into_iter()
                    .filter(|p| p.exists()),
            );
            all.extend(log.files());
            all
        };
        // What the log's open made or repaired is the account's before anything is sealed.
        if let Err(path) = owned(&touched(), &account) {
            let _ = log.close();
            return Err(OfflineError::NotOwned(path));
        }
        let (how, store, current) = match changer::recover(&files, log.as_ref()) {
            Ok(found) => found,
            Err(e) => {
                let _ = log.close();
                return Err(OfflineError::Change(e));
            }
        };
        // After the seal: the log closed, everything given back and checked, then the rename.
        let refused: RefCell<Option<PathBuf>> = RefCell::new(None);
        let ready = || -> Result<(), PeopleError> {
            let closed = log.close();
            if let Err(path) = owned(&touched(), &account) {
                *refused.borrow_mut() = Some(path);
                return Err(PeopleError::Unavailable);
            }
            closed.map_err(|_| PeopleError::Unavailable)
        };
        let change = Changer {
            files: &files,
            seal: log.as_ref(),
            account: Some(&account),
            ready: Some(&ready),
        };
        let (reply, _) = changer::admin(
            &change,
            &Ctx {
                store: &store,
                current: &current,
                held: how == Start::Changed,
                weaker,
                policy: &self.policy,
            },
            request,
            &by(peer),
            now_ms,
        );
        let _ = log.close();
        drop(lease);
        if let Some(path) = refused.into_inner() {
            return Err(OfflineError::NotOwned(path));
        }
        Ok(reply)
    }
}

fn by(peer: Peer) -> By {
    By::BoxLocal {
        os_account: peer.os_account,
        os_id: peer.os_id,
        how: "offline".into(),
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
