//! Ask's setup in the simulator: the provider chosen, whether a key was given (never the key)
//! and reviews held until applied. No file, store or network.
use kyubi_documents::{Kind, filing::guess_kind};
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, sync::Mutex};

/// The simulator's Ask: off until a person chooses.
pub(crate) struct AskSim {
    at_ms: i64,
    /// Upload limits, from the shipped settings.
    uploads: Uploads,
    /// Largest document one upload may carry.
    document_bytes: usize,
    /// Most distinct documents kept (the real engine's `documents`).
    documents_max: usize,
    /// Most rule drafts kept (the real engine's `drafts`); the oldest finished one makes room.
    drafts_max: usize,
    state: Mutex<State>,
}

struct State {
    provider: AskProvider,
    key_stored: bool,
    version: u64,
    reviews: BTreeMap<[u8; 32], (Caller, AskProvider, bool, u64)>,
    /// Kept documents by version (SHA-256): name and bytes.
    documents: BTreeMap<String, (String, Vec<u8>)>,
    /// Rule drafts by job id, each the asking caller's alone.
    drafts: BTreeMap<String, (Caller, AskDraftView)>,
    /// The number the next draft's id takes; ids are never reused.
    next_draft: u64,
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
    pub(crate) fn new(
        at_ms: i64,
        document_bytes: usize,
        documents_max: usize,
        drafts_max: usize,
    ) -> Result<Self, Error> {
        Ok(Self {
            at_ms,
            uploads: shipped_uploads()?,
            document_bytes,
            documents_max,
            drafts_max,
            state: Mutex::new(State {
                provider: AskProvider::Off,
                key_stored: false,
                version: 0,
                reviews: BTreeMap::new(),
                documents: BTreeMap::new(),
                drafts: BTreeMap::new(),
                next_draft: 1,
            }),
        })
    }

