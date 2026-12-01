//! The offline path: the service is stopped, so the command (run as root or an elevated
//! Administrator) takes the store's lease, opens the access log itself, applies the change and
//! seals it. In this order:
//!
//! 1. Who is asking, from the operating system: before anything is opened, repaired or made.
//! 2. The service account, resolved; the lease taken.
//! 3. Before the access log is opened as root, its folder is held by its handle and it and every
//!    file in it given to the service account through their own handles and checked: a link, a
//!    file with a second name or anything that is not a plain file or folder is refused, never
//!    opened or given. The log is then opened (its recovery may repair files) only through that
//!    held handle, one plain name at a time, never following a link: a link swapped in after the
//!    check is refused when it is opened, and the folder swapped for a link changes nothing,
//!    because nothing is looked up through its path again. The lock and the store are given
//!    back and checked the same way. Every one is reached from the state folder through handles
//!    that never follow a link.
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
    /// Before anything was sealed, an entry of the state folder or the access log could not be
    /// handed to the service account (a link, a file with a second name, something that is not
    /// a plain file or folder, or the system refused). Nothing was changed.
    #[error(
        "nothing was changed: {0}. Only plain files and folders of the service account belong          there; remove it and run the same command again"
    )]
    Refused(kyubi_fs::Refused),
    /// After the record was sealed, an entry could not be handed back to the service account:
    /// the people store was left as it was, so it no longer matches the last sealed record and
    /// password sign-in is held at the next start until a box-local change seals it again.
    #[error(
        "the change was not made: {0}. Its record is sealed in the access log but the people          store was left as it was, so password sign-in will be held when Kyubi next starts.          Remove that entry (only plain files and folders of the service account belong there)          and run the same command again before starting Kyubi: it seals the store again and          lifts the hold"
    )]
    NotOwned(kyubi_fs::Refused),
}

/// The access log as the offline path holds it: it seals, names its folder, and closes.
pub trait OfflineLog: Seal {
    /// The folder the log keeps all its files in, inside the state folder.
    fn dir(&self) -> PathBuf;

    /// Write what the log keeps for its next open (`ACKED`) and close it; no seal after.
    ///
    /// # Errors
    /// The log could not be closed cleanly.
    fn close(&self) -> Result<(), SealError>;
}

/// Opens the access log in its folder, held and checked: every file of it, and every file it
/// makes, only through that handle; new files given to the account.
pub type OpenLog<'a> = dyn Fn(&kyubi_fs::Account, kyubi_fs::HeldDir) -> Result<Box<dyn OfflineLog + 'a>, SealError>
    + 'a;

/// What an offline change is made with.
pub struct Offline<'a> {
    /// The state folder (the people store is `people.json` in it).
    pub dir: &'a Path,
    pub policy: Policy,
    /// The service account's name, from the installed places.
    pub account: &'a str,
    /// Proves, from the operating system, that this process is root or elevated, and who it is.
    pub identity: &'a dyn Fn() -> Result<Peer, ChannelError>,
    /// The access log's folder, inside the state folder (plain names).
    pub log: &'a Path,
    /// Opens the access log; called only after the identity, the account and the lease, and
    /// only for a change.
    pub open_log: &'a OpenLog<'a>,
}

