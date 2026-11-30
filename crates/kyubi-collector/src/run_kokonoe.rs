//! Composition of independently installed delivery packages over the sealed read port.
use crate::{channels::Channels, kokonoe_config::KokonoeConfig};
use anyhow::{Context as _, Result, ensure};
use kyubi_adapter_contract::{
    adapter::ResourceKind,
    adapter_sink::{DeliveryPolicy, MappingRow, PositionStore},
};
use kyubi_context::ChannelMapping;
use kyubi_core::{EdgeId, LogReplaySource, SourceChannel};
use kyubi_credentials::CredentialProvider;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio_util::sync::CancellationToken;
/// The folder, in the state folder, that holds delivery positions.
pub const DIR: &str = "kokonoe";
/// The command that runs a Kokonoe process (`kokonoe run`): its immutable CLI identity.
pub const COMMAND: &str = "kokonoe";
/// Makes a fresh delivery object for each start of one destination.
type Start = Box<
    dyn Fn() -> Result<kyubi_sink_process::ProcessSink, kyubi_sink_process::Error> + Send + Sync,
>;
/// One destination, ready to start and to start again after it ends.
struct Destination {
    id: String,
    start: Start,
    host: kyubi_adapter_contract::adapter_sink::HostPolicy,
    store: Arc<kyubi_sink_process::FilePositions>,
    observer: Option<Arc<dyn kyubi_adapter_contract::operations::PublishObserver>>,
    alarms: Option<Arc<dyn kyubi_core::AlarmSink>>,
}
/// What every destination of one host shares, held ones included: a held output that
/// recovers joins these, never a copy of its own.
#[derive(Clone)]
struct Shared {
    /// The worker budget.
    admission: Arc<kyubi_process::Admission>,
    /// Bytes of unconfirmed batches, all destinations together.
    memory: Arc<kyubi_sink_process::MemoryBudget>,
    /// Destinations the worker budget takes, at start.
    workers: usize,
    /// How long shutdown waits, in milliseconds: the longest confirmation deadline of every
    /// destination that started, raised when a held one recovers.
    bound_ms: Arc<std::sync::atomic::AtomicU64>,
}
impl Shared {
    fn wait_at_least(&self, waits: Duration) {
        self.bound_ms.fetch_max(
            u64::try_from(waits.as_millis()).unwrap_or(u64::MAX),
            std::sync::atomic::Ordering::AcqRel,
        );
    }
    fn bound(&self) -> Duration {
        Duration::from_millis(self.bound_ms.load(std::sync::atomic::Ordering::Acquire))
    }
}
/// Destinations ready to deliver, built from a pinned revision.
pub struct Prepared {
    sinks: Vec<Destination>,
    hosts: Vec<(String, Arc<kyubi_sink_process::Host>)>,
    root: PathBuf,
    shared: Shared,
}
impl Prepared {
    /// After a person fixed the cause: resend one destination's set-aside records and,
    /// when none is refused any more, lift its stop. Same composition as a running delivery.
    pub async fn resend(
        &self,
        destination: &str,
        log: &kyubi_core::LogId,
    ) -> Result<kyubi_sink_process::ResendReport> {
        let (_, host) = self
            .hosts
            .iter()
            .find(|(id, _)| id == destination)
            .with_context(|| format!("No enabled destination named {destination}"))?;
        Ok(kyubi_sink_process::resend(&**host, &positions(&self.root), destination, log).await?)
    }
    /// Send the one alarm of a destination that stops to the run's alarm hand-off.
    pub fn alarmed(mut self, alarms: &Arc<dyn kyubi_core::AlarmSink>) -> Self {
        self.sinks = self
            .sinks
            .into_iter()
            .map(|destination| {
                let start = destination.start;
                let given = alarms.clone();
                Destination {
                    start: Box::new(move || Ok(start()?.alarmed(given.clone()))),
                    alarms: Some(alarms.clone()),
                    ..destination
                }
            })
            .collect();
        self
    }
}
/// Positions and set-aside records of every destination, under one delivery state folder.
pub fn positions(root: &Path) -> kyubi_sink_process::FilePositions {
    kyubi_sink_process::FilePositions::new(root.join("positions"))
}
/// The site's set-aside settings file in the delivery state folder, if any.
pub(crate) fn set_aside_settings(root: &Path) -> Result<Option<String>> {
    site_settings(root, kyubi_config::installed_sinks::SET_ASIDE_FILE)
}
/// A site's replacement for one shipped settings file, in the delivery state folder.
pub(crate) fn site_settings(root: &Path, name: &str) -> Result<Option<String>> {
    match std::fs::read_to_string(root.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
/// The publishing destinations of one pinned revision, ready to build.
#[derive(Clone)]
pub struct Pinned {
    destinations: KokonoeConfig,
    channels: Channels,
    path: PathBuf,
    configured: Vec<SourceChannel>,
    edge: EdgeId,
    mappings: Vec<ChannelMapping>,
    positions: Option<PathBuf>,
    credentials: Option<Arc<dyn CredentialProvider>>,
    metrics: Option<Arc<crate::ops_metrics::Metrics>>,
    policy: kyubi_adapter_contract::configuration::PublishingPolicy,
    owners: kyubi_core::KindOwners,
    /// Only the destinations whose package declares the rules capability (the rules log's).
    rules_only: bool,
    /// Only these destinations (by connection id), when given: the outputs a derived log's
    /// owner lists for it.
    only: Option<std::collections::BTreeSet<String>>,
    /// The site dictionaries this host built, shared by every check of its outputs.
    words: Arc<crate::site_language::SiteWordsCache>,
    /// The site's definitions log, where a label coming into force is sealed: the program's
    /// one writer of it when given ([`Pinned::with_definitions`]).
    definitions: Arc<crate::definitions_log::Writing>,
    /// The wall clock a label coming into force is sealed by, from the program.
    clock: crate::engine_ports::Clock,
}
impl Pinned {
    /// Pin the destinations, channels and mappings of a configuration.
    pub fn capture(
        config: &KokonoeConfig,
        channels: &Channels,
        configured: &[SourceChannel],
        edge: &EdgeId,
        path: &Path,
        owners: &kyubi_core::KindOwners,
    ) -> Result<Self> {
        let mappings = crate::mapping_bundle::current(&crate::state::store(path))
            .and_then(|b| crate::log_view::mappings_at(&b.mapping, channels, configured))?;
        Ok(Self {
            destinations: config.clone(),
            channels: channels.clone(),
            path: path.into(),
            configured: configured.to_vec(),
            edge: edge.clone(),
            mappings,
            positions: None,
            credentials: None,
            metrics: None,
            policy: Default::default(),
            owners: owners.clone(),
            rules_only: false,
            only: None,
            words: Arc::default(),
            definitions: Arc::new(crate::definitions_log::Writing::definitions(path)),
            clock: crate::engine_ports::system_clock(),
        })
    }
    /// Seal labels coming into force by the program's clock.
    pub fn with_clock(mut self, clock: crate::engine_ports::Clock) -> Self {
        self.clock = clock;
        self
    }
    /// Seal labels coming into force through the program's one writer of the definitions log,
    /// so a label's check and its record never race another change of that log.
    pub fn with_definitions(mut self, log: Arc<crate::definitions_log::Writing>) -> Self {
        self.definitions = log;
        self
    }
    /// Keep only the destinations whose package declares the rules capability: the outputs
    /// the rules role attaches to its rules log (rule actions, rule results).
    pub fn rules_only(mut self) -> Self {
        self.rules_only = true;
        self
    }
    /// Keep only these destinations, by connection id: the outputs listed for a derived log
    /// (formula results). An id no destination has is ignored.
    pub fn only(mut self, ids: std::collections::BTreeSet<String>) -> Self {
        self.only = Some(ids);
        self
    }
    /// Keep delivery positions in this folder.
    pub fn with_positions(mut self, path: PathBuf) -> Self {
        self.positions = Some(path);
        self
    }
    /// Resolve destination credentials through this provider.
    pub fn with_credentials(mut self, provider: Arc<dyn CredentialProvider>) -> Result<Self> {
        self.credentials = Some(provider);
        Ok(self)
    }
    /// Publish within these limits.
    pub fn with_policy(
        mut self,
        policy: kyubi_adapter_contract::configuration::PublishingPolicy,
    ) -> Self {
        self.policy = policy;
        self
    }
    pub(crate) fn observed(mut self, metrics: Arc<crate::ops_metrics::Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }
    /// Prepare every destination's delivery. One output that cannot be prepared (its
    /// contract, schema, package, credential or settings do not resolve) is held with its
    /// reason and checks again on its own; every other output and all reading start.
    pub fn build(&self) -> Result<Prepared> {
        let (prepared, held) = self.assemble(None, None)?;
        self.holding(prepared, held)
    }
    /// The output's sink if it can be prepared now; why not, as `Held`, otherwise. It joins
    /// the host's shared budgets and reports to the face its supervisor reports to.
    fn ready(
        &self,
        id: &str,
        shared: &Shared,
        face: Option<Arc<dyn kyubi_adapter_contract::operations::PublishObserver>>,
    ) -> Result<kyubi_sink_process::ProcessSink, kyubi_sink_process::Error> {
        use kyubi_sink_process::Error;
        let one = self
            .clone()
            .only(std::collections::BTreeSet::from([id.to_owned()]));
        let (prepared, failed) = one
            .assemble(Some(shared), face)
            .map_err(|e| Error::Held(held(id, &e)))?;
        if let Some((_, why)) = failed.into_iter().next() {
            return Err(Error::Held(why));
        }
        let destination = prepared.sinks.into_iter().next().ok_or_else(|| {
            if self.rules_only {
                // Resolved without the rules capability: not the rules log's, and never will
                // be on this revision. It leaves the rules host, said once.
                Error::NotHere(not_the_rules_logs(id))
            } else {
                Error::NotHere(format!("{id} is not among this revision's outputs"))
            }
        })?;
        (destination.start)().map_err(|e| match e {
            Error::Held(why) => Error::Held(why),
            other => Error::Held(kyubi_sink_process::Held::new(
                other.to_string(),
                format!("output {id}: {other}"),
            )),
        })
    }
    /// Held outputs become destinations whose every start prepares them again.
    fn holding(
        &self,
        mut prepared: Prepared,
        held: Vec<(String, kyubi_sink_process::Held)>,
    ) -> Result<Prepared> {
        let shared = prepared.shared.clone();
        for (id, _why) in held {
            // The supervisor reports it held, with its own check's reason, on its first check.
            // The site's waits for this output; the shipped ones when the site's file is what
            // holds it.
            let site = site_settings(
                &prepared.root,
                kyubi_config::installed_sinks::DESTINATION_HOST_FILE,
            )
            .ok()
            .flatten();
            let host = kyubi_config::installed_sinks::destination_host(site.as_deref(), &id)
                .or_else(|_| kyubi_config::installed_sinks::destination_host(None, &id))
                .context("shipped destination-host settings are invalid")?;
            // One face per output, held or recovered: the supervisor and the sink it starts
            // once the cause is fixed report to the same one.
            let observer = self.metrics.as_ref().map(|metrics| metrics.face(&id));
            let pinned = self.clone();
            let name = id.clone();
            let (shared, face) = (shared.clone(), observer.clone());
            prepared.sinks.push(Destination {
                id,
                start: Box::new(move || pinned.ready(&name, &shared, face.clone())),
                host,
                store: Arc::new(positions(&prepared.root)),
                observer,
                alarms: None,
            });
        }
        Ok(prepared)
    }
    /// The site dictionary and label policy as the workspace has them now (built once per
    /// revision and shared): a held output checked again labels by today's words and policy,
    /// never by those of the host's start.
    fn words(&self) -> std::result::Result<Option<Arc<crate::site_language::SiteWords>>, String> {
        self.channels.site_words(&self.path, &self.words)
    }
    /// Every destination this revision can prepare now, and the ones it cannot, with why.
    /// `shared` is the host's, when one output is prepared again; `face` the face its
    /// supervisor reports to.
    fn assemble(
        &self,
        shared: Option<&Shared>,
        face: Option<Arc<dyn kyubi_adapter_contract::operations::PublishObserver>>,
    ) -> Result<(Prepared, Vec<(String, kyubi_sink_process::Held)>)> {
        let root = self
            .positions
            .clone()
            .unwrap_or_else(|| crate::state::dir(&self.path).join(DIR));
        let root = std::path::absolute(root)?;
        let provider = self
            .credentials
            .as_deref()
            .context("Credential resolver was not injected")?;
        let settings = crate::settings::effective(&self.path)?;
        let mut failed: Vec<(String, kyubi_sink_process::Held)> = vec![];
        // Each output checked alone, with every check reading gets as a whole (its name, its
        // admission, runtime, package, credentials and declaration): one that fails holds
        // only itself.
        let mut launches = vec![];
        for (n, connection) in self.destinations.iter().enumerate() {
            if self
                .only
                .as_ref()
                .is_some_and(|ids| !ids.contains(connection.id.as_str()))
            {
                continue;
            }
            let repeated = crate::output_checks::repeated(&self.destinations, n);
            match crate::output_checks::output(
                &crate::state::dir(&self.path),
                &self.channels.installed,
                connection,
                repeated,
                &settings,
            ) {
                Ok(found) => launches.push(found),
                Err(why) => failed.push((connection.id.clone(), why)),
            }
        }
        let launches: Vec<_> = if self.rules_only {
            // A rules log takes only outputs whose package declares rules. One whose package
            // does not resolve may be one: it is held here too, and checks again. One that
            // resolves without it is not the rules log's, and says so.
            launches
                .into_iter()
                .filter(|launch| {
                    let rules = launch.package.manifest.sink.as_ref().is_some_and(|sink| {
                        sink.capabilities
                            .contains(&kyubi_adapter_contract::adapter_sink::Capability::Rules)
                    });
                    if !rules {
                        tracing::info!(
                            output = %launch.connection.id,
                            "{}", not_the_rules_logs(&launch.connection.id)
                        );
                    }
                    rules
                })
                .collect()
        } else {
            launches
        };

        // A site file that cannot be read holds every output that reads it, not the host.
        let unreadable = |e: anyhow::Error| format!("{e:#}");
        let site = set_aside_settings(&root).map_err(unreadable);
        let site_host = site_settings(&root, kyubi_config::installed_sinks::DESTINATION_HOST_FILE)
            .map_err(unreadable);
        // Checking a held output again: the host's budgets were fixed at start.
        let rechecking = shared.is_some();
        let shared = match shared {
            Some(shared) => shared.clone(),
            None => {
                // One memory budget for every destination of this host: the site's top-level
                // setting, the shipped one when the site's file does not read (the outputs
                // that read it are held with why).
                let site_memory = site_host.as_ref().ok().and_then(|site| {
                    kyubi_config::installed_sinks::destination_host(site.as_deref(), "").ok()
                });
                let memory = match site_memory {
                    Some(host) => host,
                    None => kyubi_config::installed_sinks::destination_host(None, "")
                        .context("shipped destination-host settings are invalid")?,
                }
                .delivery_memory_bytes;
                Shared {
                    admission: Arc::new(kyubi_process::Admission::new(
                        settings.runtime.max_source_workers,
                    )?),
                    memory: kyubi_sink_process::MemoryBudget::new(memory),
                    workers: settings.runtime.max_source_workers.get(),
                    bound_ms: Arc::new(std::sync::atomic::AtomicU64::new(
                        self.policy.shutdown_slack_ms.get(),
                    )),
                }
            }
        };
        // The worker budget takes the first destinations; the others are held with why.
        let over: std::collections::BTreeSet<&str> = self
            .destinations
            .iter()
            .skip(shared.workers)
            .map(|d| d.id.as_str())
            .collect();
        let mut sinks = vec![];
        let mut hosts = vec![];
        let mappings = mapping_rows(&self.configured, &self.mappings, &self.channels.context)?;
        // Each output names signals in its own schema, when the site gives it one.
        let schemas = crate::output_schemas::OutputSchemas::prepare(&self.path, &self.mappings);
        let ceiling: DeliveryPolicy =
            kyubi_config::input::parse_toml(kyubi_config::installed_sinks::DEFAULTS)?;
        for launch in launches {
            let id = launch.connection.id.clone();
            if over.contains(id.as_str()) {
                failed.push((
                    id.clone(),
                    kyubi_sink_process::Held::new(
                        format!(
                            "{id} waits: this box runs {} outputs at most and {} are set up; \
                             allow more in the settings and restart Kyubi",
                            shared.workers,
                            self.destinations.len()
                        ),
                        format!(
                            "output {id}: {} outputs are installed and the worker budget \
                             (max_source_workers) takes {}",
                            self.destinations.len(),
                            shared.workers
                        ),
                    ),
                ));
                continue;
            }
            let prepared =
                (|| -> Result<(Destination, Arc<kyubi_sink_process::Host>, Duration)> {
                    let store = Arc::new(positions(&root));
                    let positions: Arc<dyn PositionStore> = store.clone();
                    let unreadable =
                        || Plain("the site's output settings file cannot be read".into());
                    let site = site
                        .as_ref()
                        .map_err(|e| anyhow::anyhow!("{e}"))
                        .context(unreadable())?;
                    let site_host = site_host
                        .as_ref()
                        .map_err(|e| anyhow::anyhow!("{e}"))
                        .context(unreadable())?;
                    let aside = kyubi_config::installed_sinks::set_aside(site.as_deref(), &id)
                        .context("set-aside settings are invalid")
                        .context(unreadable())?;
                    let host_policy =
                        kyubi_config::installed_sinks::destination_host(site_host.as_deref(), &id)
                            .context("destination-host settings are invalid")
                            .context(unreadable())?;
                    // A site file fixed while the output was held: its waits and limits apply
                    // now; the one memory budget of the host only after a restart.
                    if rechecking
                        && host_policy.delivery_memory_bytes.get() != shared.memory.bytes()
                    {
                        tracing::warn!(
                            output = %id,
                            "the site's delivery memory budget ({} bytes) takes effect after \
                             Kyubi restarts; this host keeps {} bytes until then",
                            host_policy.delivery_memory_bytes,
                            shared.memory.bytes()
                        );
                    }
                    // The output's signed mapping contract, checked against the target before
                    // each batch.
                    let contract = crate::output_contracts::check(&root, &id)
                        .with_context(|| format!("output {id}: mapping contract"))?;
                    let mut rows = schemas.rows(&id, &mappings).context(Plain(
                        if schemas.readable() {
                            format!(
                                "{id}'s output schema cannot name its signals: correct the schema"
                            )
                        } else {
                            "the output schemas file cannot be read".into()
                        },
                    ))?;
                    // Only an output that labels needs the site's words; one that cannot read
                    // them waits, with why.
                    let words = match (&contract, &self.channels.ontology) {
                        (Some(_), Some(_)) => self.words().map_err(|why| {
                            anyhow::anyhow!("{why}").context(Plain(format!(
                                "{id} waits: the site's words cannot be read"
                            )))
                        })?,
                        _ => None,
                    };
                    let renders_labels = words.is_some();
                    if let (Some(signed), Some(words)) = (&contract, &words) {
                        let (dictionary, labels) = (&*words.dictionary, &words.labels);
                        // The measure's number with its label in the output's language: an
                        // output stores the number and keeps the label apart, so a new label
                        // never splits history.
                        let mut labelled = Vec::new();
                        for (n, row) in rows.iter().enumerate() {
                            if let Some(label) = row.fields.get("measure").and_then(|alias| {
                                labels.concept_label(
                                    dictionary,
                                    kyubi_context::dictionary_pack::ConceptGroup::SignalProperty,
                                    alias,
                                    signed.language(),
                                )
                            }) {
                                labelled.push((n, label));
                            }
                        }
                        // When each label took effect: its label-in-force record, sealed now
                        // when the label is new or changed (docs/designs/thesaurus.md), so a
                        // label row is dated by that, never by when the output opens.
                        let concept_labels: Vec<_> =
                            labelled.iter().map(|(_, label)| label.clone()).collect();
                        let since = crate::labels_in_force::seal(
                            &self.definitions,
                            kyubi_core::Limit::new(
                                u32::try_from(
                                    crate::settings::effective(&self.path)?
                                        .inspection
                                        .page_records
                                        .get(),
                                )
                                .unwrap_or(u32::MAX)
                                .min(kyubi_core::Limit::MAX),
                            )?,
                            &concept_labels,
                            crate::labels_in_force::cause_in(dictionary),
                            self.clock.now().get(),
                        )
                        .context(Plain(format!(
                            "{id} waits: when its labels took effect cannot be sealed"
                        )))?;
                        for (n, label) in labelled {
                            let at = since
                                .get(&(label.concept, label.language.clone()))
                                .copied()
                                .ok_or_else(|| anyhow::anyhow!("a label was not sealed"))?;
                            let row = &mut rows[n];
                            row.fields.insert(
                                kyubi_adapter_contract::adapter_sink::MEASURE_LABEL_SINCE.into(),
                                at.to_string(),
                            );
                            row.fields.insert(
                                kyubi_adapter_contract::adapter_sink::MEASURE_LABEL.into(),
                                serde_json::to_string(&label)?,
                            );
                        }
                    }
                    let (host, policy) = host(
                        Writer {
                            edge: &self.edge,
                            site_name: self.channels.context.site_name(),
                        },
                        launch,
                        provider,
                        &root,
                        rows,
                        shared.admission.clone(),
                        &self.owners,
                    )?;
                    let waits = Duration::from_millis(policy.ack_timeout_ms.get())
                        .saturating_add(Duration::from_millis(self.policy.shutdown_slack_ms.get()));
                    let host = Arc::new(host.keeping(host_policy.kept_output_bytes));
                    let observer = face
                        .clone()
                        .or_else(|| self.metrics.as_ref().map(|metrics| metrics.face(&id)));
                    let name = id.clone();
                    let (host_settings, kept_store, shown) =
                        (host_policy.clone(), store.clone(), observer.clone());
                    let (memory, ceiling) = (shared.memory.clone(), ceiling.clone());
                    let state = root.clone();
                    let output = id.clone();
                    let opened_language =
                        contract.as_ref().map(|c| c.language().map(str::to_owned));
                    let updates: Arc<kyubi_sink_process::ContractUpdate> =
                        Arc::new(move |current| {
                            let next = crate::output_contracts::newer(&state, &output, current)
                                .map_err(|e| {
                                    format!("contract of {output} cannot be checked: {e:#}")
                                })?;
                            if renders_labels
                                && let Some(next) = &next
                                && opened_language.as_ref().map(|l| l.as_deref())
                                    != Some(next.language())
                            {
                                return Err(format!(
                                    "waiting for the updated label mapping of {output}"
                                ));
                            }
                            Ok(next)
                        });
                    let kept_host = host.clone();
                    let start: Start = Box::new(move || {
                        // A restart starts again from the package's starting sizes.
                        let mut sink = kyubi_sink_process::ProcessSink::new(
                            name.clone(),
                            policy.clone(),
                            host_policy.clone(),
                            host.clone(),
                            positions.clone(),
                        )?
                        .bounded(&ceiling)?
                        .sharing(memory.clone())?
                        .setting_aside(store.clone(), aside.clone());
                        if let Some(observer) = &observer {
                            sink = sink.observed(observer.clone());
                        }
                        if let Some(contract) = &contract {
                            sink = sink.contracted(contract.clone());
                        }
                        Ok(sink.following_contract(updates.clone()))
                    });
                    // Settings are checked now, not at the first start.
                    start()?;
                    Ok((
                        Destination {
                            id: id.clone(),
                            start,
                            host: host_settings,
                            store: kept_store,
                            observer: shown,
                            alarms: None,
                        },
                        kept_host,
                        waits,
                    ))
                })();
            match prepared {
                Ok((destination, host, waits)) => {
                    shared.wait_at_least(waits);
                    hosts.push((id, host));
                    sinks.push(destination);
                }
                Err(why) => {
                    let held = held(&id, &why);
                    failed.push((id, held));
                }
            }
        }
        Ok((
            Prepared {
                sinks,
                hosts,
                root,
                shared,
            },
            failed,
        ))
    }
}
/// Why the rules log does not deliver to an output, in plain words.
fn not_the_rules_logs(id: &str) -> String {
    format!("{id} does not take rule results, so the rules log does not deliver to it")
}
/// What the screens say about a cause, in plain words; the cause it wraps goes to the log.
#[derive(Debug)]
struct Plain(String);
impl std::fmt::Display for Plain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
/// Why an output is held: the plain reason a known cause gives (a contract signed on another
/// form, a login that cannot be reached, a site file that does not read), else a plain
/// pointer to the log. Never the raw chain: it carries reference ids, file and setting names;
/// the details keep it, with the output's id, for the log.
fn held(id: &str, why: &anyhow::Error) -> kyubi_sink_process::Held {
    if let Some(other) = why.downcast_ref::<crate::output_contracts::OtherForm>() {
        return kyubi_sink_process::Held::new(
            other.to_string(),
            format!("output {id}: mapping contract: {}", other.details()),
        );
    }
    let reason = if let Some(plain) = why.downcast_ref::<Plain>() {
        plain.0.clone()
    } else if why
        .downcast_ref::<kyubi_credentials::CredentialError>()
        .is_some()
    {
        format!("{id} cannot reach its login: add it on the output's set-up page")
    } else {
        format!("{id} cannot start: the program's log says why")
    };
    kyubi_sink_process::Held::new(reason, format!("output {id}: {why:#}"))
}
fn mapping_rows(
    configured: &[SourceChannel],
    mappings: &[ChannelMapping],
    context: &kyubi_context::schema_pack::Engine,
) -> Result<Vec<MappingRow>> {
    configured
        .iter()
        .map(|channel| {
            let mut fields = BTreeMap::from([
                ("device".into(), channel.device.to_string()),
                ("address".into(), channel.address.to_string()),
                ("encoding".into(), channel.encoding.name().to_owned()),
            ]);
            if let Some(mapping) = mappings
                .iter()
                .find(|m| m.device == channel.device && m.address == channel.address)
            {
                if let Some(path) = &mapping.path {
                    fields.insert("context".into(), serde_json::to_string(path)?);
                }
                if let Some(unit) = &mapping.uom {
                    fields.insert("uom".into(), unit.to_string());
                }
                if let Some(alias) = &mapping.measure {
                    fields.insert("measure".into(), alias.clone());
                }
                fields.extend(kyubi_context::engineering::row_fields(context, mapping));
            }
            if !fields.contains_key("context")
                && context
                    .pack
                    .levels
                    .as_deref()
                    .unwrap_or_default()
                    .is_empty()
            {
                use kyubi_context_contract::context::ContextResolver;
                fields.insert(
                    "context".into(),
                    serde_json::to_string(&context.resolve(&fields, channel.address.as_str())?)?,
                );
            }
            Ok(MappingRow {
                channel: channel.id().to_string(),
                fields,
            })
        })
        .collect()
}
fn namespace(launch: &kyubi_config::installed_sources::Launch) -> Result<String> {
    Ok(crate::mapping_commit::digest_of(&serde_json::to_vec(&(
        &launch.connection.id,
        &launch.package.manifest.id,
        &launch.package.manifest.version,
        &launch.package.digest,
    ))?))
}
/// Who a destination writes for: the box's id (its records' identity) and the site's signed
/// name for readable rows, when one was signed.
#[derive(Clone, Copy)]
pub struct Writer<'a> {
    /// The box's edge id.
    pub edge: &'a EdgeId,
    /// The site's name as its signed set-up gave it ("Porto Plant").
    pub site_name: Option<&'a str>,
}
impl<'a> From<&'a EdgeId> for Writer<'a> {
    /// A box whose site has no signed name (settings checks, which write nothing).
    fn from(edge: &'a EdgeId) -> Self {
        Self {
            edge,
            site_name: None,
        }
    }
}
/// "What arrived" at one output: its package opens the target as the running output would,
/// reads back what landed (newest first, at most `limit`, after page `after`) and closes.
/// Nothing is delivered and no position changes.
///
/// # Errors
/// The package cannot read its target back, or the target cannot be opened.
pub async fn arrived(
    config: &Path,
    launch: kyubi_config::installed_sources::Launch,
    provider: &dyn CredentialProvider,
    owners: &kyubi_core::KindOwners,
    limit: std::num::NonZeroUsize,
    after: Option<String>,
) -> Result<(
    Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
    Option<String>,
)> {
    let policy = crate::settings::effective(config)?;
    let edge = crate::channels::Channels::load(config)?.edge_id(None)?;
    let admission = Arc::new(kyubi_process::Admission::new(
        policy.runtime.max_source_workers,
    )?);
    let root = std::path::absolute(crate::state::dir(config).join(DIR))?;
    let (host, _) = host(&edge, launch, provider, &root, vec![], admission, owners)?;
    Ok(host
        .arrived(&kyubi_core::LogId::raw(edge), limit, after)
        .await?)
}
/// "Will send" at one output: the `records` most recent records of the site's log (readings
/// only; a gap or a context snapshot is not what a person checks a map against), rendered by
/// the output's package under `lines` as its delivery would, without sending. The package opens
/// its target as the running output would and closes; nothing is delivered, no position moves.
///
/// # Errors
/// The log cannot be read, the package cannot render without sending, or the target cannot be
/// opened.
pub async fn preview(
    config: &Path,
    launch: kyubi_config::installed_sources::Launch,
    provider: &dyn CredentialProvider,
    owners: &kyubi_core::KindOwners,
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    records: std::num::NonZeroUsize,
    limit: std::num::NonZeroUsize,
) -> Result<(
    Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>,
    u64,
    Option<kyubi_core::TimestampMs>,
)> {
    let policy = crate::settings::effective(config)?;
    let edge = crate::channels::Channels::load(config)?.edge_id(None)?;
    let (recent, at) = crate::log_view::recent_readings(config, owners, records).await?;
    let admission = Arc::new(kyubi_process::Admission::new(
        policy.runtime.max_source_workers,
    )?);
    let root = std::path::absolute(crate::state::dir(config).join(DIR))?;
    let (host, _) = host(&edge, launch, provider, &root, vec![], admission, owners)?;
    let (items, more) = host
        .preview(&kyubi_core::LogId::raw(edge), &recent, lines, limit)
        .await?;
    Ok((items, more, at))
}
/// Resolve one pinned package. Same composition is used by review/test and running delivery.
pub fn host<'a>(
    writer: impl Into<Writer<'a>>,
    launch: kyubi_config::installed_sources::Launch,
    provider: &dyn CredentialProvider,
    root: &Path,
    mappings: Vec<MappingRow>,
    admission: Arc<kyubi_process::Admission>,
    owners: &kyubi_core::KindOwners,
) -> Result<(kyubi_sink_process::Host, DeliveryPolicy)> {
    let writer = writer.into();
    let manifest = &launch.package.manifest;
    ensure!(
        manifest.resources == ResourceKind::Sink
            && manifest.contract == kyubi_adapter_contract::adapter_sink::CONTRACT,
        "Pinned package does not implement delivery"
    );
    let delivery = manifest
        .sink
        .clone()
        .context("Package delivery policy missing")?
        .policy;
    let ceiling: DeliveryPolicy =
        kyubi_config::input::parse_toml(kyubi_config::installed_sinks::DEFAULTS)?;
    delivery.within(&ceiling).map_err(anyhow::Error::msg)?;
    manifest
        .setup
        .validate_draft_details(&launch.connection.settings)
        .map_err(anyhow::Error::msg)?;
    let mut credentials = kyubi_credentials::CredentialValues::new();
    for field in &manifest.credentials {
        if let Some(reference) = launch
            .connection
            .settings
            .values
            .get(&field.field)
            .filter(|value| !value.is_empty())
        {
            provider.validate(reference)?;
            credentials.insert(
                field.field.clone(),
                provider.resolve(reference, field.value_max_bytes)?,
            );
        }
    }
    let identity = namespace(&launch)?;
    let directory = kyubi_process::fingerprint_directory(&root.join("packages"), &identity)?;
    let mut environment =
        kyubi_config::installed_sources::environment(&directory.join("temporary"))
            .map_err(std::io::Error::other)?;
    environment.extend(launch.data_environment);
    environment.insert(
        kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV.into(),
        directory.as_os_str().to_owned(),
    );
    environment.insert(
        kyubi_adapter_contract::adapter_sink::DESTINATION_ID_ENV.into(),
        launch.connection.id.into(),
    );
    environment.insert(
        kyubi_adapter_contract::adapter_source::COLLECTOR_ID_ENV.into(),
        writer.edge.as_str().into(),
    );
    // The site's signed name for readable rows ("Porto Plant"); the box's id stays the identity.
    if let Some(name) = writer.site_name {
        environment.insert(
            kyubi_adapter_contract::adapter_sink::SITE_NAME_ENV.into(),
            name.into(),
        );
    }
    let host = kyubi_sink_process::Host::new(
        kyubi_sink_process::Configuration {
            package: launch.package,
            process: kyubi_process::ProcessSpec {
                executable: launch.executable,
                arguments: launch.arguments,
                environment,
                checked: launch.checked,
            },
            policy: delivery.clone(),
            settings: launch.connection.settings,
            mappings,
            credentials,
        },
        &ceiling,
        admission,
        owners,
    )?;
    Ok((host, delivery))
}
/// Per-destination shutdown evidence; protocol details stay inside the package.
pub struct Report {
    /// Everything queued was handed over.
    pub drained: bool,
    /// The destination acknowledged going offline.
    pub offline_acked: bool,
    /// The last record it has.
    pub position: Option<kyubi_core::SeqId>,
}
/// The running delivery tasks, one per destination.
pub struct KokonoeTasks {
    stop: CancellationToken,
    tasks: Vec<(
        String,
        tokio::task::JoinHandle<Option<Report>>,
        tokio::task::AbortHandle,
    )>,
    /// Read at shutdown: a held output that recovered since start counts.
    shared: Shared,
}
impl KokonoeTasks {
    /// In-process delivery shares the verified writer's synced head and growing
    /// sparse index; the separate-process/replica commands still use `spawn`.
    pub(crate) fn from_writer(
        prepared: Prepared,
        writer: &kyubi_wal::WalWriter<kyubi_wal::Sealing>,
    ) -> Self {
        Self::spawn(prepared, &writer.reader())
    }
    /// Start delivering from a log reader.
    pub fn spawn(prepared: Prepared, reader: &dyn LogReplaySource) -> Self {
        let stop = CancellationToken::new();
        let tasks = prepared
            .sinks
            .into_iter()
            .map(|destination| {
                let Destination {
                    id,
                    start,
                    host,
                    store,
                    observer,
                    alarms,
                } = destination;
                let mut reader = reader.reader();
                let mut supervisor =
                    kyubi_sink_process::Supervisor::new(id.clone(), reader.log().clone(), host)
                        .stopping(store);
                if let Some(observer) = observer {
                    supervisor = supervisor.observed(observer);
                }
                if let Some(alarms) = alarms {
                    supervisor = supervisor.alarmed(alarms);
                }
                let stopped = stop.clone();
                let inner = tokio::spawn(async move {
                    let shutdown = move || -> kyubi_core::BoxFuture<'static, ()> {
                        Box::pin(stopped.clone().cancelled_owned())
                    };
                    // Ends only when asked to stop: errors, panics and an incompatible
                    // package are started again through the waits, up to the hourly limit.
                    let finished = supervisor.run(start, &mut *reader, shutdown).await?;
                    Some(Report {
                        drained: finished.position >= finished.head,
                        offline_acked: finished.clean,
                        position: finished.position,
                    })
                });
                let abort=inner.abort_handle();
                let observed=id.clone();
                let task=tokio::spawn(async move {
                    match inner.await {Ok(report)=>report,Err(_)=>{tracing::error!(destination=%observed,"destination worker stopped; ingestion continues");None}}
                });
                (id, task,abort)
            })
            .collect();
        Self {
            stop,
            tasks,
            shared: prepared.shared,
        }
    }
    /// Stop every task within the bound and collect what each says.
    pub async fn finish(mut self) -> Vec<(String, Option<Report>)> {
        self.stop.cancel();
        let deadline = tokio::time::Instant::now() + self.shared.bound();
        let mut reports = vec![];
        for (id, mut task, abort) in std::mem::take(&mut self.tasks) {
            let report = match tokio::time::timeout_at(deadline, &mut task).await {
                Ok(Ok(report)) => report,
                _ => {
                    abort.abort();
                    task.abort();
                    None
                }
            };
            if let Some(report) = &report {
                tracing::info!(destination=%id,position=?report.position.map(kyubi_core::SeqId::get),"delivery stopped");
            }
            reports.push((id, report));
        }
        reports
    }
}

