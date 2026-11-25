//! Admission and bounded progress for this engine's changes, independent of HTTP requests.
use super::{api, discard_mapping_draft};
use kyubi_core::SeqId;
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    path::PathBuf,
    sync::Mutex,
};

/// Held from review consumption through sealing, execution and temporary-draft cleanup.
pub(crate) struct Accepted {
    _slot: tokio::sync::OwnedSemaphorePermit,
    draft: Option<PathBuf>,
}
impl Drop for Accepted {
    fn drop(&mut self) {
        if let Some(draft) = &self.draft {
            discard_mapping_draft(draft);
        }
    }
}

struct Entry {
    caller: api::Caller,
    progress: api::Progress,
}
#[derive(Default)]
struct State {
    entries: BTreeMap<String, Entry>,
    /// Completion order, never identity order; contains terminal entries only.
    completed: VecDeque<String>,
}

pub(super) struct Changes {
    admission: kyubi_process::Admission,
    retained: NonZeroUsize,
    state: Mutex<State>,
}
impl Changes {
    pub(super) fn new(
        workers: NonZeroUsize,
        retained: NonZeroUsize,
    ) -> Result<Self, kyubi_process::AdmissionError> {
        Ok(Self {
            admission: kyubi_process::Admission::new(workers)?,
            retained,
            state: Mutex::new(State::default()),
        })
    }

    /// Refuse without consuming a review or accepting an unbounded pending spawn.
    pub(super) fn admit(&self) -> Result<Accepted, api::Error> {
        drop(self.state.lock().map_err(|_| api::Error::Unavailable)?);
        Ok(Accepted {
            _slot: self.admission.acquire().map_err(|_| api::Error::TryLater)?,
            draft: None,
        })
    }

    pub(super) fn own_draft(accepted: &mut Accepted, draft: PathBuf) {
        accepted.draft = Some(draft);
    }

    /// The sealed access position is durable across restarts, unlike an in-memory counter.
    pub(super) fn register(
        &self,
        _accepted: &Accepted,
        caller: &api::Caller,
        sealed: SeqId,
    ) -> Result<api::JobHandle, api::Error> {
        let handle = api::JobHandle {
            id: api::Name::new(format!("change-{}", sealed.get()))?,
        };
        let mut state = self.state.lock().map_err(|_| api::Error::Unavailable)?;
        if state.entries.contains_key(handle.id.as_str()) {
            return Err(api::Error::Unavailable);
        }
        state.entries.insert(
            handle.id.as_str().to_owned(),
            Entry {
                caller: caller.clone(),
                progress: api::Progress::Queued,
            },
        );
        Ok(handle)
    }

    /// Run on the engine's owned blocking worker. Neither acknowledgement loss nor a
    /// caller's cancellation releases admission while sealing or effects are still running.
    pub(super) fn execute(
        &self,
        caller: &api::Caller,
        accepted: Accepted,
        ready: tokio::sync::oneshot::Sender<Result<api::JobHandle, api::Error>>,
        seal: impl FnOnce() -> Result<SeqId, api::Error>,
        work: impl FnOnce(&api::JobHandle) -> Result<(), api::Error>,
    ) {
        let job = match seal().and_then(|sealed| self.register(&accepted, caller, sealed)) {
            Ok(job) => job,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let _ = ready.send(Ok(job.clone()));
        let progress = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&job))) {
            Ok(Ok(())) => api::Progress::Complete { result: None },
            Ok(Err(error)) => api::Progress::Failed { error },
            Err(_) => api::Progress::Failed {
                error: api::Error::Unavailable,
            },
        };
        if let Err(error) = self.finish(caller, &job, progress) {
            tracing::warn!("change progress could not be retained: {error:?}");
        }
        drop(accepted);
    }

    pub(super) fn finish(
        &self,
        caller: &api::Caller,
        handle: &api::JobHandle,
        progress: api::Progress,
    ) -> Result<(), api::Error> {
        let mut state = self.state.lock().map_err(|_| api::Error::Unavailable)?;
        let entry = state
            .entries
            .get_mut(handle.id.as_str())
            .filter(|entry| entry.caller == *caller)
            .ok_or(api::Error::NotFound)?;
        let was_terminal = terminal(&entry.progress);
        let is_terminal = terminal(&progress);
        if was_terminal && !is_terminal {
            return Err(api::Error::Conflict);
        }
        entry.progress = progress;
        if !was_terminal && is_terminal {
            state.completed.push_back(handle.id.as_str().to_owned());
        }
        while state.completed.len() > self.retained.get() {
            if let Some(oldest) = state.completed.pop_front() {
                state.entries.remove(&oldest);
            }
        }
        Ok(())
    }

    /// Missing history (including after a restart) says nothing about whether effects occurred.
    pub(super) fn progress(
        &self,
        caller: &api::Caller,
        handle: &api::JobHandle,
    ) -> Result<api::Progress, api::Error> {
        let state = self.state.lock().map_err(|_| api::Error::Unavailable)?;
        match state.entries.get(handle.id.as_str()) {
            Some(entry) if entry.caller == *caller => Ok(entry.progress.clone()),
            _ => Err(api::Error::NotFound),
        }
    }
}

