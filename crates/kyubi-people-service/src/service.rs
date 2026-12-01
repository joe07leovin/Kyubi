//! The running service: the only writer of the people store while it runs. It holds the store's
//! lease for its life, keeps the current store in memory, answers the front door (through
//! [`PeoplePort`]) and the box's own commands (through the local channel, see `serve.rs`).

use crate::changer::{self, Changer};
use crate::protocol::{Reply, Request};
use crate::seal::Seal;
use kyubi_security::first_run::FirstRun;
use kyubi_security::people::limits::Limits;
use kyubi_security::people::migrate;
use kyubi_security::people::port::{PeoplePort, SignedIn};
use kyubi_security::people::store::{
    Password, PeopleError, Store, StoreFiles, checked_name, checked_password, hash_password,
};
use kyubi_security::people::{Action, By, LocalAdmin, Policy, code};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, Mutex};

struct State {
    store: Store,
    current: [u8; 32],
    held: bool,
}

pub struct PeopleService {
    files: StoreFiles,
    policy: Policy,
    seal: Arc<dyn Seal>,
    limits: Limits,
    rounds: NonZeroU32,
    /// A hash to check against when the name is unknown or has no password, so the time says
    /// nothing about who exists.
    dummy: Password,
    first_run: Option<Arc<FirstRun>>,
    state: Mutex<State>,
    /// Last sign-in per person, in memory (shown by `kyubi people list`).
    last_sign_in: Mutex<std::collections::HashMap<String, i64>>,
    /// Held for the life of the service: the offline path cannot take it.
    _lease: kyubi_fs::FileLease,
}

/// Who started the service and where: one value so a start takes few arguments.
pub struct Setup {
    pub dir: std::path::PathBuf,
    pub policy: Policy,
    pub seal: Arc<dyn Seal>,
    pub first_run: Option<Arc<FirstRun>>,
    /// The role the first admin gets when carried over (the front door settings' admin role).
    pub admin_role: Option<String>,
    pub rounds: NonZeroU32,
}

fn os_self() -> By {
    By::BoxLocal {
        os_account: "service".into(),
        os_id: "self".into(),
        how: "migration".into(),
    }
}

impl PeopleService {
    fn signed(person: &kyubi_security::people::store::Person) -> SignedIn {
        SignedIn {
            name: person.name.clone(),
            caller: person.caller.clone(),
            role: person.role.clone(),
            epoch: person.epoch,
        }
    }

    /// Take the store: its lease, a sealed change finished or dropped, the digest compared with
    /// the log, and the first admin carried over.
    ///
    /// # Errors
    /// The lease is held by another service, or the store or the log cannot be read.
    pub fn start(start: Setup, now_ms: i64) -> Result<Self, PeopleError> {
        let files = StoreFiles::new(&start.dir, &start.policy);
        std::fs::create_dir_all(&start.dir).map_err(|_| PeopleError::Unavailable)?;
        let lease = kyubi_fs::FileLease::acquire(&files.path()).map_err(|_| PeopleError::Busy)?;
        let (how, store, current) = changer::recover(&files, start.seal.as_ref())?;
        let service = Self {
            dummy: hash_password("a password nobody has", start.rounds)?,
            limits: Limits::new(start.policy),
            files,
            policy: start.policy,
            seal: start.seal,
            rounds: start.rounds,
            first_run: start.first_run,
            state: Mutex::new(State {
                store,
                current,
                held: how == changer::Start::Changed,
            }),
            last_sign_in: Mutex::new(std::collections::HashMap::new()),
            _lease: lease,
        };
        if let Some(role) = start.admin_role {
            service.adopt_first_admin(&role, now_ms)?;
        }
        Ok(service)
    }

    /// Whether the people file changed outside Kyubi and password sign-in is held.
    pub fn held(&self) -> bool {
        self.state.lock().map(|s| s.held).unwrap_or(true)
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    fn state(&self) -> Result<std::sync::MutexGuard<'_, State>, PeopleError> {
        self.state.lock().map_err(|_| PeopleError::Unavailable)
    }

    /// One request of the box's own command, from a peer the channel authenticated.
    pub fn admin(&self, request: &Request, by: &By, now_ms: i64) -> Reply {
        let Ok(mut state) = self.state() else {
            return changer::refusal(&PeopleError::Unavailable);
        };
        let changer = Changer {
            files: &self.files,
            seal: self.seal.as_ref(),
            account: None,
            ready: None,
        };
        let weaker = self.policy.local_admin == LocalAdmin::ServiceAccount;
        let (reply, next) = changer::admin(
            &changer,
            &changer::Ctx {
                store: &state.store,
                current: &state.current,
                held: state.held,
                weaker,
                policy: &self.policy,
            },
            request,
            by,
            now_ms,
        );
        if let Some((store, current)) = next {
            state.store = store;
            state.current = current;
            state.held = false;
        }
        let mut last = self.last_sign_in.lock().ok();
        if let (Reply::List { rows, .. }, Some(_)) = (&reply, last.as_mut()) {
            let _ = rows;
        }
        reply
    }

    /// Rows with the last sign-in of each, for the command's list.
    pub fn last_sign_in(&self, name: &str) -> Option<i64> {
        self.last_sign_in
            .lock()
            .ok()
            .and_then(|m| m.get(&name.to_lowercase()).copied())
    }

    fn seal_refusal(&self, reason: &str, now_ms: i64) {
        let Ok(state) = self.state() else { return };
        let changer = Changer {
            files: &self.files,
            seal: self.seal.as_ref(),
            account: None,
            ready: None,
        };
        // A refusal that cannot be sealed is still a refusal.
        let _ = changer.seal_current(
            &state.store,
            &state.current,
            "",
            Action::RedeemRefused {
                reason: reason.to_owned(),
            },
            By::Redeemed {
                code_issued_at_ms: 0,
            },
            now_ms,
        );
    }
}

