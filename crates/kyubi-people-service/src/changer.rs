//! Seal first, save second. The next store is written under a name of its own (given to the
//! service account when the change is made offline by root), its record is sealed, and only then
//! is it renamed into place. A change whose record cannot be sealed is not applied; a crash
//! between seal and rename is finished at the next start ([`recover`]).

use crate::protocol::{Reply, Request};
use crate::seal::Seal;
use kyubi_security::people::store::{PeopleError, Store, StoreFiles, digest, same_digest};
use kyubi_security::people::{Action, By, PeopleChange, Policy};

pub struct Changer<'a> {
    pub files: &'a StoreFiles,
    pub seal: &'a dyn Seal,
    /// The account new files are given to (the offline path), if any.
    pub account: Option<&'a kyubi_fs::Account>,
    /// Called once the record is sealed and before the store is renamed into place (the offline
    /// path closes its log and checks every file's owner here). An error leaves the live store
    /// as it was: the staged one goes.
    pub ready: Option<&'a dyn Fn() -> Result<(), PeopleError>>,
}

fn record(
    now_ms: i64,
    account: &str,
    action: Action,
    by: By,
    version: u64,
    digest: &[u8; 32],
) -> PeopleChange {
    PeopleChange {
        at_ms: now_ms,
        account: account.to_owned(),
        action,
        by,
        store_version: version,
        store_digest: kyubi_fs::hex::encode(digest),
    }
}

impl Changer<'_> {
    /// Make `next` the store: stage, seal, commit. Returns the record's position.
    ///
    /// # Errors
    /// The file cannot be written or the record cannot be sealed; the store is then unchanged.
    pub fn change(
        &self,
        next: &Store,
        account: &str,
        action: Action,
        by: By,
        now_ms: i64,
    ) -> Result<u64, PeopleError> {
        let staged = self.files.stage(next, self.account)?;
        let change = record(now_ms, account, action, by, next.version, &staged);
        let sealed = match self.seal.seal(&change) {
            Ok(position) => position,
            Err(_) => {
                self.files.discard();
                return Err(PeopleError::Unavailable);
            }
        };
        if let Some(ready) = self.ready
            && let Err(e) = ready()
        {
            self.files.discard();
            return Err(e);
        }
        self.files.commit()?;
        Ok(sealed)
    }

    /// Seal the store as it is (no file changes): after a refusal that has to be on record, or
    /// to take a store that changed outside Kyubi back under the log.
    ///
    /// # Errors
    /// The record cannot be sealed.
    pub fn seal_current(
        &self,
        store: &Store,
        current: &[u8; 32],
        account: &str,
        action: Action,
        by: By,
        now_ms: i64,
    ) -> Result<u64, PeopleError> {
        let change = record(now_ms, account, action, by, store.version, current);
        self.seal
            .seal(&change)
            .map_err(|_| PeopleError::Unavailable)
    }
}

/// What the start found.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// Store and log agree.
    Agree,
    /// A change was sealed but not saved: it is saved now.
    Reapplied,
    /// A staged store was never sealed: it was dropped.
    Dropped,
    /// The store is not what the log last sealed: sign-in by password is held until a box-local
    /// change seals it again.
    Changed,
}

/// Bring the store and the log into line: finish a sealed change, drop an unsealed one, and say
/// whether the live store is the one the log last sealed.
///
/// # Errors
/// The store or the log cannot be read.
pub fn recover(
    files: &StoreFiles,
    seal: &dyn Seal,
) -> Result<(Start, Store, [u8; 32]), PeopleError> {
    let last = seal.last().map_err(|_| PeopleError::Unavailable)?;
    let mut how = Start::Agree;
    if let Some((_, staged)) = files.pending()? {
        let sealed = last
            .as_ref()
            .is_some_and(|l| l.store_digest == kyubi_fs::hex::encode(&staged));
        if sealed {
            files.commit()?;
            how = Start::Reapplied;
        } else {
            files.discard();
            how = Start::Dropped;
        }
    }
    let (store, current) = files
        .load()?
        .unwrap_or_else(|| (Store::default(), digest(&[])));
    let agrees = match &last {
        Some(l) => l.store_digest == kyubi_fs::hex::encode(&current),
        // No record ever: only an empty store agrees with that.
        None => store.people.is_empty(),
    };
    if !agrees {
        how = Start::Changed;
    }
    Ok((how, store, current))
}

