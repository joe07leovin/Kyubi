//! Explicit simulator fixture. Evidence is immutable; audit capture and retained
//! job identities are bounded. It has no physical device or real-engine access.
use crate::Engine;
use async_trait::async_trait;
use kyubi_adapter_contract::operations::*;
use kyubi_core::{
    Alarm, AlarmKind, AlarmSite, Chain, DeviceId, Envelope, RunId, SeqId, TimestampMs,
};
use kyubi_engine_api::*;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, VecDeque},
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
/// All simulator operating limits are fixture data.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FakeSettings {
    /// Fixed observation time, independent of the door's clock.
    pub at_ms: i64,
    /// Known sealed sample rows.
    pub rows: NonZeroUsize,
    /// Known backlog.
    pub lag_records: u64,
    /// Maximum retained audit captures; full capture refuses further handoffs.
    pub audit_entries: NonZeroUsize,
    /// Maximum retained job identities, with no eviction.
    pub jobs: NonZeroUsize,
    /// Work units per simulated engine-owned job.
    pub job_steps: NonZeroU32,
    /// Engine-owned work cadence, not a door timer.
    pub job_step_ms: NonZeroU64,
    /// Page refresh the simulated engine asks for.
    pub refresh_ms: NonZeroU64,
    /// Page size the simulated engine asks for.
    pub page_items: NonZeroUsize,
    /// Stale time for a simulated source.
    pub stale_after_ms: NonZeroU64,
    /// How long a page waits for one change's job before it says the change did not finish.
    pub change_wait_ms: NonZeroU64,
    /// Values a name-position card shows before "Show all".
    pub card_values: NonZeroUsize,
    /// How long a new fault's notice stays in the top bar.
    pub notice_ms: NonZeroU64,
    /// Tags placed at once above which the person confirms how many (Site › Tags).
    pub confirm_tags: NonZeroUsize,
    /// How long a simulated mapping review stays valid.
    pub review_ms: NonZeroU64,
    /// Simulated tags in the mapping, all unsure at start.
    pub unsure_tags: NonZeroUsize,
    /// Longest value a person may type into one field.
    pub cell_bytes: NonZeroUsize,
    /// Largest document one upload may carry (the real engine's `document_bytes`).
    pub document_bytes: NonZeroUsize,
    /// Most distinct documents kept at once (the real engine's `documents`).
    pub documents_max: NonZeroUsize,
    /// Most Ask rule drafts kept at once (the real engine's `drafts`).
    pub drafts_max: NonZeroUsize,
}
impl FakeSettings {
    /// Load the small bundled simulator, not production runtime state.
    pub fn bundled() -> Result<Self, Error> {
        toml::from_str(include_str!("../../../config/front-door-fake.toml"))
            .map_err(|_| Error::InvalidRequest)
    }
}
/// Immutable group-one evidence plus bounded engine-owned audit/job test state.
pub struct FakeEngine {
    config: FakeSettings,
    snapshot: Snapshot,
    rows: Vec<Envelope>,
    alarm: Alarm,
    audits: Mutex<VecDeque<Audit>>,
    audit_calls: AtomicU64,
    read_calls: AtomicU64,
    review_calls: AtomicU64,
    fail_audit: AtomicBool,
    hang: Mutex<Option<Name>>,
    last_caller: Mutex<Option<Caller>>,
    jobs: Mutex<BTreeMap<Name, (Caller, Progress)>>,
    plant: crate::fake_plant::Plant,
    ask: crate::fake_ask::AskSim,
    packages: crate::fake_packages::PackagesSim,
}
fn increment(counter: &AtomicU64) {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        match counter.compare_exchange_weak(
            current,
            current.saturating_add(1),
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return,
            Err(next) => current = next,
        }
    }
}
impl FakeEngine {
    /// Create only simulator evidence; starting the door never creates this implicitly.
    pub fn new(config: FakeSettings) -> Result<Arc<Self>, Error> {
        let log = kyubi_core::testing::sample_log();
        let mut chain = Chain::new(log.clone());
        let end = u64::try_from(config.rows.get())
            .ok()
            .and_then(|v| v.checked_add(1))
            .ok_or(Error::Budget)?;
        let device = DeviceId::new("simulated-source").map_err(|_| Error::InvalidRequest)?;
        let channel = kyubi_core::SourceChannel {
            device: device.clone(),
            adapter: "simulated-input".into(),
            address: kyubi_core::ChannelAddress::new("sample")
                .map_err(|_| Error::InvalidRequest)?,
            encoding: kyubi_core::PayloadEncoding::U64Be,
        };
        let rows = (1..end)
            .map(|n| {
                chain
                    .append(kyubi_core::Record::RawPayload(kyubi_core::RawReading {
                        channel: channel.clone(),
                        payload: n.to_be_bytes().to_vec().into(),
                        run: RunId::new(1),
                        t_wall: TimestampMs::new(config.at_ms),
                        t_mono: kyubi_core::MonoNs::new(n),
                        t_origin: None,
                        source_id: None,
                        source_quality: None,
                        late: None,
                    }))
                    .map_err(|_| Error::InvalidRequest)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let payload_bytes = u64::try_from(config.rows.get())
            .ok()
            .and_then(|n| n.checked_mul(std::mem::size_of::<u64>() as u64))
            .ok_or(Error::Budget)?;
        let at = TimestampMs::new(config.at_ms);
        let head = rows.last().map(Envelope::id);
        let snapshot = Snapshot {
            storage: None,
            version: 1,
            instance: SeqId::FIRST,
            at,
            phase: kyubi_adapter_contract::operations::Phase::Running,
            sealed_values: config.rows.get() as u64,
            sealed_payload_bytes: payload_bytes,
            sealed_gaps: 0,
            values_rate: None,
            payload_rate: None,
            append: None,
            worst_append: None,
            append_failures: 0,
            raw_head: head,
            sources: vec![SourceStatus {
                sealed_through: Some(at),
                peer_versions: vec![],
                down_since: None,
                diagnostic: None,
                next_try: None,
                device: device.clone(),
                epoch: Some(RunId::new(1)),
                link: Some(LinkSample {
                    state: LinkState::Up,
                    at,
                }),
                received_values: config.rows.get() as u64,
                payload_bytes,
                last_received: Some(at),
            }],
            faces: vec![],
            decision: None,
        };
        let alarm = Alarm {
            kind: AlarmKind::DeviceFailed {
                reason: "Historical simulator alarm".into(),
            },
            location: AlarmSite::Device { log, device },
            raised_at: at,
        };
        let plant = crate::fake_plant::Plant::new(crate::fake_plant::PlantSettings {
            at_ms: config.at_ms,
            refresh_ms: config.refresh_ms,
            page_items: config.page_items,
            stale_after_ms: config.stale_after_ms,
            change_wait_ms: config.change_wait_ms,
            card_values: config.card_values,
            notice_ms: config.notice_ms,
            confirm_tags: config.confirm_tags,
            review_ms: config.review_ms,
            unsure_tags: config.unsure_tags,
            jobs: config.jobs,
            cell_bytes: config.cell_bytes,
        });
        Ok(Arc::new(Self {
            plant,
            ask: crate::fake_ask::AskSim::new(
                config.at_ms,
                config.document_bytes.get(),
                config.documents_max.get(),
                config.drafts_max.get(),
            )?,
            packages: crate::fake_packages::PackagesSim::new(),
            config,
            snapshot,
            rows,
            alarm,
            audits: Default::default(),
            audit_calls: AtomicU64::new(0),
            read_calls: AtomicU64::new(0),
            review_calls: AtomicU64::new(0),
            fail_audit: AtomicBool::new(false),
            hang: Default::default(),
            last_caller: Default::default(),
            jobs: Default::default(),
        }))
    }
    /// Back to the state it started in (the plant, Ask, packages, jobs, audits and the held
    /// call), so each browser spec starts from a known engine whatever ran before it. The data
    /// port's schema drafts are held by the port `ports` made, not here, and stay.
    pub fn reset(&self) -> Result<(), Error> {
        self.plant.reset()?;
        self.ask.reset()?;
        self.packages.reset()?;
        self.jobs.lock().map_err(|_| Error::Unavailable)?.clear();
        self.audits.lock().map_err(|_| Error::Unavailable)?.clear();
        *self.hang.lock().map_err(|_| Error::Unavailable)? = None;
        *self.last_caller.lock().map_err(|_| Error::Unavailable)? = None;
        Ok(())
    }
    /// Bind segregated ports. Mutation ports other than a denying runtime stub are absent.
    pub fn ports(self: &Arc<Self>) -> Engine {
        let fake_data = crate::fake_data::FakeData::new(self.clone(), self.config.jobs.get())
            .ok()
            .map(Arc::new);
        Engine {
            link: None,
            link_admin: None,
            look: self.clone(),
            audit: self.clone(),
            jobs: Some(self.clone()),
            run: Some(self.clone()),
            setup: Some(self.clone()),
            context: Some(self.clone()),
            act: None,
            move_data: None,
            schemas: None,
            ask_schemas: None,
            ask_setup: Some(self.clone()),
            ask_field: Some(self.clone()),
            data: fake_data.clone().map(|d| d as Arc<dyn DataQuery>),
            ask_data: fake_data.map(|d| d as Arc<dyn AskData>),
            uploads: Some(self.clone()),
            rules: None,
            learning: Some(self.clone()),
            writes: Some(self.clone()),
            ask: Some(self.clone()),
        }
    }
    /// Exact five read cases for the unchanged public contract suite.
    pub fn cases(&self) -> Result<Vec<conformance::LookCase>, Error> {
        Ok(vec![
            conformance::LookCase {
                query: LookQuery::Status {},
                expected: LookReply::Status(Box::new(self.snapshot.clone())),
            },
            conformance::LookCase {
                query: LookQuery::Health {},
                expected: LookReply::Health(Health {
                    state: HealthState::Healthy,
                    at_ms: self.config.at_ms,
                }),
            },
            conformance::LookCase {
                query: LookQuery::Lag {},
                expected: LookReply::Lag(vec![Lag {
                    reader: Name::new("simulated-reader")?,
                    records: Some(self.config.lag_records),
                }]),
            },
            conformance::LookCase {
                query: LookQuery::Alarms {
                    after: None,
                    limit: NonZeroUsize::MIN,
                },
                expected: LookReply::Alarms(Page {
                    items: vec![self.alarm.clone()],
                    next: None,
                }),
            },
            conformance::LookCase {
                query: LookQuery::ReadLog {
                    query: ReadLog {
                        cursor: None,
                        log: LogName(kyubi_core::testing::sample_log()),
                        since: NonZeroU64::MIN,
                        limit: self.config.rows,
                    },
                },
                expected: LookReply::Log(Page {
                    items: self.rows.iter().map(LogEntry::from_envelope).collect(),
                    next: None,
                }),
            },
        ])
    }
    /// Observe bounded audit captures without draining or changing them.
    pub fn audits(&self) -> Result<Vec<Audit>, Error> {
        self.audits
            .lock()
            .map(|v| v.iter().cloned().collect())
            .map_err(|_| Error::Unavailable)
    }
    /// Total attempted audit handoffs; saturates rather than overflowing.
    pub fn audit_calls(&self) -> u64 {
        self.audit_calls.load(Ordering::Relaxed)
    }
    /// Observational read instrumentation, not business state.
    pub fn read_calls(&self) -> u64 {
        self.read_calls.load(Ordering::Relaxed)
    }
    /// Number of runtime review/apply invocations, all denied.
    pub fn review_calls(&self) -> u64 {
        self.review_calls.load(Ordering::Relaxed)
    }
    /// Last authenticated identity actually seen at the engine boundary.
    pub fn last_caller(&self) -> Result<Option<Caller>, Error> {
        self.last_caller
            .lock()
            .map(|v| v.clone())
            .map_err(|_| Error::Unavailable)
    }
    /// Inject an unavailable engine-owned audit sink.
    pub fn refuse_audits(&self, refuse: bool) {
        self.fail_audit.store(refuse, Ordering::Relaxed);
    }
    /// Hang only this person, without hanging another caller or owning their request task.
    pub fn hang_for(&self, person: Option<Name>) -> Result<(), Error> {
        *self.hang.lock().map_err(|_| Error::Unavailable)? = person;
        Ok(())
    }
    /// Start independent simulated engine work. Neither a Look call nor the door does this.
    pub fn start_job(self: &Arc<Self>, caller: Caller) -> Result<JobHandle, Error> {
        let mut jobs = self.jobs.lock().map_err(|_| Error::Unavailable)?;
        if jobs.len() >= self.config.jobs.get() {
            return Err(Error::TryLater);
        }
        let id = Name::new(format!("simulated-job-{}", jobs.len()))?;
        jobs.insert(id.clone(), (caller, Progress::Queued));
        drop(jobs);
        let engine = self.clone();
        let job = id.clone();
        tokio::spawn(async move {
            for completed in 1..=engine.config.job_steps.get() {
                tokio::time::sleep(std::time::Duration::from_millis(
                    engine.config.job_step_ms.get(),
                ))
                .await;
                if let Ok(mut jobs) = engine.jobs.lock()
                    && let Some((_, progress)) = jobs.get_mut(&job)
                {
                    *progress = Progress::Running {
                        completed: u64::from(completed),
                        total: Some(u64::from(engine.config.job_steps.get())),
                    };
                }
            }
            if let Ok(mut jobs) = engine.jobs.lock()
                && let Some((_, progress)) = jobs.get_mut(&job)
            {
                *progress = Progress::Complete { result: None };
            }
        });
        Ok(JobHandle { id })
    }
}
#[async_trait]
impl Look for FakeEngine {
    async fn look(
        &self,
        caller: &Caller,
        query: LookQuery,
        budget: ReadBudget,
    ) -> Result<LookReply, Error> {
        increment(&self.read_calls);
        *self.last_caller.lock().map_err(|_| Error::Unavailable)? = Some(caller.clone());
        let hang = self
            .hang
            .lock()
            .map_err(|_| Error::Unavailable)?
            .as_ref()
            .is_some_and(|p| Some(p) == caller.person.as_ref());
        if hang {
            std::future::pending::<()>().await;
        }
        match query {
            LookQuery::Sites { .. } => Ok(LookReply::Sites(Page {
                items: vec![],
                next: None,
            })),
            LookQuery::Status {} => Ok(LookReply::Status(Box::new(self.snapshot.clone()))),
            LookQuery::Health {} => Ok(LookReply::Health(Health {
                state: HealthState::Healthy,
                at_ms: self.config.at_ms,
            })),
            LookQuery::Lag {} => Ok(LookReply::Lag(vec![Lag {
                reader: Name::new("simulated-reader")?,
                records: Some(self.config.lag_records),
            }])),
            LookQuery::Alarms { after, limit } => {
                if limit > budget.items {
                    return Err(Error::Budget);
                }
                if after.is_some() {
                    return Err(Error::NotFound);
                }
                Ok(LookReply::Alarms(Page {
                    items: vec![self.alarm.clone()],
                    next: None,
                }))
            }
            // Slice-1 screen views of the simulated plant.
            LookQuery::Screens {}
            | LookQuery::LanguagePacks {}
            | LookQuery::Words { .. }
            | LookQuery::LanguageTerms(_)
            | LookQuery::LanguageTerm { .. }
            | LookQuery::OutputContracts {}
            | LookQuery::SourceContracts {}
            | LookQuery::SourceCameIn { .. }
            | LookQuery::OutputArrived { .. }
            | LookQuery::OutputPreview { .. }
            | LookQuery::Sources {}
            | LookQuery::Readings { .. }
            | LookQuery::Measures { .. }
            | LookQuery::Relationships { .. }
            | LookQuery::KindProposals {}
            | LookQuery::LinkProposals {}
            | LookQuery::LinkDraft { .. }
            | LookQuery::Machines { .. }
            | LookQuery::Plant { .. }
            | LookQuery::Unsure { .. }
            | LookQuery::TagPattern { .. }
            | LookQuery::NameGroups { .. }
            | LookQuery::UnknownWords { .. }
            | LookQuery::SetupDraft {}
            | LookQuery::SetupChoices {}
            | LookQuery::SchemaPreview { .. }
            | LookQuery::SchemaCheck { .. }
            | LookQuery::Trend { .. }
            | LookQuery::Flows {}
            | LookQuery::Kept {}
            | LookQuery::Guard {}
            | LookQuery::Documents { .. }
            | LookQuery::DocumentFile { .. }
            | LookQuery::DocumentDrawing { .. }
            | LookQuery::MachineKindProposals { .. }
            | LookQuery::Learning {} => self.plant.look(&query, budget),
            // What the person looking may do is the simulated policy's.
            LookQuery::Writes {} => self
                .plant
                .writes_for(caller.person.as_ref().map(Name::as_str)),
            LookQuery::AskSetup {} => self.ask.view().map(LookReply::AskSetup),
            LookQuery::Packages {} => self.packages.view().map(LookReply::Packages),
            // The door answers who is asking; an engine never does.
            LookQuery::SyntaxCheck {
                text,
                context,
                cursor,
            } => crate::fake_tags::syntax(&text, context, cursor).map(LookReply::Syntax),
            // The fake plant keeps no rules, no custom schemas, no grammar packs and no context hub.
            LookQuery::RegisterMap { .. } => Ok(LookReply::RegisterMap(Default::default())),
            LookQuery::Why { .. }
            | LookQuery::EvidenceConflicts { .. }
            | LookQuery::Viewer {}
            | LookQuery::Rules {}
            | LookQuery::Rule { .. }
            | LookQuery::RuleMoment { .. }
            | LookQuery::Schemas {}
            | LookQuery::Schema { .. }
            | LookQuery::SignalNames { .. } => Err(Error::Unsupported),
            LookQuery::ReadLog { query } => {
                if query.log.0 != kyubi_core::testing::sample_log() {
                    return Err(Error::NotFound);
                }
                if query.limit > budget.items {
                    return Err(Error::Budget);
                }
                let since = match query.cursor {
                    None => query.since.get(),
                    Some(name) => name
                        .as_str()
                        .strip_prefix("record-")
                        .and_then(|s| s.parse().ok())
                        .ok_or(Error::InvalidRequest)?,
                };
                let selected: Vec<_> = self
                    .rows
                    .iter()
                    .filter(|r| r.id().get() >= since)
                    .take(query.limit.get())
                    .map(LogEntry::from_envelope)
                    .collect();
                let used = selected
                    .iter()
                    .try_fold(0usize, |n, r| n.checked_add(r.envelope.len()))
                    .ok_or(Error::Budget)?;
                if used > budget.bytes.get() {
                    return Err(Error::Budget);
                }
                let through = self
                    .rows
                    .iter()
                    .filter(|r| r.id().get() >= since)
                    .nth(selected.len());
                let next = through
                    .map(|r| Name::new(format!("record-{}", r.id().get())))
                    .transpose()?;
                Ok(LookReply::Log(Page {
                    items: selected,
                    next,
                }))
            }
        }
    }
}
impl AuditSink for FakeEngine {
    fn record(&self, event: Audit) -> Result<(), Error> {
        increment(&self.audit_calls);
        if self.fail_audit.load(Ordering::Relaxed) {
            return Err(Error::AuditUnavailable);
        }
        let mut records = self.audits.lock().map_err(|_| Error::AuditUnavailable)?;
        if records.len() >= self.config.audit_entries.get() {
            return Err(Error::AuditUnavailable);
        }
        records.push_back(event);
        Ok(())
    }
}
#[async_trait]
impl Jobs for FakeEngine {
    async fn progress(&self, caller: &Caller, job: &JobHandle) -> Result<Progress, Error> {
        if let Some(progress) = self.plant.progress(caller, job) {
            return Ok(progress);
        }
        self.jobs
            .lock()
            .map_err(|_| Error::Unavailable)?
            .get(&job.id)
            .filter(|(owner, _)| owner.person == caller.person)
            .map(|(_, progress)| progress.clone())
            .ok_or(Error::NotFound)
    }
}
#[async_trait]
impl Run for FakeEngine {
    async fn review(&self, _: &Caller, _: RunChange) -> Result<ReviewResult, Error> {
        increment(&self.review_calls);
        Err(Error::Unsupported)
    }
    async fn apply(&self, _: &Caller, _: Apply) -> Result<JobHandle, Error> {
        increment(&self.review_calls);
        Err(Error::UnknownReview)
    }
}
#[async_trait]
impl Context for FakeEngine {
    async fn inspect(
        &self,
        _: &Caller,
        _: ContextResource,
        _: ReadBudget,
    ) -> Result<Page<Artifact>, Error> {
        Err(Error::Unsupported)
    }
    async fn review(&self, caller: &Caller, change: ContextChange) -> Result<ReviewResult, Error> {
        increment(&self.review_calls);
        self.plant.review(caller, &change)
    }
    async fn apply(&self, caller: &Caller, reviewed: Apply) -> Result<JobHandle, Error> {
        increment(&self.review_calls);
        self.plant.apply(caller, &reviewed)
    }
}
#[async_trait]
impl Uploads for FakeEngine {
    async fn upload(&self, _: &Caller, file: DocumentUpload) -> Result<DocumentUploaded, Error> {
        self.ask.keep_document(file)
    }
}
#[async_trait]
impl AskRules for FakeEngine {
    async fn start(&self, caller: &Caller, sentence: AskSentence) -> Result<JobHandle, Error> {
        self.ask.start_rule(caller, sentence)
    }
    async fn draft(&self, caller: &Caller, job: &JobHandle) -> Result<AskDraftView, Error> {
        self.ask.rule_draft(caller, job)
    }
    async fn keep(&self, caller: &Caller, job: &JobHandle) -> Result<AskDraftView, Error> {
        self.ask.keep_rule(caller, job)
    }
}
#[async_trait]
impl AskSetup for FakeEngine {
    async fn review(&self, caller: &Caller, change: AskSetupChange) -> Result<ReviewResult, Error> {
        increment(&self.review_calls);
        self.ask.review(caller, &change)
    }
    async fn apply(&self, caller: &Caller, reviewed: Apply) -> Result<JobHandle, Error> {
        increment(&self.review_calls);
        let progress = self.ask.apply(caller, &reviewed)?;
        let mut jobs = self.jobs.lock().map_err(|_| Error::Unavailable)?;
        let id = Name::new(format!("simulated-ask-setup-{}", jobs.len() + 1))?;
        jobs.insert(id.clone(), (caller.clone(), progress));
        Ok(JobHandle { id })
    }
}
#[async_trait]
impl kyubi_engine_api::Learning for FakeEngine {
    async fn review(
        &self,
        caller: &Caller,
        change: kyubi_engine_api::LearningChangeRequest,
    ) -> Result<ReviewResult, Error> {
        increment(&self.review_calls);
        self.plant.learning_review(caller, &change)
    }
    async fn apply(&self, caller: &Caller, reviewed: Apply) -> Result<JobHandle, Error> {
        increment(&self.review_calls);
        self.plant.learning_apply(caller, &reviewed)
    }
}
#[async_trait]
impl kyubi_engine_api::Writes for FakeEngine {
    async fn review(
        &self,
        caller: &Caller,
        change: kyubi_engine_api::WriteChangeRequest,
    ) -> Result<ReviewResult, Error> {
        increment(&self.review_calls);
        self.plant.write_review(caller, &change)
    }
    async fn apply(&self, caller: &Caller, reviewed: Apply) -> Result<JobHandle, Error> {
        increment(&self.review_calls);
        self.plant.write_apply(caller, &reviewed)
    }
}
#[async_trait]
impl AskField for FakeEngine {
    async fn start(&self, _: &Caller, _: FieldAsk) -> Result<JobHandle, Error> {
        Err(Error::Unsupported)
    }
    async fn start_site(&self, caller: &Caller, ask: AskSentence) -> Result<JobHandle, Error> {
        if !ask.attachments.is_empty() {
            return Err(Error::InvalidRequest);
        }
        self.plant.site_ask_start(caller, &ask.sentence)
    }
    async fn draft(&self, caller: &Caller, job: &JobHandle) -> Result<SchemaDraftView, Error> {
        self.plant.site_ask_draft(caller, job)
    }
}
#[async_trait]
impl SetUp for FakeEngine {
    async fn inspect(
        &self,
        _: &Caller,
        _: SetupResource,
        _: ReadBudget,
    ) -> Result<Page<Artifact>, Error> {
        Err(Error::Unsupported)
    }
    async fn review(&self, caller: &Caller, change: SetupChange) -> Result<ReviewResult, Error> {
        increment(&self.review_calls);
        self.plant.setup_review(caller, &change)
    }
    async fn apply(&self, caller: &Caller, reviewed: Apply) -> Result<JobHandle, Error> {
        increment(&self.review_calls);
        self.plant.setup_apply(caller, &reviewed)
    }
}
