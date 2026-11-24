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

/// The drafts of this front door.
pub(crate) struct AskJobs {
    config: PathBuf,
    storage_budget: kyubi_documents::store::StorageBudget,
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
}

impl AskJobs {
    pub(crate) fn new(
        config: PathBuf,
        credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
        roles: &kyubi_base::role::RolePorts,
        definitions: Arc<kyubi_collector::definitions_log::Writing>,
        storage_budget: kyubi_documents::store::StorageBudget,
    ) -> Self {
        Self {
            storage_budget,
            definitions,
            config,
            credentials,
            drafts: Arc::default(),
            next: AtomicU64::new(1),
            port: roles.rule_ask().ok(),
            book: roles.rule_book().ok(),
            now: kyubi_collector::log_view::now,
        }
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

    /// The attached uploads' text, each checked against its digest; at most the settings' number.
    async fn documents(
        &self,
        attachments: Vec<api::Digest>,
    ) -> Result<Vec<kyubi_base::role::AskDocument>, api::Error> {
        if attachments.is_empty() {
            return Ok(Vec::new());
        }
        let config = self.config.clone();
        let storage_budget = self.storage_budget;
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
                    crate::ask_setup::read_upload(&config, &settings.uploads, d, storage_budget)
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
        let asking = match &self.port {
            Some(port) => port.clone(),
            None => return Err(api::Error::Unsupported),
        };
        let documents = self.documents(sentence.attachments).await?;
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
            kyubi_documents::Settings::for_config(&config)
                .unwrap()
                .storage_budget(),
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

    #[tokio::test]
    async fn a_failed_draft_says_why_and_cannot_be_kept() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("kyubi.toml");
        let go = Arc::new(tokio::sync::Notify::new());
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
            kyubi_documents::Settings::for_config(&config)
                .unwrap()
                .storage_budget(),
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
        let config = dir.path().join("kyubi.toml");
        let go = Arc::new(tokio::sync::Notify::new());
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
            kyubi_documents::Settings::for_config(&config)
                .unwrap()
                .storage_budget(),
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
        let config = dir.path().join("kyubi.toml");
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
            kyubi_documents::Settings::for_config(&config)
                .unwrap()
                .storage_budget(),
        );
        assert_eq!(
            jobs.start(&caller("anna"), sentence("Flag a hot pump"))
                .await
                .unwrap_err(),
            api::Error::Unsupported
        );
    }

    #[tokio::test]
    async fn attached_uploads_go_with_the_same_question_and_unknown_ones_are_refused() {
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
        crate::front_door::tests::document_keys(&config);
        let kept = crate::ask_setup::keep_upload(
            &config,
            &settings.uploads,
            &api::Upload {
                name: "pumps.txt".into(),
                media_type: "text/plain".into(),
                text: "Pump 1 trips above 80 C.".into(),
            },
            "anna",
            1,
            kyubi_documents::Settings::for_config(&config)
                .unwrap()
                .storage_budget(),
        )
        .unwrap();
        let port = Arc::new(Reading::default());
        let jobs = AskJobs::new(
            config.clone(),
            Arc::new(NoKeys),
            &kyubi_base::role::RolePorts::default(),
            Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                &config,
            )),
            kyubi_documents::Settings::for_config(&config)
                .unwrap()
                .storage_budget(),
        )
        .with_port(port.clone());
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
        jobs.start(&anna, with(vec![kept.digest, kept.digest]))
            .await
            .unwrap();
        assert_eq!(
            *port.documents.lock().unwrap(),
            [kyubi_base::role::AskDocument {
                name: "pumps.txt".into(),
                media_type: "text/plain".into(),
                text: "Pump 1 trips above 80 C.".into(),
            }]
        );
    }
}
