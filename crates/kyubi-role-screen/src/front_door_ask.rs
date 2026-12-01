//! Ask in the web front door: a person's sentence becomes a rule draft through the rules role's
//! drafting port. The draft is a job of the caller's: its cards fill in as the answer streams,
//! then it is checked (ready) or says why not (failed). Keeping it makes the checked rule a
//! version waiting for approval in the site's rule book (a sealed proposal with the sentence
//! and who asked); nothing runs until another person approves it on the Rules screen.

use kyubi_engine_api as api;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct Entry {
    owner: api::Caller,
    view: api::AskDraftView,
    started: Instant,
    finished_ms: Option<u64>,
    file: Option<Vec<u8>>,
}

pub(crate) struct AskJobs {
    pub(crate) vocabulary: Option<kyubi_collector::site_vocabulary::Vocabulary>,
    config: PathBuf,
    credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    drafts: Arc<Mutex<BTreeMap<String, Entry>>>,
    next: AtomicU64,
    /// The drafting port; the installed rules role's when not given.
    port: Option<Arc<dyn kyubi_base::role::RuleAsk>>,
    /// The rule book a kept draft is proposed to; the installed rules role's when not given.
    book: Option<Arc<dyn kyubi_base::role::RuleBook>>,
    /// The definitions log the book seals proposals into.
    definitions: Arc<kyubi_collector::definitions_log::Writing>,
    /// The wall clock, in milliseconds since 1970.
    now: fn() -> kyubi_core::TimestampMs,
    /// The rule sentence's names checked as the screen checks them; a draft with an error is
    /// refused by the engine, not only by the screen.
    names: Option<NameCheck>,
    /// An attached document's name and text by its version; without it nothing can be attached.
    attached: Option<Attached>,
}

/// A document's name and text by its version, at most so many bytes of it.
pub(crate) type Attached =
    Arc<dyn Fn(&str, usize) -> Result<kyubi_base::role::AskDocument, api::Error> + Send + Sync>;

/// A document is taken only when its media type is one the site's `[uploads] media_types` lists.
fn allowed(
    document: &kyubi_base::role::AskDocument,
    media_types: &[String],
) -> Result<(), api::Error> {
    if media_types.contains(&document.media_type) {
        Ok(())
    } else {
        Err(api::Error::Refused(api::Reason::UploadTypeNotAllowed))
    }
}

/// A sentence's names checked: errors in plain words, and names the model does not have yet.
pub(crate) type NameCheck =
    Arc<dyn Fn(&str) -> Result<crate::front_door::RuleNames, api::Error> + Send + Sync>;

impl AskJobs {
    pub(crate) fn new(
        config: PathBuf,
        credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
        roles: &kyubi_base::role::RolePorts,
        definitions: Arc<kyubi_collector::definitions_log::Writing>,
    ) -> Self {
        Self {
            vocabulary: None,
            definitions,
            config,
            credentials,
            drafts: Arc::default(),
            next: AtomicU64::new(1),
            port: roles.rule_ask().ok(),
            book: roles.rule_book().ok(),
            now: kyubi_collector::log_view::now,
            names: None,
            attached: None,
        }
    }

    /// The same with the document store attachments are read from.
    pub(crate) fn with_attached(mut self, attached: Attached) -> Self {
        self.attached = Some(attached);
        self
    }

    /// The same with the engine's name check for rule sentences.
    pub(crate) fn with_names(mut self, names: NameCheck) -> Self {
        self.names = Some(names);
        self
    }

    /// The errors in `sentence`'s names, in plain words; none without a name check.
    fn name_errors(&self, sentence: &str) -> Result<Vec<String>, api::Error> {
        self.names
            .as_ref()
            .map_or(Ok(Vec::new()), |check| check(sentence).map(|n| n.errors))
    }

    /// The same with a drafting port of its own (tests).
    #[cfg(test)]
    fn with_port(mut self, port: Arc<dyn kyubi_base::role::RuleAsk>) -> Self {
        self.port = Some(port);
        self
    }