/// Give each of `paths` (and everything under a folder among them) back to the account where it
/// is not the account's, and check it. The state folder `dir` is the trusted start (its own
/// path is the installer's, outside the account's reach); every path is reached from it through
/// handles that never follow a link, and each entry is given through its own handle. The first
/// refused.
fn owned(
    dir: &Path,
    paths: &[PathBuf],
    account: &kyubi_fs::Account,
) -> Result<(), kyubi_fs::Refused> {
    for path in paths {
        let inside = path.strip_prefix(dir).map_err(|_| kyubi_fs::Refused {
            path: path.clone(),
            why: kyubi_fs::Why::Failed(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not inside the state folder",
            )),
        })?;
        kyubi_fs::give_within(dir, inside, account)?;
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
        let state = kyubi_fs::HeldDir::open(self.dir).map_err(OfflineError::Refused)?;
        let lock = lock_path(&files.path());
        let lease = take_lease(&state, &lock, &account)?;
        // Before the log is opened as root: its folder held, it and everything in it checked
        // and given through their own handles. The log is opened only through that handle.
        let held = kyubi_fs::HeldDir::make_within(self.dir, self.log, &account)
            .map_err(OfflineError::Refused)?;
        let log = (self.open_log)(&account, held).map_err(OfflineError::Log)?;
        // An entry that is not there is nothing to give.
        let touched = [lock.clone(), files.path(), files.next_path(), log.dir()];
        // What the log's open made or repaired is the account's before anything is sealed.
        if let Err(refused) = owned(self.dir, &touched, &account) {
            let _ = log.close();
            return Err(OfflineError::Refused(refused));
        }
        let (how, store, current) = match changer::recover(&files, log.as_ref()) {
            Ok(found) => found,
            Err(e) => {
                let _ = log.close();
                return Err(OfflineError::Change(e));
            }
        };
        // After the seal: the log closed, everything given back and checked, then the rename.
        let refused: RefCell<Option<kyubi_fs::Refused>> = RefCell::new(None);
        let ready = || -> Result<(), PeopleError> {
            let closed = log.close();
            if let Err(why) = owned(self.dir, &touched, &account) {
                *refused.borrow_mut() = Some(why);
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
        if let Some(why) = refused.into_inner() {
            return Err(OfflineError::NotOwned(why));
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
/// anything, and opens the lock only through the state folder's handle, never following a link
/// (a link there is no service: the offline path then refuses it).
pub fn service_holds_store(dir: &Path) -> bool {
    let lock = lock_path(&dir.join(kyubi_security::people::store::FILE));
    let Ok(state) = kyubi_fs::HeldDir::open(dir) else {
        return false;
    };
    let Some(name) = lock.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Ok(file) = state.open_file(name, true) else {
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

/// Take the store's lease through the state folder's handle: the lock file opened by its one
/// plain name, never following a link, and made when there is none (under a temporary name,
/// given to the service account through its handle, then named). A link, or a file with a
/// second name, at the lock's name is refused.
fn take_lease(
    state: &kyubi_fs::HeldDir,
    lock: &Path,
    account: &kyubi_fs::Account,
) -> Result<kyubi_fs::FileLease, OfflineError> {
    use std::io::ErrorKind;
    let unavailable = |_| OfflineError::Change(PeopleError::Unavailable);
    let name = lock
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(OfflineError::Change(PeopleError::Unavailable))?;
    let refused = |e: std::io::Error| match kyubi_fs::refusal(&e) {
        Some(why) => OfflineError::Refused(kyubi_fs::Refused {
            path: lock.to_path_buf(),
            why,
        }),
        None => OfflineError::Change(PeopleError::Unavailable),
    };
    let file = match state.open_file(name, true) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // Made under a temporary name and handed over before it is named: never at its own
            // name owned by root. Named only if the name is still free.
            let temp = format!("{name}.{}.new", std::process::id());
            let _ = state.remove(&temp);
            drop(state.create_new(&temp, account).map_err(unavailable)?);
            match state.rename_new(&temp, name) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    let _ = state.remove(&temp);
                }
                Err(e) => {
                    let _ = state.remove(&temp);
                    return Err(unavailable(e));
                }
            }
            state.open_file(name, true).map_err(refused)?
        }
        opened => opened.map_err(refused)?,
    };
    kyubi_fs::FileLease::hold(file).map_err(|e| {
        if e.kind() == ErrorKind::WouldBlock {
            OfflineError::ServiceRunning
        } else {
            OfflineError::Change(PeopleError::Unavailable)
        }
    })
}
