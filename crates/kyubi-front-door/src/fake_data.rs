//! The simulator's Ask the data: the shipped views and limits over the simulated plant's reads,
//! through the same checker and runner as a real box. Its "model" drafts one fixed query, so
//! the try-it page works with no provider; a real box drafts with the site's Ask providers.
use crate::wire::look_json;
use kyubi_data_sql::{Limits, Views, engine};
use kyubi_engine_api::*;
use std::sync::{Arc, Mutex};

/// What the simulator's model answers to any sentence.
const DRAFT: &str = "SELECT source, state, received FROM sources ORDER BY received DESC";

pub(crate) struct FakeData {
    look: Arc<dyn Look>,
    views: Arc<Views>,
    limits: Arc<Limits>,
    answers: engine::Answers,
    drafts: Mutex<Vec<(Caller, SchemaDraftView)>>,
}

impl FakeData {
    pub(crate) fn new(look: Arc<dyn Look>, jobs: usize) -> Result<Self, Error> {
        let limits = Limits::parse(include_str!("../../../config/data-query.toml"))
            .map_err(|_| Error::Unavailable)?;
        let views = Views::parse(include_str!("../../../config/data-views.toml"), &limits)
            .map_err(|_| Error::Unavailable)?;
        Ok(Self {
            look,
            views: Arc::new(views),
            limits: Arc::new(limits),
            answers: engine::Answers::new(jobs),
            drafts: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait::async_trait]
impl DataQuery for FakeData {
    async fn views(&self, _caller: &Caller) -> Result<DataViewsView, Error> {
        Ok(engine::views_view(&self.views, &self.limits))
    }

    async fn run(
        &self,
        caller: &Caller,
        query: DataQueryRequest,
        budget: ReadBudget,
    ) -> Result<JobHandle, Error> {
        let (look, views, limits, owner) = (
            self.look.clone(),
            self.views.clone(),
            self.limits.clone(),
            caller.clone(),
        );
        let sql = query.sql.clone();
        self.answers.start(caller, &query.sql, async move {
            engine::answer(&views, &limits, &sql, |request| {
                let (look, owner) = (look.clone(), owner.clone());
                async move {
                    look.look(&owner, request, budget)
                        .await
                        .map(|reply| look_json(&reply))
                        .map_err(|e| e.to_string())
                }
            })
            .await
        })
    }

    async fn answer(&self, caller: &Caller, job: &JobHandle) -> Result<DataAnswerView, Error> {
        self.answers.get(caller, job)
    }
}

#[async_trait::async_trait]
impl AskData for FakeData {
    async fn start(&self, caller: &Caller, sentence: AskSentence) -> Result<JobHandle, Error> {
        let sentence = sentence.sentence.trim().to_owned();
        if sentence.is_empty() || sentence.chars().any(char::is_control) {
            return Err(Error::InvalidRequest);
        }
        let mut drafts = self.drafts.lock().map_err(|_| Error::Unavailable)?;
        if drafts.len() >= self.limits.kept_queries {
            drafts.remove(0);
        }
        drafts.push((
            caller.clone(),
            SchemaDraftView {
                sentence,
                state: AskState::Ready,
                text: Some(DRAFT.into()),
                provider: Some("simulator".into()),
                elapsed_ms: 0,
                problem: None,
            },
        ));
        Ok(JobHandle {
            id: Name::new(format!("data-draft-{}", drafts.len()))?,
        })
    }

    async fn draft(&self, caller: &Caller, job: &JobHandle) -> Result<SchemaDraftView, Error> {
        let index: usize = job
            .id
            .as_str()
            .strip_prefix("data-draft-")
            .and_then(|n| n.parse().ok())
            .ok_or(Error::NotFound)?;
        let drafts = self.drafts.lock().map_err(|_| Error::Unavailable)?;
        drafts
            .get(index.wrapping_sub(1))
            .filter(|(owner, _)| owner == caller)
            .map(|(_, view)| view.clone())
            .ok_or(Error::NotFound)
    }
}