    /// The same with a rule book of its own (tests).
    #[cfg(test)]
    fn with_book(mut self, book: Arc<dyn kyubi_base::role::RuleBook>) -> Self {
        self.book = Some(book);
        self
    }

    /// The attached documents' text, each checked against its version; at most the settings' number.
    async fn documents(
        &self,
        attachments: Vec<api::Digest>,
    ) -> Result<Vec<kyubi_base::role::AskDocument>, api::Error> {
        if attachments.is_empty() {
            return Ok(Vec::new());
        }
        let config = self.config.clone();
        let attached = self.attached.clone().ok_or(api::Error::Unsupported)?;
        tokio::task::spawn_blocking(move || {
            let settings = crate::ask_setup::Settings::load(&config).map_err(|e| {
                tracing::warn!("ask setup: {e:#}");
                api::Error::Unavailable
            })?;
            let mut unique = attachments;
            unique.sort_by_key(|d| *d.0.as_bytes());
            unique.dedup();
            if unique.len() > settings.uploads.per_question.get() {
                return Err(api::Error::InvalidRequest);
            }
            unique
                .iter()
                .map(|d| {
                    let document = attached(&d.0.to_string(), settings.uploads.max_bytes.get())?;
                    allowed(&document, &settings.uploads.media_types).map(|()| document)
                })
                .collect()
        })
        .await
        .map_err(|_| api::Error::Unavailable)?
    }

    fn book(&self) -> Result<Arc<dyn kyubi_base::role::RuleBook>, api::Error> {
        match &self.book {
            Some(book) => Ok(book.clone()),
            None => Err(api::Error::Unsupported),
        }
    }
}

/// Why a rule sentence is not kept, in plain words.
fn refusal(errors: &[String]) -> String {
    format!("Not kept: fix the names first. {}", errors.join("; "))
}

