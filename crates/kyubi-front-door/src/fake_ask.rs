//! Ask's setup and uploads in the simulator: the provider chosen, whether a key was given (never
//! the key), reviews held until applied, and uploads as entries only. No file, store or network.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, sync::Mutex};

/// The simulator's Ask: off until a person chooses.
pub(crate) struct AskSim {
    at_ms: i64,
    /// Upload limits, from the shipped settings.
    uploads: Uploads,
    state: Mutex<State>,
}

struct State {
    provider: AskProvider,
    key_stored: bool,
    version: u64,
    reviews: BTreeMap<[u8; 32], (Caller, AskProvider, bool, u64)>,
    uploads: Vec<UploadView>,
}

const STEP: &str = "Start a local chat server on this computer, CPU only: llama-server -m <model.gguf> -ngl 0 --port 8080. Kyubi does not download the model: get a GGUF model from a publisher you trust and check its SHA-256 against theirs.";
/// The shipped Ask settings; the simulator takes its upload limits from their `[uploads]`.
const SHIPPED: &str = include_str!("../../../config/ask-setup.toml");

/// The upload limits of the shipped settings (`[uploads]` in config/ask-setup.toml).
#[derive(serde::Deserialize)]
struct Uploads {
    max_bytes: usize,
    media_types: Vec<String>,
    per_question: u64,
}

#[derive(serde::Deserialize)]
struct Shipped {
    uploads: Uploads,
}

fn shipped_uploads() -> Result<Uploads, Error> {
    toml::from_str::<Shipped>(SHIPPED)
        .map(|shipped| shipped.uploads)
        .map_err(|_| Error::Unavailable)
}

fn digest(bytes: &[u8]) -> Digest {
    Digest(kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()))
}

impl AskSim {
    pub(crate) fn new(at_ms: i64) -> Result<Self, Error> {
        Ok(Self {
            at_ms,
            uploads: shipped_uploads()?,
            state: Mutex::new(State {
                provider: AskProvider::Off,
                key_stored: false,
                version: 0,
                reviews: BTreeMap::new(),
                uploads: Vec::new(),
            }),
        })
    }

    /// Back to the state it started in: off, no key, no reviews, no uploads.
    pub(crate) fn reset(&self) -> Result<(), Error> {
        let fresh = Self::new(self.at_ms)?
            .state
            .into_inner()
            .map_err(|_| Error::Unavailable)?;
        *self.state.lock().map_err(|_| Error::Unavailable)? = fresh;
        Ok(())
    }

    fn view_of(state: &State, uploads: &Uploads) -> AskSetupView {
        let (ready, reason, owner_steps) = match state.provider {
            AskProvider::Off => (false, Some("No Ask provider is set up".into()), vec![]),
            AskProvider::Claude if !state.key_stored => {
                (false, Some("No Claude key is stored".into()), vec![])
            }
            AskProvider::Local => (true, None, vec![STEP.into()]),
            AskProvider::Claude | AskProvider::Other => (true, None, vec![]),
        };
        AskSetupView {
            view: digest(&state.version.to_be_bytes()),
            provider: state.provider,
            ready,
            reason,
            key_stored: state.key_stored,
            owner_steps,
            upload_bytes: uploads.max_bytes as u64,
            upload_types: uploads.media_types.clone(),
            upload_per_question: uploads.per_question,
        }
    }

    pub(crate) fn view(&self) -> Result<AskSetupView, Error> {
        Ok(Self::view_of(
            &*self.state.lock().map_err(|_| Error::Unavailable)?,
            &self.uploads,
        ))
    }

    pub(crate) fn review(
        &self,
        caller: &Caller,
        change: &AskSetupChange,
    ) -> Result<ReviewResult, Error> {
        caller.person.as_ref().ok_or(Error::Unauthorized)?;
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        if change.view != Self::view_of(&state, &self.uploads).view {
            return Err(Error::Conflict);
        }
        let key = change.key.as_ref().map(|k| k.0.as_str());
        match (change.provider, key) {
            (AskProvider::Other, _) | (AskProvider::Off | AskProvider::Local, Some(_)) => {
                return Err(Error::InvalidRequest);
            }
            (AskProvider::Claude, Some(k))
                if k.is_empty() || !k.chars().all(|c| c.is_ascii_graphic()) =>
            {
                return Err(Error::InvalidRequest);
            }
            (AskProvider::Claude, None) if !state.key_stored => return Err(Error::InvalidRequest),
            _ => {}
        }
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_vec(caller).map_err(|_| Error::InvalidRequest)?);
        hasher.update(format!("{:?}", change.provider));
        hasher.update(state.version.to_be_bytes());
        hasher.update((state.reviews.len() as u64).to_be_bytes());
        let id: [u8; 32] = hasher.finalize().into();
        let version = state.version;
        state.reviews.insert(
            id,
            (caller.clone(), change.provider, key.is_some(), version),
        );
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(id)),
            expires_at_ms: self.at_ms.saturating_add(600_000),
            approval_required: false,
            signing: None,
            command_id: None,
        }))
    }

    /// Apply a review; the progress it ended with.
    pub(crate) fn apply(&self, caller: &Caller, reviewed: &Apply) -> Result<Progress, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let id = *reviewed.digest.0.as_bytes();
        match state.reviews.get(&id) {
            Some((owner, ..)) if owner == caller && reviewed.approvals.is_empty() => {}
            _ => return Err(Error::UnknownReview),
        }
        let (_, provider, key, version) = state.reviews.remove(&id).ok_or(Error::UnknownReview)?;
        if version != state.version {
            return Ok(Progress::Failed {
                error: Error::Conflict,
            });
        }
        state.provider = provider;
        state.key_stored = provider == AskProvider::Claude && (key || state.key_stored);
        state.version += 1;
        Ok(Progress::Complete { result: None })
    }

    pub(crate) fn upload(&self, caller: &Caller, upload: Upload) -> Result<UploadView, Error> {
        let by = caller.person.as_ref().ok_or(Error::Unauthorized)?;
        if upload.name.trim().is_empty()
            || upload.name.contains(['/', '\\'])
            || !self.uploads.media_types.contains(&upload.media_type)
        {
            return Err(Error::InvalidRequest);
        }
        if upload.text.is_empty() || upload.text.len() > self.uploads.max_bytes {
            return Err(Error::Budget);
        }
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let view = UploadView {
            digest: digest(upload.text.as_bytes()),
            name: upload.name.trim().to_owned(),
            media_type: upload.media_type,
            bytes: upload.text.len() as u64,
            by: by.as_str().to_owned(),
            at_ms: self.at_ms,
        };
        if state.uploads.len() < 100 {
            state.uploads.push(view.clone());
        }
        Ok(view)
    }
}