/// The words a refusal is printed with.
pub fn refusal(error: &PeopleError) -> Reply {
    let word = match error {
        PeopleError::NoSuchPerson => "no_such_person",
        PeopleError::Disabled => "disabled",
        PeopleError::Exists => "exists",
        PeopleError::StoreChanged => "store_changed",
        PeopleError::Unavailable => "unavailable",
        _ => "refused",
    };
    Reply::refused(word, error.to_string())
}

/// Apply one admin request to `store`. A request that changes nothing (`List`) returns its
/// reply at once. `held` is whether the store changed outside Kyubi: a change then first seals
/// it again, as a record of its own.
///
/// # Errors
/// Never as an error: refusals are replies.
/// What a request is applied to.
pub struct Ctx<'a> {
    pub store: &'a Store,
    pub current: &'a [u8; 32],
    pub held: bool,
    pub weaker: bool,
    pub policy: &'a Policy,
}

pub fn admin(
    changer: &Changer<'_>,
    ctx: &Ctx<'_>,
    request: &Request,
    by: &By,
    now_ms: i64,
) -> (Reply, Option<(Store, [u8; 32])>) {
    let Ctx {
        store,
        current,
        held,
        weaker,
        policy,
    } = *ctx;
    if let Request::List {} = request {
        return (
            Reply::List {
                rows: store
                    .list()
                    .into_iter()
                    .map(|row| crate::protocol::ListRow {
                        row,
                        last_sign_in_ms: None,
                    })
                    .collect(),
                held,
                weaker,
            },
            None,
        );
    }
    let outcome = (|| -> Result<(Reply, Store, [u8; 32]), PeopleError> {
        if held {
            changer.seal_current(store, current, "", Action::Resealed, by.clone(), now_ms)?;
        }
        match request {
            Request::List {} => Err(PeopleError::Unavailable),
            Request::Reset { name, drop_keys: _ } => {
                let reset = store.reset(name, now_ms, policy)?;
                let person = reset.store.people
                    [reset.store.find(name).ok_or(PeopleError::NoSuchPerson)?]
                .name
                .clone();
                let record = changer.change(
                    &reset.store,
                    &person,
                    Action::ResetIssued {
                        expires_at_ms: reset.expires_ms,
                        keys_dropped: reset.keys_dropped,
                    },
                    by.clone(),
                    now_ms,
                )?;
                let after = digest(&reset.store.to_bytes()?);
                let reply = Reply::Reset {
                    name: person,
                    code: reset.code.to_string(),
                    expires_at_ms: reset.expires_ms,
                    keys_dropped: reset.keys_dropped,
                    record,
                };
                Ok((reply, reset.store, after))
            }
            Request::Disable { name } | Request::Enable { name } => {
                let disabling = matches!(request, Request::Disable { .. });
                let next = if disabling {
                    store.disable(name)?
                } else {
                    store.enable(name)?
                };
                let person = next.people[next.find(name).ok_or(PeopleError::NoSuchPerson)?]
                    .name
                    .clone();
                let action = if disabling {
                    Action::Disabled
                } else {
                    Action::Enabled
                };
                let record = changer.change(&next, &person, action, by.clone(), now_ms)?;
                let after = digest(&next.to_bytes()?);
                Ok((
                    Reply::Done {
                        name: person,
                        record,
                    },
                    next,
                    after,
                ))
            }
        }
    })();
    match outcome {
        Ok((reply, next, after)) => (reply, Some((next, after))),
        Err(error) => (refusal(&error), None),
    }
}

/// Whether two digests are the same (constant time).
pub fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    same_digest(a, b)
}