impl AskJobs {
    /// A draft refused for its names before any drafting: a failed job saying why.
    fn refused(
        &self,
        caller: &api::Caller,
        text: String,
        errors: &[String],
    ) -> Result<api::JobHandle, api::Error> {
        let id = format!("ask-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let mut drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
        drafts.insert(
            id.clone(),
            Entry {
                owner: caller.clone(),
                view: api::AskDraftView {
                    sentence: text,
                    state: api::AskState::Failed,
                    for_each: None,
                    when: None,
                    only_if: None,
                    then: None,
                    assumptions: Vec::new(),
                    id: None,
                    provider: None,
                    elapsed_ms: 0,
                    problem: Some(refusal(errors)),
                },
                started: Instant::now(),
                finished_ms: Some(0),
                file: None,
            },
        );
        Ok(api::JobHandle {
            id: api::Name::new(id).map_err(|_| api::Error::Unavailable)?,
        })
    }
}

fn ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[async_trait::async_trait]
impl api::AskRules for AskJobs {
    async fn start(
        &self,
        caller: &api::Caller,
        sentence: api::AskSentence,
    ) -> Result<api::JobHandle, api::Error> {
        let screens =
            crate::front_door::Screens::load(&self.config).map_err(|_| api::Error::Unavailable)?;
        let text = sentence.sentence.trim().to_owned();
        if text.is_empty()
            || text.len() > screens.sentence_bytes
            || text.chars().any(char::is_control)
        {
            return Err(api::Error::InvalidRequest);
        }
        let errors = self.name_errors(&text)?;
        if !errors.is_empty() {
            return self.refused(caller, text, &errors);
        }
        let asking = match &self.port {
            Some(port) => port.clone(),
            None => return Err(api::Error::Unsupported),
        };
        let mut documents = self.documents(sentence.attachments).await?;
        if let Some(site) = self.vocabulary.clone() {
            let limit = screens.page_items.get();
            let question = text.clone();
            let terms = tokio::task::spawn_blocking(move || site.for_question(&question, limit))
                .await
                .map_err(|_| api::Error::Unavailable)?
                .map_err(|_| api::Error::Unavailable)?;
            if !terms.is_empty() {
                documents.push(kyubi_base::role::AskDocument {
                    name: "site-vocabulary.json".into(),
                    media_type: "application/json".into(),
                    text: serde_json::to_string(&terms).map_err(|_| api::Error::Unavailable)?,
                });
            }
        }
        let id = format!("ask-{}", self.next.fetch_add(1, Ordering::Relaxed));
        {
            let mut drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
            if drafts.len() >= screens.drafts {
                let finished = drafts
                    .iter()
                    .filter(|(_, e)| e.view.state != api::AskState::Drafting)
                    .min_by_key(|(_, e)| e.started)
                    .map(|(k, _)| k.clone())
                    .ok_or(api::Error::TryLater)?;
                drafts.remove(&finished);
            }
            drafts.insert(
                id.clone(),
                Entry {
                    owner: caller.clone(),
                    view: api::AskDraftView {
                        sentence: text.clone(),
                        state: api::AskState::Drafting,
                        for_each: None,
                        when: None,
                        only_if: None,
                        then: None,
                        assumptions: Vec::new(),
                        id: None,
                        provider: None,
                        elapsed_ms: 0,
                        problem: None,
                    },
                    started: Instant::now(),
                    finished_ms: None,
                    file: None,
                },
            );
        }
        let drafts = self.drafts.clone();
        let partial_drafts = self.drafts.clone();
        let job = id.clone();
        let partial_job = id.clone();
        let partial: kyubi_base::role::PartialCards = Arc::new(move |cards| {
            if let Ok(mut drafts) = partial_drafts.lock()
                && let Some(entry) = drafts.get_mut(&partial_job)
                && entry.view.state == api::AskState::Drafting
            {
                entry.view.for_each = cards.for_each;
                entry.view.when = cards.when;
                entry.view.only_if = cards.only_if;
                entry.view.then = cards.then;
            }
        });
        let asked = asking.ask(
            self.config.clone(),
            text,
            documents,
            self.credentials.clone(),
            partial,
        );
        tokio::spawn(async move {
            let outcome = asked.await;
            let Ok(mut drafts) = drafts.lock() else {
                return;
            };
            let Some(entry) = drafts.get_mut(&job) else {
                return;
            };
            entry.finished_ms = Some(ms(entry.started));
            match outcome {
                Ok(draft) => {
                    entry.view.state = api::AskState::Ready;
                    entry.view.for_each = draft.cards.for_each;
                    entry.view.when = draft.cards.when;
                    entry.view.only_if = draft.cards.only_if;
                    entry.view.then = draft.cards.then;
                    entry.view.assumptions = draft.assumptions;
                    entry.view.id = Some(draft.id);
                    entry.view.provider = Some(draft.provider);
                    entry.file = Some(draft.file);
                }
                Err(error) => {
                    entry.view.state = api::AskState::Failed;
                    entry.view.problem = Some(format!("{error:#}"));
                }
            }
        });
        Ok(api::JobHandle {
            id: api::Name::new(id).map_err(|_| api::Error::Unavailable)?,
        })
    }

    async fn draft(
        &self,
        caller: &api::Caller,
        job: &api::JobHandle,
    ) -> Result<api::AskDraftView, api::Error> {
        let drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
        match drafts.get(job.id.as_str()) {
            Some(entry) if entry.owner == *caller => {
                let mut view = entry.view.clone();
                view.elapsed_ms = entry.finished_ms.unwrap_or_else(|| ms(entry.started));
                Ok(view)
            }
            _ => Err(api::Error::NotFound),
        }
    }