impl Drop for KokonoeTasks {
    fn drop(&mut self) {
        self.stop.cancel();
        for (_, task, abort) in &self.tasks {
            abort.abort();
            task.abort();
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod context_mapping_tests {
    use super::*;
    #[test]
    fn installed_delivery_rows_carry_the_resolved_pack_and_raw_fallback() {
        use kyubi_context::schema_pack::{Catalog, Engine, Selection};
        let dir = tempfile::tempdir().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::fs::copy(
            root.join("context/schema/common.toml"),
            dir.path().join("common.toml"),
        )
        .unwrap();
        std::fs::copy(
            root.join("testdata/context-010/company-schema.toml"),
            dir.path().join("company.toml"),
        )
        .unwrap();
        let limit = std::num::NonZeroUsize::new(1000000).unwrap();
        let context = Catalog::load(dir.path(), limit)
            .unwrap()
            .select(&Selection {
                packs: vec!["company".into()],
                ..Default::default()
            })
            .unwrap();
        let channel = SourceChannel {
            device: kyubi_core::DeviceId::new("d").unwrap(),
            adapter: "fixture".into(),
            address: kyubi_core::ChannelAddress::new("raw/+/#").unwrap(),
            encoding: kyubi_core::PayloadEncoding::Bytes,
        };
        let mut row = kyubi_context::RawMappingRow {
            device: "d".into(),
            address: channel.address.to_string(),
            status: "confirmed".into(),
            ..Default::default()
        };
        for (field, value) in [
            ("plant", "north"),
            ("building", "production"),
            ("line", "mixing"),
            ("cell", "reactor"),
            ("station", "temperature"),
        ] {
            row.set_cell(field, value.into());
        }
        let mapped =
            kyubi_context::context_mapping::check(&context, std::slice::from_ref(&channel), &[row])
                .unwrap();
        let rows = mapping_rows(std::slice::from_ref(&channel), &mapped, &context).unwrap();
        let projection: kyubi_context_contract::context::ResolvedContext =
            serde_json::from_str(&rows[0].fields["context"]).unwrap();
        assert_eq!(
            projection.topic,
            "north/production/mixing/reactor/temperature"
        );
        assert_eq!(
            projection.owner.as_deref(),
            Some("north/production/mixing/reactor")
        );
        let rows =
            mapping_rows(std::slice::from_ref(&channel), &[], &Engine::empty(limit)).unwrap();
        let projection: kyubi_context_contract::context::ResolvedContext =
            serde_json::from_str(&rows[0].fields["context"]).unwrap();
        assert_eq!(
            projection.path,
            kyubi_context_contract::context::Path::Raw(channel.address.to_string())
        );
    }
}