impl PeoplePort for PeopleService {
    fn sign_in(
        &self,
        name: &str,
        password: &str,
        address: &str,
        now_ms: i64,
    ) -> Result<SignedIn, PeopleError> {
        let wrong = || {
            self.limits.wrong(name, address, now_ms);
            Err(PeopleError::WrongSignIn)
        };
        // Bounds first: an oversized name or password costs no hash.
        if name.len() > self.policy.name_chars * 4 || password.len() > self.policy.password_bytes {
            self.limits.wrong("", address, now_ms);
            return Err(PeopleError::WrongSignIn);
        }
        self.limits.sign_in_gate(name, address, now_ms)?;
        let found = {
            let state = self.state()?;
            if state.held {
                return Err(PeopleError::StoreChanged);
            }
            state
                .store
                .find(name)
                .map(|at| state.store.people[at].clone())
        };
        let _slot = self.limits.slot()?;
        let usable = found
            .as_ref()
            .filter(|p| p.enabled)
            .and_then(|p| p.password.as_ref());
        let ok = usable.unwrap_or(&self.dummy).verify(password) && usable.is_some();
        match (ok, found) {
            (true, Some(person)) => {
                self.limits.right(name);
                if let Ok(mut last) = self.last_sign_in.lock() {
                    last.insert(person.name.to_lowercase(), now_ms);
                }
                Ok(SignedIn {
                    name: person.name,
                    caller: person.caller,
                    role: person.role,
                    epoch: person.epoch,
                })
            }
            _ => wrong(),
        }
    }

    fn redeem(
        &self,
        code: &str,
        password: &str,
        address: &str,
        now_ms: i64,
    ) -> Result<SignedIn, PeopleError> {
        if let Err(limit) = self.limits.redeem_gate(address, now_ms) {
            self.seal_refusal("limit", now_ms);
            return Err(limit);
        }
        // Everything cheap is refused before any hash.
        let normal =
            code::normal(code, self.policy.code_typed_bytes).ok_or(PeopleError::CodeNotRight)?;
        checked_password(password, &self.policy)?;
        {
            let state = self.state()?;
            if state.held {
                return Err(PeopleError::StoreChanged);
            }
            state.store.code_owner(&normal, now_ms)?;
        }
        let hashed = {
            let _slot = self.limits.slot()?;
            hash_password(password, self.rounds)?
        };
        let mut state = self.state()?;
        // Looked up again under the lock: a code is spent once, whoever is first.
        let at = state.store.code_owner(&normal, now_ms)?;
        let issued = state.store.people[at]
            .code
            .as_ref()
            .map_or(0, |c| c.issued_ms);
        let next = state.store.redeemed(at, hashed);
        let name = next.people[at].name.clone();
        let changer = Changer {
            files: &self.files,
            seal: self.seal.as_ref(),
            account: None,
            ready: None,
        };
        changer.change(
            &next,
            &name,
            Action::PasswordSet,
            By::Redeemed {
                code_issued_at_ms: issued,
            },
            now_ms,
        )?;
        let current = kyubi_security::people::store::digest(&next.to_bytes()?);
        let person = next.people[at].clone();
        state.store = next;
        state.current = current;
        if let Ok(mut last) = self.last_sign_in.lock() {
            last.insert(person.name.to_lowercase(), now_ms);
        }
        Ok(SignedIn {
            name: person.name,
            caller: person.caller,
            role: person.role,
            epoch: person.epoch,
        })
    }

    fn live(&self, name: &str, epoch: u64) -> bool {
        self.state().is_ok_and(|s| {
            s.store
                .find(name)
                .map(|at| &s.store.people[at])
                .is_some_and(|p| p.enabled && p.epoch == epoch)
        })
    }

    fn password_chars(&self) -> usize {
        self.policy.password_chars
    }

    fn adopt_first_admin(&self, role: &str, now_ms: i64) -> Result<Option<SignedIn>, PeopleError> {
        let Some(first) = &self.first_run else {
            return Ok(None);
        };
        let Some(admin) = first
            .admin_credentials()
            .map_err(|_| PeopleError::Unavailable)?
        else {
            // Carried over before: say who they are.
            let name = first.admin_name().map_err(|_| PeopleError::Unavailable)?;
            let state = self.state()?;
            return Ok(name
                .and_then(|n| state.store.find(&n))
                .map(|at| Self::signed(&state.store.people[at])));
        };
        let mut state = self.state()?;
        if state.store.find(&admin.name).is_none() {
            checked_name(&admin.name, &self.policy)?;
            let next = state
                .store
                .with_person(migrate::carried(admin.clone(), role), &self.policy)?;
            let changer = Changer {
                files: &self.files,
                seal: self.seal.as_ref(),
                account: None,
                ready: None,
            };
            changer.change(&next, &admin.name, Action::Migrated, os_self(), now_ms)?;
            state.current = kyubi_security::people::store::digest(&next.to_bytes()?);
            state.store = next;
        }
        // Saved and sealed: the password stays nowhere else.
        first
            .release_admin_secret()
            .map_err(|_| PeopleError::Unavailable)?;
        Ok(state
            .store
            .find(&admin.name)
            .map(|at| Self::signed(&state.store.people[at])))
    }
}

/// The people service's directory is the state folder; the store is `people.json` in it.
pub fn store_path(dir: &Path) -> std::path::PathBuf {
    dir.join(kyubi_security::people::store::FILE)
}