    async fn keep(
        &self,
        caller: &api::Caller,
        job: &api::JobHandle,
    ) -> Result<api::AskDraftView, api::Error> {
        let person = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        let (id, file, sentence) = {
            let drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
            let entry = drafts
                .get(job.id.as_str())
                .filter(|e| e.owner == *caller)
                .ok_or(api::Error::NotFound)?;
            if entry.view.state != api::AskState::Ready {
                return Err(api::Error::Conflict);
            }
            let id = entry.view.id.clone().ok_or(api::Error::Conflict)?;
            (
                id,
                entry.file.clone().ok_or(api::Error::Conflict)?,
                entry.view.sentence.clone(),
            )
        };
        if !plain_id(&id) {
            return Err(api::Error::Conflict);
        }
        let errors = self.name_errors(&sentence)?;
        if !errors.is_empty() {
            let mut drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
            if let Some(entry) = drafts.get_mut(job.id.as_str()) {
                entry.view.state = api::AskState::Failed;
                entry.view.problem = Some(refusal(&errors));
            }
            return Err(api::Error::InvalidRequest);
        }
        let book = self.book()?;
        let (log, at_ms) = (self.definitions.clone(), (self.now)().get());
        let (proposed, _version) = tokio::task::spawn_blocking(move || {
            book.propose(&log, &person, &sentence, &file, at_ms)
        })
        .await
        .map_err(|_| api::Error::Unavailable)??;
        if proposed != id {
            return Err(api::Error::Conflict);
        }
        let mut drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
        let entry = drafts
            .get_mut(job.id.as_str())
            .ok_or(api::Error::NotFound)?;
        entry.view.state = api::AskState::Kept;
        let mut view = entry.view.clone();
        view.elapsed_ms = entry.finished_ms.unwrap_or_default();
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use api::AskRules as _;
    use kyubi_base::role::{BoxFuture, PartialCards, RuleAsk, RuleCards, RuleDraft};
    use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};

    struct NoKeys;
    impl CredentialProvider for NoKeys {
        fn resolve(
            &self,
            _: &str,
            _: std::num::NonZeroUsize,
        ) -> Result<SecretValue, CredentialError> {
            Err(CredentialError::Unavailable)
        }
    }

    /// A drafting port that shows one card, then waits to be let go, then answers.
    struct Scripted {
        go: Arc<tokio::sync::Notify>,
        id: &'static str,
        fail: bool,
    }

    /// A drafting port that keeps the documents it was given and answers at once.
    #[derive(Default)]
    struct Reading {
        documents: Mutex<Vec<kyubi_base::role::AskDocument>>,
    }

    impl RuleAsk for Reading {
        fn ask(
            &self,
            _: PathBuf,
            _: String,
            documents: Vec<kyubi_base::role::AskDocument>,
            _: Arc<dyn CredentialProvider>,
            _: PartialCards,
        ) -> BoxFuture<RuleDraft> {
            self.documents.lock().unwrap().extend(documents);
            Box::pin(async { anyhow::bail!("only read") })
        }
    }

    impl RuleAsk for Scripted {
        fn ask(
            &self,
            _: PathBuf,
            _: String,
            _: Vec<kyubi_base::role::AskDocument>,
            _: Arc<dyn CredentialProvider>,
            partial: PartialCards,
        ) -> BoxFuture<RuleDraft> {
            let (go, id, fail) = (self.go.clone(), self.id, self.fail);
            Box::pin(async move {
                partial(RuleCards {
                    for_each: Some("every pump".into()),
                    ..RuleCards::default()
                });
                go.notified().await;
                if fail {
                    anyhow::bail!(
                        "Could not draft a checked answer. Use a kind from the site context."
                    );
                }
                Ok(RuleDraft {
                    id: id.into(),
                    cards: RuleCards {
                        for_each: Some("every pump".into()),
                        when: Some("temperature is above 80".into()),
                        only_if: None,
                        then: Some("Raise the flag \"high temperature\"".into()),
                    },
                    assumptions: vec!["Owner: operator".into()],
                    provider: "claude-sonnet".into(),
                    file: b"schema: kyubi.rule/v1\n".to_vec(),
                })
            })
        }
    }