    /// Back to the state it started in: off, no key, no reviews, no documents.
    pub(crate) fn reset(&self) -> Result<(), Error> {
        let fresh = Self::new(
            self.at_ms,
            self.document_bytes,
            self.documents_max,
            self.drafts_max,
        )?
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

    /// Keep an uploaded document as the real engine does: a plain name, bytes within the limit,
    /// a kind said or read from the name; the same bytes again are known, not kept twice.
    pub(crate) fn keep_document(&self, file: DocumentUpload) -> Result<DocumentUploaded, Error> {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(file.content.as_bytes())
            .map_err(|_| Error::InvalidRequest)?;
        let name = file.name;
        if !plain_file_name(&name)
            || name.starts_with('.')
            || name.contains(':')
            || bytes.is_empty()
            || bytes.len() > self.document_bytes
        {
            return Err(Error::InvalidRequest);
        }
        // The real engine's one reading of a kind: said, else guessed from name and bytes.
        let kind = match file.kind.as_deref() {
            Some(word) => Kind::parse(word),
            None => guess_kind(&name, &bytes),
        }
        .ok_or(Error::InvalidRequest)?
        .as_str()
        .to_owned();
        let version = digest(&bytes).0.to_string();
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let known = state.documents.contains_key(&version);
        if !known && state.documents.len() >= self.documents_max {
            return Err(Error::Budget);
        }
        state
            .documents
            .insert(version.clone(), (name.clone(), bytes));
        Ok(DocumentUploaded {
            version,
            name,
            kind,
            known,
        })
    }

    /// The attached documents' names, read as the real engine reads them: at most
    /// `per_question` distinct versions, each kept, within `max_bytes` and text.
    fn attached(&self, attachments: Vec<Digest>) -> Result<Vec<String>, Error> {
        let mut unique = attachments;
        unique.sort_by_key(|d| *d.0.as_bytes());
        unique.dedup();
        if unique.len() as u64 > self.uploads.per_question {
            return Err(Error::InvalidRequest);
        }
        let state = self.state.lock().map_err(|_| Error::Unavailable)?;
        unique
            .iter()
            .map(|d| {
                let (name, bytes) = state
                    .documents
                    .get(&d.0.to_string())
                    .ok_or(Error::NotFound)?;
                if bytes.len() > self.uploads.max_bytes {
                    return Err(Error::Budget);
                }
                // The engine's check: the ending names a type the table lists and Ask takes.
                let endings = kyubi_documents::settings::Settings::shipped()
                    .and_then(|settings| settings.attach_media())
                    .map_err(|_| Error::Unavailable)?;
                let taken = kyubi_documents::settings::attach_media_type(name, &endings)
                    .is_some_and(|media| self.uploads.media_types.iter().any(|t| t == media));
                if !taken {
                    return Err(Error::Refused(Reason::UploadTypeNotAllowed));
                }
                std::str::from_utf8(bytes).map_err(|_| Error::InvalidRequest)?;
                Ok(name.clone())
            })
            .collect()
    }

    /// Start a rule draft; it is ready at once and says which attached documents it read.
    pub(crate) fn start_rule(&self, caller: &Caller, ask: AskSentence) -> Result<JobHandle, Error> {
        let sentence = ask.sentence.trim().to_owned();
        if sentence.is_empty() || sentence.chars().any(char::is_control) {
            return Err(Error::InvalidRequest);
        }
        let read = self.attached(ask.attachments)?;
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        if state.drafts.len() >= self.drafts_max {
            let oldest = state
                .drafts
                .iter()
                .filter(|(_, (_, view))| view.state != AskState::Drafting)
                .filter_map(|(id, _)| Some((id.strip_prefix("ask-")?.parse::<u64>().ok()?, id)))
                .min()
                .map(|(_, id)| id.clone())
                .ok_or(Error::TryLater)?;
            state.drafts.remove(&oldest);
        }
        let id = format!("ask-{}", state.next_draft);
        state.next_draft += 1;
        let view = AskDraftView {
            sentence,
            state: AskState::Ready,
            for_each: None,
            when: None,
            only_if: None,
            then: None,
            assumptions: read
                .into_iter()
                .map(|name| format!("Read {name}"))
                .collect(),
            id: Some(id.clone()),
            provider: Some("simulator".into()),
            elapsed_ms: 0,
            problem: None,
        };
        state.drafts.insert(id.clone(), (caller.clone(), view));
        Ok(JobHandle { id: Name::new(id)? })
    }

    fn rule_entry<'a>(
        state: &'a mut State,
        caller: &Caller,
        job: &JobHandle,
    ) -> Result<&'a mut AskDraftView, Error> {
        match state.drafts.get_mut(job.id.as_str()) {
            Some((owner, view)) if owner == caller => Ok(view),
            _ => Err(Error::NotFound),
        }
    }

    pub(crate) fn rule_draft(
        &self,
        caller: &Caller,
        job: &JobHandle,
    ) -> Result<AskDraftView, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        Self::rule_entry(&mut state, caller, job).map(|view| view.clone())
    }

    pub(crate) fn keep_rule(
        &self,
        caller: &Caller,
        job: &JobHandle,
    ) -> Result<AskDraftView, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let view = Self::rule_entry(&mut state, caller, job)?;
        if view.state != AskState::Ready {
            return Err(Error::Conflict);
        }
        view.state = AskState::Kept;
        Ok(view.clone())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use base64::Engine as _;

    fn upload(name: &str, text: &str) -> DocumentUpload {
        DocumentUpload {
            name: name.into(),
            kind: None,
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(text),
        }
    }

    #[test]
    fn a_flood_of_documents_and_drafts_keeps_memory_bounded() {
        let sim = AskSim::new(0, 1024, 3, 2).unwrap();
        let caller = Caller::anonymous();
        let mut kept = 0;
        for i in 0..500 {
            match sim.keep_document(upload(&format!("log-{i}.txt"), &format!("line {i}\n"))) {
                Ok(_) => kept += 1,
                Err(e) => assert_eq!(e, Error::Budget),
            }
        }
        assert_eq!(kept, 3, "only the configured number of documents is kept");
        // The same bytes again are known, not a new document.
        assert!(
            sim.keep_document(upload("log-0.txt", "line 0\n"))
                .unwrap()
                .known
        );
        for i in 0..500 {
            let ask = AskSentence {
                sentence: format!("Flag hot pump {i}"),
                attachments: vec![],
            };
            let job = sim.start_rule(&caller, ask).unwrap();
            assert!(sim.rule_draft(&caller, &job).is_ok());
        }
        let state = sim.state.lock().unwrap();
        assert_eq!(state.documents.len(), 3);
        assert_eq!(state.drafts.len(), 2);
        assert!(state.drafts.contains_key("ask-500"), "the newest is kept");
        assert!(!state.drafts.contains_key("ask-1"), "the oldest made room");
    }

    #[test]
    fn a_kind_is_read_by_the_engines_own_function() {
        let sim = AskSim::new(0, 1024, 10, 10).unwrap();
        let kept = sim.keep_document(upload("notes.md", "# Notes\n")).unwrap();
        assert_eq!(kept.kind, "logbook");
        assert_eq!(
            sim.keep_document(upload("page.html", "<p>x</p>")).err(),
            Some(Error::InvalidRequest)
        );
        let said = DocumentUpload {
            kind: Some("not-a-kind".into()),
            ..upload("a.txt", "a")
        };
        assert_eq!(sim.keep_document(said).err(), Some(Error::InvalidRequest));
    }

    #[test]
    fn a_file_ending_the_table_does_not_list_is_refused_as_the_engine_refuses_it() {
        let sim = AskSim::new(0, 1024, 10, 10).unwrap();
        let caller = Caller::anonymous();
        let ask = |name: &str, text: &str| {
            // A kind is said, so the file is kept; only its ending is in question.
            let file = DocumentUpload {
                kind: Some("logbook".into()),
                ..upload(name, text)
            };
            sim.keep_document(file).unwrap();
            AskSentence {
                sentence: "Flag a hot pump".into(),
                attachments: vec![digest(text.as_bytes())],
            }
        };
        for (name, text) in [
            ("plan.svg", "<svg/>"),
            ("plant.xml", "<plant/>"),
            ("noending", "x"),
        ] {
            assert_eq!(
                sim.start_rule(&caller, ask(name, text)).err(),
                Some(Error::Refused(Reason::UploadTypeNotAllowed)),
                "{name}"
            );
        }
        assert!(
            sim.start_rule(&caller, ask("pumps.txt", "pump 1 hot"))
                .is_ok()
        );
    }
}