fn terminal(progress: &api::Progress) -> bool {
    matches!(
        progress,
        api::Progress::Complete { .. } | api::Progress::Failed { .. }
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::{sync::Arc, time::Duration};

    fn who(name: &str) -> api::Caller {
        api::Caller {
            person: Some(api::Name::new(name).unwrap()),
            role: Some(api::Name::new("operator").unwrap()),
        }
    }
    fn count(value: usize) -> NonZeroUsize {
        NonZeroUsize::new(value).unwrap()
    }
    fn seq(value: u64) -> SeqId {
        SeqId::new(value).unwrap()
    }
    fn complete() -> api::Progress {
        api::Progress::Complete { result: None }
    }

    #[test]
    fn owned_changes_retain_active_handles_and_bound_a_long_completion_stream() {
        let changes = Changes::new(count(2), count(2)).unwrap();
        let caller = who("alice");
        let active = changes.admit().unwrap();
        let handle = changes.register(&active, &caller, seq(10_000)).unwrap();
        for value in 1..=1000 {
            let accepted = changes.admit().unwrap();
            let finished = changes.register(&accepted, &caller, seq(value)).unwrap();
            assert!(matches!(changes.admit(), Err(api::Error::TryLater)));
            changes.finish(&caller, &finished, complete()).unwrap();
            // Updating an existing terminal entry must not evict somebody else's active job.
            changes.finish(&caller, &finished, complete()).unwrap();
            assert_eq!(
                changes.progress(&caller, &handle),
                Ok(api::Progress::Queued)
            );
            let state = changes.state.lock().unwrap();
            assert!(state.entries.len() <= 3);
            assert!(state.completed.len() <= 2);
        }
        assert_eq!(
            changes.progress(&who("bob"), &handle),
            Err(api::Error::NotFound)
        );
        changes.finish(&caller, &handle, complete()).unwrap();
        drop(active);
        assert!(changes.admit().is_ok());
    }

    #[test]
    fn owned_changes_reap_by_completion_order_never_by_identity_or_start_order() {
        let changes = Changes::new(count(3), count(1)).unwrap();
        let caller = who("alice");
        let a = changes.admit().unwrap();
        let first = changes.register(&a, &caller, seq(2)).unwrap();
        let b = changes.admit().unwrap();
        let second = changes.register(&b, &caller, seq(10)).unwrap();
        let c = changes.admit().unwrap();
        let third = changes.register(&c, &caller, seq(3)).unwrap();
        changes.finish(&caller, &second, complete()).unwrap();
        changes.finish(&caller, &first, complete()).unwrap();
        assert_eq!(
            changes.progress(&caller, &second),
            Err(api::Error::NotFound)
        );
        assert_eq!(changes.progress(&caller, &third), Ok(api::Progress::Queued));
        assert_eq!(changes.progress(&caller, &first), Ok(complete()));
        changes.finish(&caller, &third, complete()).unwrap();
        assert_eq!(changes.progress(&caller, &first), Err(api::Error::NotFound));
        assert_eq!(changes.progress(&caller, &third), Ok(complete()));
    }

    #[test]
    fn owned_changes_survive_a_lost_caller_while_the_intent_is_still_sealing() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("review");
        std::fs::create_dir(&stage).unwrap();
        let draft = stage.join("draft.csv");
        std::fs::write(&draft, b"reviewed").unwrap();
        let witness = dir.path().join("effects");
        let changes = Arc::new(Changes::new(count(1), count(1)).unwrap());
        let mut accepted = changes.admit().unwrap();
        Changes::own_draft(&mut accepted, draft.clone());
        let (entered, waiting) = std::sync::mpsc::channel();
        let (release, proceed) = std::sync::mpsc::channel();
        let (reply, gone) = tokio::sync::oneshot::channel();
        drop(gone);
        let owner = changes.clone();
        let effect = witness.clone();
        let worker = std::thread::spawn(move || {
            owner.execute(
                &who("alice"),
                accepted,
                reply,
                || {
                    entered.send(()).unwrap();
                    proceed.recv().unwrap();
                    Ok(seq(1))
                },
                |_| std::fs::write(effect, b"once").map_err(|_| api::Error::Unavailable),
            );
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(changes.admit(), Err(api::Error::TryLater)));
        assert!(draft.exists());
        assert!(!witness.exists());
        release.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(std::fs::read(witness).unwrap(), b"once");
        assert!(!stage.exists());
        assert!(changes.admit().is_ok());
        let handle = api::JobHandle {
            id: api::Name::new("change-1").unwrap(),
        };
        assert_eq!(changes.progress(&who("alice"), &handle), Ok(complete()));
    }

    #[test]
    fn owned_changes_refuse_failed_audit_and_keep_panics_terminal_without_claiming_no_effect() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Changes::new(count(1), count(1)).unwrap();
        let caller = who("alice");
        let (ready, response) = tokio::sync::oneshot::channel();
        changes.execute(
            &caller,
            changes.admit().unwrap(),
            ready,
            || Err(api::Error::AuditUnavailable),
            |_| panic!("work must never run without a sealed intent"),
        );
        assert_eq!(
            response.blocking_recv().unwrap(),
            Err(api::Error::AuditUnavailable)
        );
        assert!(changes.state.lock().unwrap().entries.is_empty());
        let witness = dir.path().join("effect-before-panic");
        let (ready, response) = tokio::sync::oneshot::channel();
        changes.execute(
            &caller,
            changes.admit().unwrap(),
            ready,
            || Ok(seq(2)),
            |_| {
                std::fs::write(&witness, b"effect").unwrap();
                panic!("controlled worker panic after an effect")
            },
        );
        let handle = response.blocking_recv().unwrap().unwrap();
        assert_eq!(
            changes.progress(&caller, &handle),
            Ok(api::Progress::Failed {
                error: api::Error::Unavailable
            })
        );
        assert_eq!(std::fs::read(witness).unwrap(), b"effect");
        assert!(changes.admit().is_ok());
    }
}