    /// A rule book that keeps what was proposed to it.
    #[derive(Default)]
    struct Book {
        proposed: Mutex<Vec<(String, String, Vec<u8>)>>,
    }
    impl kyubi_base::role::RuleBook for Book {
        fn rules(&self, _: &std::path::Path, _: usize) -> Result<api::RulesView, api::Error> {
            Err(api::Error::Unsupported)
        }
        fn rule(&self, _: &std::path::Path, _: &str) -> Result<api::RuleView, api::Error> {
            Err(api::Error::Unsupported)
        }
        fn check(
            &self,
            _: &std::path::Path,
            _: &str,
            _: &api::RuleChangeRequest,
        ) -> Result<bool, api::Error> {
            Err(api::Error::Unsupported)
        }
        fn record(
            &self,
            _: &kyubi_collector::definitions_log::Writing,
            _: &str,
            _: &api::RuleChangeRequest,
            _: i64,
        ) -> Result<(), api::Error> {
            Err(api::Error::Unsupported)
        }
        fn propose(
            &self,
            _: &kyubi_collector::definitions_log::Writing,
            person: &str,
            sentence: &str,
            file: &[u8],
            _: i64,
        ) -> Result<(String, u32), api::Error> {
            let mut proposed = self.proposed.lock().unwrap();
            proposed.push((person.into(), sentence.into(), file.to_vec()));
            Ok(("hot-pump".into(), u32::try_from(proposed.len()).unwrap()))
        }
    }

    fn caller(person: &str) -> api::Caller {
        api::Caller {
            person: Some(api::Name::new(person).unwrap()),
            role: Some(api::Name::new("operator").unwrap()),
        }
    }

    fn sentence(text: &str) -> api::AskSentence {
        api::AskSentence {
            sentence: text.into(),
            attachments: Vec::new(),
        }
    }

    async fn settled(jobs: &AskJobs, who: &api::Caller, job: &api::JobHandle) -> api::AskDraftView {
        for _ in 0..200 {
            let view = jobs.draft(who, job).await.unwrap();
            if view.state != api::AskState::Drafting {
                return view;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("the draft never finished");
    }

    #[tokio::test]
    async fn cards_fill_in_then_the_checked_draft_is_kept_for_approval_only() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("kyubi.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"box-a\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let go = Arc::new(tokio::sync::Notify::new());
        let book = Arc::new(Book::default());
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
        )
        .with_port(Arc::new(Scripted {
            go: go.clone(),
            id: "hot-pump",
            fail: false,
        }))
        .with_book(book.clone());
        let anna = caller("anna");
        let job = jobs
            .start(&anna, sentence("Flag a hot pump"))
            .await
            .unwrap();
        // While drafting: the cards known so far, and nothing to keep.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let drafting = jobs.draft(&anna, &job).await.unwrap();
        assert_eq!(drafting.state, api::AskState::Drafting);
        assert_eq!(drafting.for_each.as_deref(), Some("every pump"));
        assert_eq!(drafting.when, None);
        assert_eq!(
            jobs.keep(&anna, &job).await.unwrap_err(),
            api::Error::Conflict
        );
        // Someone else's draft is not theirs to see or keep.
        let eve = caller("eve");
        assert_eq!(
            jobs.draft(&eve, &job).await.unwrap_err(),
            api::Error::NotFound
        );
        go.notify_one();
        let ready = settled(&jobs, &anna, &job).await;
        assert_eq!(ready.state, api::AskState::Ready);
        assert_eq!(ready.when.as_deref(), Some("temperature is above 80"));
        assert_eq!(ready.assumptions, ["Owner: operator"]);
        assert_eq!(ready.provider.as_deref(), Some("claude-sonnet"));
        assert_eq!(
            jobs.keep(&eve, &job).await.unwrap_err(),
            api::Error::NotFound
        );
        let kept = jobs.keep(&anna, &job).await.unwrap();
        assert_eq!(kept.state, api::AskState::Kept);
        // Kept as a version waiting for approval, with the sentence and who asked.
        assert_eq!(
            *book.proposed.lock().unwrap(),
            [(
                "anna".to_owned(),
                "Flag a hot pump".to_owned(),
                b"schema: kyubi.rule/v1\n".to_vec()
            )]
        );
        assert!(
            !dir.path().join("state/ask").exists(),
            "no file beside the log"
        );
        // Kept once: a second keep is refused.
        assert_eq!(
            jobs.keep(&anna, &job).await.unwrap_err(),
            api::Error::Conflict
        );
    }

    /// The engine's name check: red for ZZZZZZ-1, as the syntax engine says for a name not of
    /// the site's pattern (the real check is tested through the door's ports).
    fn names_check(red: &'static std::sync::atomic::AtomicBool) -> NameCheck {
        Arc::new(move |sentence: &str| {
            Ok(crate::front_door::RuleNames {
                errors: (sentence.contains("ZZZZZZ-1")
                    || red.load(std::sync::atomic::Ordering::Relaxed))
                .then(|| "ZZZZZZ-1: not a tag name in this site's pattern".to_owned())
                .into_iter()
                .collect(),
                waiting_for: Vec::new(),
            })
        })
    }

    #[tokio::test]
    async fn a_sentence_with_a_red_name_is_refused_by_the_engine_with_why_and_never_kept() {
        static RED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("kyubi.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"box-a\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let go = Arc::new(tokio::sync::Notify::new());
        let book = Arc::new(Book::default());
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
        )
        .with_port(Arc::new(Scripted {
            go: go.clone(),
            id: "hot-pump",
            fail: false,
        }))
        .with_book(book.clone())
        .with_names(names_check(&RED));
        let anna = caller("anna");
        // Red at the start: no drafting, a failed draft saying why.
        let refused = jobs
            .start(&anna, sentence("Flag ZZZZZZ-1 above 80"))
            .await
            .unwrap();
        let view = jobs.draft(&anna, &refused).await.unwrap();
        assert_eq!(view.state, api::AskState::Failed);
        assert!(view.problem.unwrap().contains("ZZZZZZ-1: not a tag name"));
        assert_eq!(
            jobs.keep(&anna, &refused).await.unwrap_err(),
            api::Error::Conflict
        );
        // Red by the time it is kept (the model changed): refused again, nothing proposed.
        let job = jobs
            .start(&anna, sentence("Flag a hot pump"))
            .await
            .unwrap();
        go.notify_one();
        assert_eq!(
            settled(&jobs, &anna, &job).await.state,
            api::AskState::Ready
        );
        RED.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            jobs.keep(&anna, &job).await.unwrap_err(),
            api::Error::InvalidRequest
        );
        let after = jobs.draft(&anna, &job).await.unwrap();
        assert_eq!(after.state, api::AskState::Failed);
        assert!(
            after
                .problem
                .unwrap()
                .starts_with("Not kept: fix the names first.")
        );
        assert!(book.proposed.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_failed_draft_says_why_and_cannot_be_kept() {
        let dir = tempfile::tempdir().unwrap();
        let go = Arc::new(tokio::sync::Notify::new());
        let jobs = AskJobs::new(
            dir.path().join("kyubi.toml").clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &dir.path().join("kyubi.toml"),
            )),
        )
        .with_port(Arc::new(Scripted {
            go: go.clone(),
            id: "x",
            fail: true,
        }));
        let anna = caller("anna");
        let job = jobs
            .start(&anna, sentence("Flag a hot conveyor"))
            .await
            .unwrap();
        go.notify_one();
        let failed = settled(&jobs, &anna, &job).await;
        assert_eq!(failed.state, api::AskState::Failed);
        assert!(
            failed
                .problem
                .unwrap()
                .contains("Use a kind from the site context")
        );
        assert_eq!(
            jobs.keep(&anna, &job).await.unwrap_err(),
            api::Error::Conflict
        );
    }

    #[tokio::test]
    async fn hostile_sentences_and_ids_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let go = Arc::new(tokio::sync::Notify::new());
        let jobs = AskJobs::new(
            dir.path().join("kyubi.toml").clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &dir.path().join("kyubi.toml"),
            )),
        )
        .with_port(Arc::new(Scripted {
            go: go.clone(),
            id: "../../escape",
            fail: false,
        }));
        let anna = caller("anna");
        for bad in ["", "   ", "tab\there", &"x".repeat(1024 + 1)] {
            assert_eq!(
                jobs.start(&anna, sentence(bad)).await.unwrap_err(),
                api::Error::InvalidRequest,
                "{bad:?}"
            );
        }
        let job = jobs
            .start(&anna, sentence("Flag a hot pump"))
            .await
            .unwrap();
        go.notify_one();
        settled(&jobs, &anna, &job).await;
        // A drafted id that is not a plain name never becomes a path.
        assert_eq!(
            jobs.keep(&anna, &job).await.unwrap_err(),
            api::Error::Conflict
        );
        assert!(!dir.path().join("escape.yaml").exists());
    }

    #[tokio::test]
    async fn without_a_rules_role_asking_is_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = AskJobs::new(
            dir.path().join("kyubi.toml").clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &dir.path().join("kyubi.toml"),
            )),
        );
        assert_eq!(
            jobs.start(&caller("anna"), sentence("Flag a hot pump"))
                .await
                .unwrap_err(),
            api::Error::Unsupported
        );
    }

    #[test]
    fn only_the_types_the_settings_list_are_taken() {
        let document = |media_type: &str| kyubi_base::role::AskDocument {
            name: "file".into(),
            media_type: media_type.into(),
            text: String::new(),
        };
        let listed = ["text/plain".to_owned(), "text/csv".to_owned()];
        assert_eq!(allowed(&document("text/csv"), &listed), Ok(()));
        assert_eq!(
            allowed(&document("text/markdown"), &listed),
            Err(api::Error::Refused(api::Reason::UploadTypeNotAllowed))
        );
        assert_eq!(
            allowed(&document("text/html"), &[]),
            Err(api::Error::Refused(api::Reason::UploadTypeNotAllowed))
        );
    }

    #[tokio::test]
    async fn an_attachment_of_a_type_the_settings_do_not_list_is_refused_with_its_question() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("kyubi.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"box-a\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let kept = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
        )
        .with_port(Arc::new(Reading::default()))
        .with_attached(Arc::new(|_, _| {
            Ok(kyubi_base::role::AskDocument {
                name: "page.html".into(),
                media_type: "text/html".into(),
                text: "<p>hot</p>".into(),
            })
        }));
        let asked = api::AskSentence {
            sentence: "Flag a hot pump".into(),
            attachments: vec![kept],
        };
        assert_eq!(
            jobs.start(&caller("anna"), asked).await.unwrap_err(),
            api::Error::Refused(api::Reason::UploadTypeNotAllowed)
        );
    }

    #[tokio::test]
    async fn attached_documents_go_with_the_same_question_and_unknown_ones_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("kyubi.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"box-a\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let settings = crate::ask_setup::Settings::load(&config).unwrap();
        let kept = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        let document = kyubi_base::role::AskDocument {
            name: "pumps.txt".into(),
            media_type: "text/plain".into(),
            text: "Pump 1 trips above 80 C.".into(),
        };
        let store = (kept.0.to_string(), document.clone());
        let port = Arc::new(Reading::default());
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
        )
        .with_port(port.clone())
        .with_attached(Arc::new(move |version, _| {
            (version == store.0)
                .then(|| store.1.clone())
                .ok_or(api::Error::NotFound)
        }));
        let anna = caller("anna");
        let with = |attachments: Vec<api::Digest>| api::AskSentence {
            sentence: "Flag a hot pump".into(),
            attachments,
        };
        let unknown = api::Digest(kyubi_core::Hash32::from_bytes([7; 32]));
        assert_eq!(
            jobs.start(&anna, with(vec![unknown])).await.unwrap_err(),
            api::Error::NotFound
        );
        let many = (0..=settings.uploads.per_question.get())
            .map(|i| {
                api::Digest(kyubi_core::Hash32::from_bytes(
                    [u8::try_from(i).unwrap(); 32],
                ))
            })
            .collect();
        assert_eq!(
            jobs.start(&anna, with(many)).await.unwrap_err(),
            api::Error::InvalidRequest
        );
        assert!(port.documents.lock().unwrap().is_empty());
        jobs.start(&anna, with(vec![kept, kept])).await.unwrap();
        assert_eq!(*port.documents.lock().unwrap(), [document]);
    }
}
