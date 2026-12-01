//! Audited runtime selection and isolated source-worker handover.
use anyhow::{Result, anyhow, ensure};
use kyubi_adapter_contract::runtime_config::{ActivationOutcome, RuntimeConfigChange};
use kyubi_core::{ActorId, EdgeId, Hash32, Limit, Record, RecordRef, SeqId, SourceChannel};
use kyubi_wal::WalReader;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub(crate) struct AuditRequest {
    pub events: Vec<Record>,
    pub sealed: oneshot::Sender<RecordRef>,
}
/// Seal an internal runtime/source decision, with an acknowledgement from the sole writer.
pub(crate) async fn seal_record(
    sender: &mpsc::Sender<AuditRequest>,
    event: Record,
    stop: Option<&CancellationToken>,
) -> Result<RecordRef> {
    validate_record(&event)?;
    let (sealed, ack) = oneshot::channel();
    let request = AuditRequest {
        events: vec![event],
        sealed,
    };
    if let Some(stop) = stop {
        tokio::select! {biased;()=stop.cancelled()=>return Err(anyhow!("run is stopping")),sent=sender.send(request)=>sent.map_err(|_|anyhow!("raw writer stopped"))?}
    } else {
        sender
            .send(request)
            .await
            .map_err(|_| anyhow!("raw writer stopped"))?;
    }
    ack.await
        .map_err(|_| anyhow!("runtime audit was not sealed"))
}
pub(crate) fn validate_record(event: &Record) -> Result<()> {
    match event {
        Record::Unknown(_)
            if <RuntimeConfigChange as kyubi_core::RecordKind>::is(&event.kind()) =>
        {
            event
                .open::<RuntimeConfigChange>()
                .ok_or_else(|| anyhow!("runtime audit cannot be read"))??
                .validate()?
        }
        Record::SourceLifecycle(event) => event.validate()?,
        Record::Unknown(_)
            if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                &event.kind(),
            ) =>
        {
            let snapshot = event
                .open::<kyubi_context_contract::context_rows::Snapshot>()
                .ok_or_else(|| anyhow!("invalid runtime control record"))??;
            snapshot.validate().map_err(anyhow::Error::msg)?
        }
        _ => return Err(anyhow!("invalid runtime control record")),
    };
    Ok(())
}
/// Reuse the sole writer and its durable receipt for an atomic source batch.
pub(crate) async fn seal_source_batch(
    sender: &mpsc::Sender<AuditRequest>,
    events: Vec<Record>,
) -> Result<RecordRef> {
    validate_batch(&events)?;
    let (sealed, ack) = oneshot::channel();
    sender
        .send(AuditRequest { events, sealed })
        .await
        .map_err(|_| anyhow!("raw writer stopped"))?;
    ack.await
        .map_err(|_| anyhow!("source batch was not sealed"))
}
pub(crate) fn validate_batch(events: &[Record]) -> Result<()> {
    if let [event] = events
        && !matches!(event, Record::SourcePosition(_))
    {
        return validate_record(event);
    }
    let Some(Record::SourcePosition(position)) = events.last() else {
        return Err(anyhow!("source batch has no position"));
    };
    position.validate()?;
    anyhow::ensure!(
        !events[..events.len() - 1].is_empty(),
        "empty source position batch"
    );
    anyhow::ensure!(
        events[..events.len() - 1].iter().all(|r| matches!(
            r,
            Record::RawPayload(_) | Record::DataGap(_) | Record::SourceLifecycle(_)
        )),
        "invalid source batch record"
    );
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
/// What a running set-up was started from: the digests of its settings, configuration, collection and mapping.
pub struct Snapshot {
    /// The digest of the whole set-up.
    pub digest: Hash32,
    policy: Option<Hash32>,
    config: Hash32,
    collection: Option<Hash32>,
    pub bundle: Option<String>,
    imported: Option<RecordRef>,
}
fn hash(bytes: &[u8]) -> Hash32 {
    Hash32::from_bytes(Sha256::digest(bytes).into())
}
/// Reads a file of at most `maximum` bytes; none if it is missing.
pub fn read(path: &Path, maximum: usize) -> Result<Option<Vec<u8>>> {
    match std::fs::metadata(path) {
        Ok(meta) => {
            ensure!(
                meta.len() <= maximum as u64,
                "runtime input exceeds configured byte budget"
            );
            use std::io::Read as _;
            let mut bytes = Vec::new();
            std::fs::File::open(path)?
                .take(maximum as u64 + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() <= maximum,
                "runtime input grew beyond its byte budget"
            );
            Ok(Some(bytes))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn fingerprint(parts: &[Option<Vec<u8>>]) -> Hash32 {
    let mut h = Sha256::new();
    h.update(b"\x73elvedge-runtime-snapshot-v1\0");
    for part in parts {
        h.update([u8::from(part.is_some())]);
        let b = part.as_deref().unwrap_or_default();
        h.update((b.len() as u64).to_be_bytes());
        h.update(b);
    }
    Hash32::from_bytes(h.finalize().into())
}
/// Signed contract and wording files are atomically replaced. Directory metadata signals
/// a new snapshot; only the language selection of each contract affects publication here.
fn label_revision(config: &Path, limit: std::num::NonZeroUsize) -> Result<Option<Vec<u8>>> {
    let mut selected = std::collections::BTreeMap::new();
    for (folder, extension) in [
        (crate::output_contracts::folder(config), "json"),
        (
            crate::site_language::folder(&crate::state::dir(config)),
            "toml",
        ),
    ] {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|v| v.to_str()) != Some(extension) {
                continue;
            }
            let bytes = kyubi_fs::read_bounded(&path, limit)?;
            let digest = if extension == "json" {
                #[derive(serde::Deserialize)]
                struct Selection {
                    language: Option<String>,
                }
                let selection: Selection = serde_json::from_slice(&bytes)?;
                // A first signature activates the site's fallback even without an output tag.
                hash(&serde_json::to_vec(&selection.language)?)
            } else {
                hash(&bytes)
            };
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| anyhow!("invalid language input filename"))?;
            selected.insert(name.to_owned(), digest.as_bytes().to_vec());
        }
    }
    if selected.is_empty() {
        return Ok(None);
    }
    let policy = crate::site_language::LabelPolicy::for_config(config, limit)?;
    Ok(Some(serde_json::to_vec(&(
        "language-output-v1",
        selected,
        policy,
    ))?))
}

// Poll only small file metadata; hash/parse complete inputs when it changes.
// Normal imports publish immutable bundles under a new current name.
#[derive(PartialEq, Eq)]
struct Probe {
    policy: Option<Hash32>,
    bundle: Option<String>,
    files: Vec<Option<(u64, Option<std::time::SystemTime>)>>,
}
impl Probe {
    fn capture(config: &Path, store: &Path) -> Result<Self> {
        let held = crate::mapping_bundle::current(store)?;
        let bundle = crate::mapping_bundle::current_name(store)?;
        let collection = bundle
            .as_deref()
            .map(|name| crate::mapping_bundle::folder(store, name).join("collection.json"));
        let paths = [
            Some(config.to_path_buf()),
            Some(held.mapping),
            Some(held.rules),
            collection,
            Some(crate::mapping_bundle::marker_path(store)),
            Some(crate::context_links::path(store)),
            Some(crate::output_contracts::folder(config)),
            Some(crate::site_language::folder(&crate::state::dir(config))),
            Some(config.with_file_name("screens.toml")),
        ];
        let files = paths
            .into_iter()
            .map(|path| match path {
                None => Ok(None),
                Some(path) => match std::fs::metadata(path) {
                    Ok(m) => Ok(Some((m.len(), m.modified().ok()))),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(e) => Err(e.into()),
                },
            })
            .collect::<Result<Vec<_>>>()?;
        let policy = crate::settings::existing(config)?
            .map(|s| kyubi_config::runtime_digest(&s.policy))
            .transpose()?;
        Ok(Self {
            bundle,
            files,
            policy,
        })
    }
}
impl Snapshot {
    /// Captures the set-up as it is on disk now.
    pub fn capture(
        config: &Path,
        store: &Path,
        owners: &kyubi_core::KindOwners,
        logs: &crate::engine_ports::Logs,
    ) -> Result<Self> {
        ensure!(
            crate::mapping_bundle::read_marker(store)?.is_none(),
            "mapping import is still committing"
        );
        let settings = crate::settings::existing(config)?;
        let runtime = settings.as_ref().map_or_else(
            || crate::settings::bootstrap().runtime,
            |s| s.policy.runtime,
        );
        let maximum = runtime.runtime_input_max_bytes.get();
        let bytes = read(config, maximum)?.ok_or_else(|| anyhow!("configuration is missing"))?;
        let held = crate::mapping_bundle::current(store)?;
        let bundle = crate::mapping_bundle::current_name(store)?;
        let collection = bundle
            .as_deref()
            .map(|name| {
                read(
                    &crate::mapping_bundle::folder(store, name).join("collection.json"),
                    maximum,
                )
            })
            .transpose()?
            .flatten();
        let mapping = read(&held.mapping, maximum)?;
        if bundle.is_some() {
            ensure!(mapping.is_some(), "current bundle mapping is missing");
        }
        let policy = settings
            .map(|s| kyubi_config::runtime_digest(&s.policy))
            .transpose()?;
        let mut parts = vec![
            Some(bytes.clone()),
            mapping.clone(),
            read(&held.rules, maximum)?,
            collection.clone(),
            bundle.as_ref().map(|n| n.as_bytes().to_vec()),
            read(&crate::context_links::path(store), maximum)?,
        ];
        if let Some(policy) = policy {
            parts.push(Some(policy.as_bytes().to_vec()));
        }
        if let Some(labels) = label_revision(config, runtime.operations_max_bytes)? {
            parts.push(Some(labels));
        }
        let digest = fingerprint(&parts);
        let imported = import_ref(
            store,
            bundle.as_deref(),
            mapping.as_deref(),
            runtime.import_history_scan.get(),
            owners,
            logs,
        )?;
        Ok(Self {
            digest,
            policy,
            config: hash(&bytes),
            collection: collection.as_deref().map(hash),
            bundle,
            imported,
        })
    }
}
fn import_ref(
    store: &Path,
    bundle: Option<&str>,
    mapping: Option<&[u8]>,
    scan: u32,
    owners: &kyubi_core::KindOwners,
    logs: &crate::engine_ports::Logs,
) -> Result<Option<RecordRef>> {
    let Some(bundle) = bundle else {
        return Ok(None);
    };
    let directory = crate::mapping_history::dir_beside(store);
    if !directory.exists() {
        return Ok(None);
    }
    let reader = crate::log_view::open_on(&directory, Default::default(), owners, logs)?;
    let Some(head) = reader.durable_head()? else {
        return Ok(None);
    };
    let since = if head.id().get() > scan as u64 {
        Some(SeqId::new(head.id().get() - scan as u64)?)
    } else {
        None
    };
    let rows = reader.rows_since_blocking(since, Limit::new(scan)?)?;
    for row in rows.into_iter().rev() {
        if let Some(change) = row
            .open::<kyubi_context_contract::context_audit::MappingChange>()
            .transpose()?
            && let Some(provenance) = &change.provenance
            && provenance.bundle == bundle
        {
            let expected = crate::mapping_bundle::revision_digest(store, bundle)?
                .unwrap_or_else(|| crate::mapping_commit::digest_of(mapping.unwrap_or_default()));
            ensure!(
                provenance.digest == expected,
                "stored candidate differs from its sealed import"
            );
            return Ok(Some(RecordRef {
                log: reader.log().clone(),
                seq: row.id(),
            }));
        }
    }
    Err(anyhow!("candidate import provenance is unavailable"))
}
#[derive(Debug)]
struct StartupComponentPolicyChanged;
impl StartupComponentPolicyChanged {
    const REASON: &'static str = "startup component policy changed; restart the collector to activate the saved revision; active snapshot retained";
}
impl std::fmt::Display for StartupComponentPolicyChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(Self::REASON)
    }
}
impl std::error::Error for StartupComponentPolicyChanged {}
fn rejection_reason(error: &anyhow::Error) -> &'static str {
    if error.is::<StartupComponentPolicyChanged>() {
        StartupComponentPolicyChanged::REASON
    } else {
        "candidate validation failed or fixed runtime settings changed; active snapshot kept"
    }
}
pub(crate) fn readiness_cause(error: &anyhow::Error) -> &'static str {
    if error.is::<crate::run_sources::ReadinessTimeout>() {
        "replacement source readiness timed out"
    } else {
        "replacement failed readiness or candidate was superseded"
    }
}
struct Candidate {
    context: Option<kyubi_context_contract::context_rows::Snapshot>,
    /// When the context corrects the past (a group confirmation asked to fix it from an earlier
    /// time), the change's own time to fall back to if the correction cannot be applied.
    plain_at: Option<i64>,
    channels: crate::channels::Channels,
    definitions: Vec<kyubi_adapter_contract::adapter_capabilities::SourceDefinition>,
    publication: Option<crate::run_kokonoe::Pinned>,
}
fn fixed_config(config: &Path) -> Result<toml::Value> {
    let mut document: toml::Value = toml::from_str(&std::fs::read_to_string(config)?)?;
    let table = document
        .as_table_mut()
        .ok_or_else(|| anyhow!("invalid configuration"))?;
    table.remove("source");
    table.remove("runtime");
    table.remove("kokonoe");
    Ok(document)
}
fn affected_packages(
    old: &[kyubi_adapter_contract::adapter_capabilities::SourceDefinition],
    new: &[kyubi_adapter_contract::adapter_capabilities::SourceDefinition],
) -> Result<Vec<kyubi_core::DeviceId>> {
    let selected =
        |definition: &&kyubi_adapter_contract::adapter_capabilities::SourceDefinition| {
            definition.connection.enabled && !definition.connection.channels.is_empty()
        };
    let old: std::collections::BTreeMap<_, _> = old
        .iter()
        .filter(selected)
        .map(|definition| (&definition.connection.id, definition))
        .collect();
    let new: std::collections::BTreeMap<_, _> = new
        .iter()
        .filter(selected)
        .map(|definition| (&definition.connection.id, definition))
        .collect();
    old.keys()
        .chain(new.keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter(|id| old.get(id) != new.get(id))
        .map(|id| kyubi_core::DeviceId::new(id).map_err(anyhow::Error::from))
        .collect()
}
pub(crate) struct Watch {
    config: PathBuf,
    pub metrics: Arc<crate::ops_metrics::Metrics>,
    store: PathBuf,
    state: PathBuf,
    pub snapshot: Snapshot,
    pub edge: EdgeId,
    pub configured: Vec<SourceChannel>,
    active: crate::channels::Channels,
    definitions: Vec<kyubi_adapter_contract::adapter_capabilities::SourceDefinition>,
    fixed: toml::Value,
    restart_settings:
        std::collections::BTreeMap<String, kyubi_adapter_contract::connection_setup::SetupDraft>,
    pub readiness_timeout: Duration,
    publication: Option<crate::run_kokonoe::Pinned>,
    publishing: kyubi_adapter_contract::configuration::PublishingPolicy,
    credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    owners: kyubi_core::KindOwners,
    clock: crate::engine_ports::Clock,
    pub logs: crate::engine_ports::Logs,
    /// The program's one writer of the definitions log, where the labels coming into force
    /// with a change this watch takes are sealed.
    labels_log: Arc<crate::definitions_log::Writing>,
    /// The labels in force, followed once for the sealing here and every output's reading.
    labels: Arc<crate::labels_in_force::InForce>,
    /// The site dictionaries the sealing here built.
    words: Arc<crate::site_language::SiteWordsCache>,
    /// Whether a seal of the labels failed: each tick seals again until one succeeds.
    unsealed: Arc<crate::labels_in_force::Unsealed>,
}
impl Watch {
    pub fn observe_publication(&mut self) {
        self.publication = self.publication.take().map(|p| {
            p.with_policy(self.publishing)
                .observed(self.metrics.clone())
        });
    }
    /// Labels coming into force are sealed through the program's one writer of the
    /// definitions log.
    pub fn with_definitions(mut self, log: Arc<crate::definitions_log::Writing>) -> Self {
        self.labels_log = log;
        self
    }
    /// The labels in force, for the outputs this watch's start prepares.
    pub fn labels(&self) -> Arc<crate::labels_in_force::InForce> {
        self.labels.clone()
    }
    /// Seal the labels the site's outputs show that came into force with the workspace as it
    /// is now: at the start (the first load, a pack installed or upgraded while stopped) and at
    /// each change this watch sees (a site decision, a pack, a contract's language), whether
    /// its outputs run, wait or are held. One that cannot be sealed leaves the outputs that
    /// show it waiting, with why; reading goes on.
    pub fn seal_labels(&self) {
        self.label_sealing(true)();
    }
    /// Whether a seal of the labels failed and waits for the next tick.
    fn labels_unsealed(&self) -> bool {
        self.unsealed.waiting()
    }
    /// [`Watch::seal_labels`] as work of its own, for a blocking thread: when the workspace
    /// `changed`, or a seal before failed.
    fn label_sealing(&self, changed: bool) -> impl FnOnce() + Send + 'static {
        let (config, labels, log, words, clock, unsealed) = (
            self.config.clone(),
            self.labels.clone(),
            self.labels_log.clone(),
            self.words.clone(),
            self.clock.clone(),
            self.unsealed.clone(),
        );
        move || {
            unsealed.seal(changed, || {
                crate::workspace::load(&config).and_then(|channels| {
                    crate::labels_in_force::seal_site(
                        &labels,
                        &log,
                        &channels,
                        &config,
                        &words,
                        clock.now().get(),
                    )
                })
            });
        }
    }
    pub fn new(
        config: &Path,
        edge: EdgeId,
        configured: Vec<SourceChannel>,
        credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
        owners: kyubi_core::KindOwners,
        clock: crate::engine_ports::Clock,
        logs: crate::engine_ports::Logs,
    ) -> Result<Self> {
        let store = crate::state::store(config);
        let active = crate::workspace::load(config)?;
        let definitions = active
            .installed
            .definitions(crate::settings::effective(config)?.security)
            .map_err(anyhow::Error::msg)?;
        let publishing = crate::settings::existing(config)?
            .map_or_else(Default::default, |s| s.policy.publishing);
        let labels_log = Arc::new(crate::definitions_log::Writing::definitions(config));
        let labels = Arc::new(crate::labels_in_force::InForce::new(config));
        Ok(Self {
            credentials: credentials.clone(),
            owners: owners.clone(),
            publishing,
            config: config.into(),
            metrics: Arc::new(crate::ops_metrics::Metrics::new(clock.clone())),
            clock,
            state: crate::state::dir(config),
            snapshot: Snapshot::capture(config, &store, &owners, &logs)?,
            logs,
            store,
            edge: edge.clone(),
            configured,
            active,
            definitions,
            fixed: fixed_config(config)?,
            restart_settings: crate::workspace::restart_component_settings(config)?,
            readiness_timeout: Duration::from_millis(
                crate::settings::existing(config)?.map_or_else(
                    || {
                        crate::settings::bootstrap()
                            .runtime
                            .handover_timeout_ms
                            .get()
                    },
                    |s| s.policy.runtime.handover_timeout_ms.get(),
                ),
            ),
            publication: {
                let channels = crate::workspace::load(config)?;
                let configured: Vec<_> = crate::workspace::sources(&channels);
                channels
                    .kokonoe
                    .as_ref()
                    .map(|w| {
                        Ok::<_, anyhow::Error>(
                            crate::run_kokonoe::Pinned::capture(
                                w,
                                &channels,
                                &configured,
                                &edge,
                                config,
                                &owners,
                            )?
                            .with_credentials(credentials.clone())?
                            .with_policy(publishing)
                            .with_labels(labels.clone()),
                        )
                    })
                    .transpose()?
            },
            labels_log,
            labels,
            words: Arc::default(),
            unsealed: Arc::default(),
        })
    }
    fn prepare(&self, candidate: &Snapshot) -> Result<Candidate> {
        if crate::workspace::restart_component_settings(&self.config)? != self.restart_settings {
            return Err(StartupComponentPolicyChanged.into());
        }
        ensure!(
            candidate.policy == self.snapshot.policy,
            "runtime policy changed or is unavailable; restart is required and the active snapshot is retained"
        );
        let policy = crate::settings::existing(&self.config)?
            .map_or_else(crate::settings::bootstrap, |s| s.policy);
        let runtime = policy.runtime;
        ensure!(
            fixed_config(&self.config)? == self.fixed,
            "edge, state, standards or backfill settings require restart"
        );
        let channels = crate::workspace::load(&self.config)?;
        policy
            .fault_controls
            .validate_sources(&channels.installed)
            .map_err(anyhow::Error::msg)?;
        // Reading is checked as a whole, as at start; each output alone by its host, so one
        // that cannot start is held and never blocks this change.
        let reading = crate::output_checks::reading(&channels.installed);
        let launches = kyubi_config::installed_sources::resolve_all(
            &self.state,
            &reading,
            policy.packages,
            policy.packages.executable_bytes,
        )
        .map_err(anyhow::Error::msg)?;
        kyubi_integration::sources::validate(
            &reading,
            &launches
                .into_iter()
                .map(|launch| launch.package)
                .collect::<Vec<_>>(),
            policy.admission,
        )
        .map_err(anyhow::Error::msg)?;
        let definitions = channels
            .installed
            .definitions(policy.security)
            .map_err(anyhow::Error::msg)?;
        ensure!(
            channels
                .installed
                .connections
                .iter()
                .filter(|s| s.enabled && !s.channels.is_empty())
                .count()
                <= runtime.max_source_workers.get(),
            "configured sources exceed the runtime worker budget"
        );
        let configured: Vec<_> = crate::workspace::sources(&channels);
        let held = crate::mapping_bundle::current(&self.store)?;
        crate::log_view::mappings_at(&held.mapping, &channels, &configured)?;
        let publication = channels
            .kokonoe
            .as_ref()
            .map(|config| {
                crate::run_kokonoe::Pinned::capture(
                    config,
                    &channels,
                    &configured,
                    &self.edge,
                    &self.config,
                    &self.owners,
                )
            })
            .transpose()?
            .map(|p| {
                p.with_credentials(self.credentials.clone()).map(|p| {
                    p.with_policy(self.publishing)
                        .observed(self.metrics.clone())
                        .with_labels(self.labels.clone())
                })
            })
            .transpose()?;
        ensure!(
            Snapshot::capture(&self.config, &self.store, &self.owners, &self.logs)? == *candidate,
            "candidate changed during validation"
        );
        let (context, plain_at) = capture_context_with(self, candidate, &channels)?;
        Ok(Candidate {
            context,
            plain_at,
            channels,
            definitions,
            publication,
        })
    }
    async fn audit(
        &self,
        candidate: &Snapshot,
        outcome: ActivationOutcome,
        reason: &str,
        from: Option<Hash32>,
        sender: &mpsc::Sender<AuditRequest>,
        stop: &CancellationToken,
    ) -> Result<RecordRef> {
        let event = RuntimeConfigChange {
            by: ActorId::new("run")?,
            at: self.clock.now(),
            from,
            to: candidate.digest,
            bundle: candidate.bundle.clone(),
            imported: candidate.imported.clone(),
            outcome,
            reason: reason.into(),
        };
        event.validate()?;
        let reference = seal_record(sender, Record::of(&event)?, Some(stop)).await?;
        let state = serde_json::json!({"version":1,"at":event.at.get(),"activeDigest": if matches!(outcome,ActivationOutcome::Started|ActivationOutcome::Activated) {Some(candidate.digest.to_string())} else {from.map(|h|h.to_string())},"candidateDigest":candidate.digest.to_string(),"candidateBundle":candidate.bundle,"importRef":candidate.imported.as_ref().map(ToString::to_string),"outcome":format!("{outcome:?}"),"rawRecord":reference.to_string(),"reason":reason});
        if let Err(e) = crate::files::save(
            &self.state.join("runtime-status.json"),
            &(state.to_string() + "\n").into_bytes(),
        ) {
            tracing::warn!(
                "runtime status cache could not be written: {e:#}; the sealed raw audit remains authoritative"
            );
        }
        Ok(reference)
    }
}
// Capture the exact immutable approval bundle, not whichever pointer is current later.
#[cfg(test)]
fn capture_context(
    watch: &Watch,
    snapshot: &Snapshot,
    channels: &crate::channels::Channels,
) -> Result<Option<kyubi_context_contract::context_rows::Snapshot>> {
    Ok(capture_context_with(watch, snapshot, channels)?.0)
}

/// The time a group confirmation sealed just before the mapping change at `seq` asked to fix
/// the past from, if it did: its `NamesConfirmed` parts are the records right before the change.
fn corrected_from(reader: &WalReader, seq: SeqId) -> Result<Option<i64>> {
    // The record right before the change says how many parts to look back over.
    let before = |n: u64| -> Result<Option<SeqId>> {
        n.checked_sub(1)
            .filter(|n| *n > 0)
            .map(SeqId::new)
            .transpose()
            .map_err(Into::into)
    };
    let Some(last) = seq.get().checked_sub(1).filter(|n| *n > 0) else {
        return Ok(None);
    };
    let back = match reader
        .rows_since_blocking(before(last)?, Limit::new(1)?)?
        .first()
        .and_then(|row| {
            row.record()
                .open::<kyubi_context::names_confirmed::NamesConfirmed>()
        }) {
        Some(Ok(part)) => u64::from(part.parts),
        _ => return Ok(None),
    };
    let first = seq.get().saturating_sub(back).max(1);
    let since = first
        .checked_sub(1)
        .filter(|n| *n > 0)
        .map(SeqId::new)
        .transpose()?;
    let wanted = u32::try_from(seq.get() - first).unwrap_or(0);
    if wanted == 0 {
        return Ok(None);
    }
    let rows = reader.rows_since_blocking(since, Limit::new(wanted)?)?;
    let mut from = None;
    for row in rows.iter().rev().filter(|r| r.id().get() < seq.get()) {
        match row
            .record()
            .open::<kyubi_context::names_confirmed::NamesConfirmed>()
        {
            Some(Ok(part)) => from = from.or(part.fix_past_from),
            _ => break,
        }
    }
    Ok(from)
}

/// Transition `context` from `previous`; a correction that cannot be applied in order (a
/// meaning began after its time) falls back to the change's own time, said in the log.
fn transition_corrected(
    context: &mut kyubi_context_contract::context_rows::Snapshot,
    previous: Option<&kyubi_context_contract::context_rows::Snapshot>,
    plain_at: Option<i64>,
) -> std::result::Result<(), kyubi_context_contract::context_rows::ContextRowsError> {
    let untouched = context.clone();
    match (context.transition(previous), plain_at) {
        (Ok(()), _) => Ok(()),
        (Err(error), Some(at)) => {
            tracing::warn!(
                "the correction from {} cannot be applied ({error}); the names take effect from {at}",
                untouched.valid_from
            );
            *context = untouched;
            context.valid_from = at;
            context.transition(previous)
        }
        (Err(error), None) => Err(error),
    }
}

fn capture_context_with(
    watch: &Watch,
    snapshot: &Snapshot,
    channels: &crate::channels::Channels,
) -> Result<(
    Option<kyubi_context_contract::context_rows::Snapshot>,
    Option<i64>,
)> {
    let Some(reference) = &snapshot.imported else {
        return Ok((None, None));
    };
    let reader = crate::log_view::open_on(
        &crate::mapping_history::dir_beside(&watch.store),
        Default::default(),
        &watch.owners,
        &watch.logs,
    )?;
    ensure!(
        reader.log() == &reference.log,
        "context approval log changed"
    );
    let before = reference
        .seq
        .get()
        .checked_sub(1)
        .filter(|n| *n > 0)
        .map(SeqId::new)
        .transpose()?;
    let rows = reader.rows_since_blocking(before, Limit::new(1)?)?;
    let row = rows
        .first()
        .ok_or_else(|| anyhow!("context approval is unavailable"))?;
    ensure!(
        row.id() == reference.seq,
        "context approval was not retained"
    );
    let Some(change) = row
        .open::<kyubi_context_contract::context_audit::MappingChange>()
        .transpose()?
    else {
        return Err(anyhow!("context approval reference is not a mapping"));
    };
    let provenance = change
        .provenance
        .as_ref()
        .ok_or_else(|| anyhow!("context approval has no revision"))?;
    ensure!(
        Some(&provenance.bundle) == snapshot.bundle.as_ref(),
        "context approval bundle differs from selection"
    );
    let mapping = crate::mapping_bundle::mapping_path(&watch.store, &provenance.bundle);
    ensure!(mapping.is_file(), "approved context mapping is unavailable");
    let rows = crate::log_view::confirmed_rows(&mapping, channels)?;
    let configured = channels
        .mapping_catalog
        .clone()
        .unwrap_or_else(|| crate::workspace::sources(channels));
    // Fix the past too: the names this change confirmed take effect from the time asked.
    let corrected = corrected_from(&reader, reference.seq)?.filter(|from| *from < change.at.get());
    let maximum = crate::settings::existing(&watch.config)?.map_or_else(
        || crate::settings::bootstrap().runtime,
        |s| s.policy.runtime,
    );
    let links = crate::context_links::read(&watch.store, maximum.runtime_input_max_bytes.get())?;
    // A version per confirmed set: the same mapping with other links is another context.
    let version = if links.is_empty() {
        provenance.digest.to_string()
    } else {
        let digest = hash(&serde_json::to_vec(&links)?).to_string();
        format!(
            "{}+{}",
            provenance.digest,
            digest.get(..16).unwrap_or(&digest)
        )
    };
    let context = kyubi_context::context_mapping::snapshot_with_links(
        &channels.context,
        &configured,
        &rows,
        &links,
        version,
        corrected.unwrap_or(change.at.get()),
    )
    .map_err(anyhow::Error::msg)?;
    Ok((Some(context), corrected.map(|_| change.at.get())))
}
/// Where the last context record was sealed: a hint in the state folder, so a start reads that
/// one record instead of searching back through the log for it. The log stays the truth: the
/// hint is used only if the record it names is a context record of this log.
pub(crate) fn context_hint(config: &Path) -> PathBuf {
    crate::state::dir(config).join("context-sealed")
}
fn remember_context(hint: &Path, at: &RecordRef) {
    // A hint (the log is the truth): replaced atomically, not flushed (as before).
    let written = kyubi_fs::replace(hint, format!("{}\n{}\n", at.log, at.seq.get()).as_bytes());
    if let Err(error) = written {
        tracing::warn!("context position hint not kept; the next start searches the log: {error}");
    }
}
fn hinted_context(
    hint: &Path,
    raw: &WalReader,
    maximum: usize,
) -> Result<Option<kyubi_context_contract::context_rows::Snapshot>> {
    Ok(hinted_record(hint, raw, maximum)?
        .and_then(|r| r.open::<kyubi_context_contract::context_rows::Snapshot>())
        .transpose()?)
}
/// The record the hint names, when the hint is readable (at most `maximum` bytes) and names a
/// context record of this log; nothing otherwise (the log stays the truth).
pub(crate) fn hinted_record(
    hint: &Path,
    raw: &WalReader,
    maximum: usize,
) -> Result<Option<kyubi_core::Envelope>> {
    let Some(bytes) = read(hint, maximum)? else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes).unwrap_or_default();
    let mut lines = text.lines();
    let (Some(log), Some(seq)) = (
        lines.next(),
        lines.next().and_then(|n| n.parse::<u64>().ok()),
    ) else {
        return Ok(None);
    };
    if log != raw.log().to_string() || seq == 0 {
        return Ok(None);
    }
    let before = (seq > 1).then(|| SeqId::new(seq - 1)).transpose()?;
    let rows = raw.rows_since_blocking(before, Limit::new(1)?)?;
    Ok(rows.into_iter().next().filter(|r| {
        r.id().get() == seq
            && <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                &r.record().kind(),
            )
    }))
}
/// The context sealed last, which this start's context continues from. Looked up only when this
/// start has a context: without one nothing is compared or sealed, and the search back through
/// a log that holds no context would read all of it at every start. With a context, the hint
/// names the record; only without a usable hint (the first start after an upgrade, or a lost
/// state folder) is the log searched, each window (the `import_history_scan` setting) on the
/// blocking pool, one at a time, never on the async workers that run sources and delivery.
async fn previous_context(
    watch: &Watch,
    raw: &WalReader,
    active: Option<&kyubi_context_contract::context_rows::Snapshot>,
) -> Result<Option<kyubi_context_contract::context_rows::Snapshot>> {
    if active.is_none() {
        return Ok(None);
    }
    let policy = crate::settings::existing(&watch.config)?.map_or_else(
        || crate::settings::bootstrap().runtime,
        |s| s.policy.runtime,
    );
    let (hint, maximum) = (
        context_hint(&watch.config),
        policy.operations_max_bytes.get(),
    );
    let reader = raw.clone();
    if let Some(context) =
        tokio::task::spawn_blocking(move || hinted_context(&hint, &reader, maximum)).await??
    {
        return Ok(Some(context));
    }
    let Some(head) = raw.durable_head()? else {
        return Ok(None);
    };
    let mut through = head.id().get();
    let batch = policy.import_history_scan.get();
    loop {
        let before = through.saturating_sub(u64::from(batch));
        let since = (before > 0).then(|| SeqId::new(before)).transpose()?;
        let (window, limit) = (raw.clone(), Limit::new(batch)?);
        let rows =
            tokio::task::spawn_blocking(move || window.rows_since_blocking(since, limit)).await??;
        if let Some(context) = rows
            .into_iter()
            .rev()
            .filter(|r| r.id().get() <= through)
            .find_map(|r| r.open::<kyubi_context_contract::context_rows::Snapshot>())
            .transpose()?
        {
            return Ok(Some(context));
        }
        if before == 0 {
            return Ok(None);
        }
        through = before;
        tokio::task::yield_now().await;
    }
}
/// Whether the confirmed context must be sealed: a new approved set (another version), or the
/// same set whose model the last sealed record does not hold. An older Kyubi sealed confirmed
/// names it read as guesses as no model at all; a start seals the model those names make.
fn needs_seal(
    context: &kyubi_context_contract::context_rows::Snapshot,
    previous: Option<&kyubi_context_contract::context_rows::Snapshot>,
) -> bool {
    previous.is_none_or(|p| {
        p.version != context.version || p.schema != context.schema || p.things != context.things
    })
}
async fn seal_context(
    context: &Option<kyubi_context_contract::context_rows::Snapshot>,
    previous: &Option<kyubi_context_contract::context_rows::Snapshot>,
    sender: &mpsc::Sender<AuditRequest>,
    stop: &CancellationToken,
    hint: &Path,
) -> Result<()> {
    if let Some(context) = context
        && needs_seal(context, previous.as_ref())
    {
        let at = seal_record(sender, Record::of(&context.clone())?, Some(stop)).await?;
        remember_context(hint, &at);
    }
    Ok(())
}
pub(crate) struct Services {
    pub reader: WalReader,
    pub sender: mpsc::Sender<AuditRequest>,
    pub stop: CancellationToken,
    pub finish: CancellationToken,
    pub sources: crate::run_sources::Handle,
    pub factory: crate::run::SourceFactory,
}
/// Seal the labels on a blocking thread: when the workspace `changed`, or a seal before failed.
async fn seal_on_thread(watch: &Watch, changed: bool) {
    if tokio::task::spawn_blocking(watch.label_sealing(changed))
        .await
        .is_err()
    {
        tracing::warn!("labels coming into force could not be sealed: the sealing stopped");
    }
}
pub(crate) async fn serve(
    mut watch: Watch,
    mut kokonoe: Option<crate::run_kokonoe::KokonoeTasks>,
    services: Services,
) -> Result<()> {
    let Services {
        reader,
        sender,
        stop,
        finish,
        sources,
        factory,
    } = services;
    let mut last = watch.snapshot.digest;
    let mut unreadable = false;
    let mut previous_probe = None;
    let mut names_error = None;
    let result:Result<()>=async {
        let (mut active_context,plain_at)=capture_context_with(&watch,&watch.snapshot,&watch.active)?;
        let previous=previous_context(&watch,&reader,active_context.as_ref()).await?;
        if let Some(context)=&mut active_context {transition_corrected(context,previous.as_ref(),plain_at).map_err(anyhow::Error::msg)?;}
        watch.audit(&watch.snapshot,ActivationOutcome::Started,"startup snapshot selected",None,&sender,&stop).await?;
        seal_context(&active_context,&previous,&sender,&stop,&context_hint(&watch.config)).await?;
        let policy=crate::settings::existing(&watch.config)?.map_or_else(||crate::settings::bootstrap().runtime,|s|s.policy.runtime);
        let mut tick=tokio::time::interval(Duration::from_millis(policy.reload_interval_ms.get()));tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {biased;()=stop.cancelled()=>break,_=tick.tick()=>{}}
            match crate::names::poll(&watch.config,&watch.active,factory.browse.as_ref()).await {
                Ok(())=>names_error=None,
                Err(error)=>{let cause=format!("{error:#}");if names_error.as_ref()!=Some(&cause){tracing::warn!("Names file not imported; previous proposals retained: {cause}");names_error=Some(cause);}}
            }
            let Ok(lock)=crate::files::lock_destination(&watch.store) else{continue};
            let probe=Probe::capture(&watch.config,&watch.store).ok();
            // A seal of the labels that failed is sealed again each tick, changed or not.
            let retry=watch.labels_unsealed();
            if probe.as_ref().is_some_and(|probe|previous_probe.as_ref()==Some(probe)) {if retry {seal_on_thread(&watch,false).await;}continue;}
            previous_probe=probe;
            let snapshot=match Snapshot::capture(&watch.config,&watch.store,&watch.owners,&watch.logs) {
                Ok(candidate)=>{unreadable=false;candidate},
                Err(_)=>{previous_probe=None;drop(lock);
                    if !unreadable {let mut unknown=watch.snapshot.clone();unknown.digest=Hash32::from_bytes([0;32]);unknown.imported=None;
                        watch.audit(&unknown,ActivationOutcome::Rejected,"candidate unreadable; active snapshot kept",Some(watch.snapshot.digest),&sender,&stop).await?;unreadable=true;}
                    continue;
                }
            };
            if snapshot.digest==last {if retry {seal_on_thread(&watch,false).await;}continue;}last=snapshot.digest;
            seal_on_thread(&watch,true).await;
            let candidate=watch.prepare(&snapshot);drop(lock);
            let mut candidate=match candidate {
                Ok(candidate)=>candidate,
                Err(error)=>{watch.audit(&snapshot,ActivationOutcome::Rejected,rejection_reason(&error),Some(watch.snapshot.digest),&sender,&stop).await?;continue;}
            };
            let plain_at=candidate.plain_at;
            if let Some(context)=&mut candidate.context && transition_corrected(context,active_context.as_ref(),plain_at).is_err() {
                watch.audit(&snapshot,ActivationOutcome::Rejected,"context revision cannot replace the active meaning; active snapshot kept",Some(watch.snapshot.digest),&sender,&stop).await?;continue;
            }
            // Construct/check transports before disturbing an active face. Position files are
            // opened again after the drain, using the frozen mapping and current checkpoints.
            if candidate.publication.as_ref().map(|p|p.build()).transpose().is_err() {
                watch.audit(&snapshot,ActivationOutcome::Rejected,"publication validation failed; active snapshot kept",Some(watch.snapshot.digest),&sender,&stop).await?;continue;
            }
            let changed=affected_packages(&watch.definitions,&candidate.definitions)?;
            let replacement_workers=factory.build_packages(candidate.definitions.iter()
                .filter(|definition|changed.iter().any(|id|id.as_str()==definition.connection.id)).cloned().collect(),snapshot.digest)?;
            let wanted:Vec<_>=replacement_workers.iter().map(|worker|worker.id.clone()).collect();
            let rollback_workers=factory.build_packages(watch.definitions.iter()
                .filter(|definition|changed.iter().any(|id|id.as_str()==definition.connection.id)).cloned().collect(),watch.snapshot.digest)?;
            let rollback_ids:Vec<_>=rollback_workers.iter().map(|worker|worker.id.clone()).collect();
            let reason=format!("runtime handover prepared; {} devices affected, readiness {}ms",changed.len(),watch.readiness_timeout.as_millis());
            watch.audit(&snapshot,ActivationOutcome::Prepared,&reason,Some(watch.snapshot.digest),&sender,&stop).await?;
            if let Some(previous)=kokonoe.take() {previous.finish().await;}
            if stop.is_cancelled() {break;}
            let replacement_faces=match candidate.publication.as_ref().map(|p|p.build()).transpose() {
                Ok(prepared)=>prepared,
                Err(_)=> {
                    watch.audit(&snapshot,ActivationOutcome::Rejected,"publication setup failed before source replacement; active source snapshot kept",Some(watch.snapshot.digest),&sender,&stop).await?;
                    kokonoe=match watch.publication.as_ref().map(|p|p.build()).transpose() {Ok(old)=>old.map(|p|crate::run_kokonoe::KokonoeTasks::spawn(p,&reader)),Err(_)=>{tracing::error!("publication could not be restored; raw collection continues");None}};
                    continue;
                }
            };
            sources.stop_devices(changed.clone()).await?;
            if stop.is_cancelled() {break;}
            sources.start(replacement_workers).await?;
            let mut ready=sources.ready(&wanted,watch.readiness_timeout).await;
            // Imports may complete during native warm-up. Recheck under the same CAS
            // lock before selecting this candidate; obsolete revisions roll back.
            let selection_lock=if ready.is_ok() {
                match crate::files::lock_destination(&watch.store) {
                    Ok(lock) if Snapshot::capture(&watch.config,&watch.store,&watch.owners,&watch.logs).is_ok_and(|now|now==snapshot)=>Some(lock),
                    _=>{ready=Err(anyhow!("candidate superseded during handover"));None}
                }
            } else {None};
            if stop.is_cancelled() {break;}
            if let Err(error) = ready {
                sources.stop_devices(wanted).await?;
                let failure=format!("{}; restoring previous workers",readiness_cause(&error));
                watch.audit(&snapshot,ActivationOutcome::Failed,&failure,Some(watch.snapshot.digest),&sender,&stop).await?;
                sources.start(rollback_workers).await?;
                let restored=sources.ready(&rollback_ids,watch.readiness_timeout).await.is_ok();
                if stop.is_cancelled() {break;}
                let reason=if restored {"previous worker configuration restored and ready"} else {"previous worker configuration selected; readiness remains degraded"};
                let reason=format!("{}; {reason}",readiness_cause(&error));
                watch.audit(&snapshot,ActivationOutcome::Restored,&reason,Some(watch.snapshot.digest),&sender,&stop).await?;
                kokonoe=match watch.publication.as_ref().map(|p|p.build()).transpose() {Ok(old)=>old.map(|p|crate::run_kokonoe::KokonoeTasks::spawn(p,&reader)),Err(_)=>{tracing::error!("rollback publication unavailable; raw collection continues");None}};
                continue;
            }
            // Seal after readiness; the writer drains the already-enqueued first readings.
            let reference=watch.audit(&snapshot,ActivationOutcome::Activated,"workers ready; runtime selected; broker acknowledgement is separate",Some(watch.snapshot.digest),&sender,&stop).await?;
            seal_context(&candidate.context,&active_context,&sender,&stop,&context_hint(&watch.config)).await?;
            active_context=candidate.context;
            kokonoe=replacement_faces.map(|p|crate::run_kokonoe::KokonoeTasks::spawn(p,&reader));
            watch.configured=crate::workspace::sources(&candidate.channels);
            watch.active=candidate.channels;watch.definitions=candidate.definitions;watch.publication=candidate.publication;watch.snapshot=snapshot;
            drop(selection_lock);
            tracing::info!(raw_record=%reference,affected_devices=changed.len(),"runtime handover activated");
        }
        Ok(())
    }.await;
    if result.is_err() && !stop.is_cancelled() {
        stop.cancel();
    }
    finish.cancelled().await;
    if let Some(kokonoe) = kokonoe {
        kokonoe.finish().await;
    }
    result.or_else(|e| {
        if stop.is_cancelled() && e.to_string() == "run is stopping" {
            Ok(())
        } else {
            Err(e)
        }
    })
}

#[cfg(test)]
use crate::schema_fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_context::mapping_rules::RawMappingRow;
    use kyubi_core::{LogId, LogReplay, LogStore};
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    #[test]
    fn a_start_seals_the_model_the_last_record_lacks_under_the_same_version() {
        let model = kyubi_context_contract::testing::snapshot("v1", 1000, "temperature");
        assert!(!model.things.is_empty());
        // Sealed by an older Kyubi: the same approved set, but no model in it.
        let mut empty = model.clone();
        empty.things.clear();
        empty.current.clear();
        assert!(needs_seal(&model, Some(&empty)));
        // Already sealed as it is: not again on every start.
        assert!(!needs_seal(&model, Some(&model)));
        // A new approved set, and the first.
        let next = kyubi_context_contract::testing::snapshot("v2", 2000, "temperature");
        assert!(needs_seal(&next, Some(&model)));
        assert!(needs_seal(&model, None));
    }
    #[test]
    fn package_handover_compares_owned_runtime_and_source_snapshots_only() {
        use kyubi_adapter_contract::{
            adapter_source::{WireChannel, WireProtocol},
            connection_setup::SetupDraft,
            installed_sources::{InstalledConnection, InstalledSources, RuntimeProfile},
        };
        let runtime = |id: &str| RuntimeProfile {
            id: id.into(),
            executable: std::env::current_exe().unwrap().to_str().unwrap().into(),
            sha256: "11".repeat(32),
            arguments: vec!["{artifact}".into()],
        };
        let connection = |id: &str, runtime: &str| InstalledConnection {
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            id: id.into(),
            adapter: "independent-package".into(),
            version: "1.0.0".into(),
            digest: "22".repeat(32),
            runtime: Some(runtime.into()),
            enabled: true,
            settings: SetupDraft {
                adapter: "independent-package".into(),
                values: std::collections::BTreeMap::new(),
            },
            channels: vec![WireChannel {
                protocol: WireProtocol {
                    namespace: "fixture".into(),
                },
                address: "exact-address".into(),
                encoding: "u64be".into(),
                settings: Default::default(),
            }],
            policy: kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS)
                .unwrap(),
        };
        let mut catalogue = InstalledSources {
            runtimes: vec![runtime("runtime-a"), runtime("runtime-b")],
            connections: vec![
                connection("source-a", "runtime-a"),
                connection("source-b", "runtime-b"),
            ],
            submitted: String::new(),
        };
        let security = crate::settings::bootstrap().security;
        let original = catalogue.definitions(security).unwrap();
        catalogue.runtimes[0]
            .arguments
            .push("reviewed-argument".into());
        let changed = catalogue.definitions(security).unwrap();
        assert_eq!(
            affected_packages(&original, &changed).unwrap(),
            vec![kyubi_core::DeviceId::new("source-a").unwrap()]
        );
        assert_eq!(
            original[0].runtime_profile.as_ref().unwrap().arguments,
            vec!["{artifact}"]
        );
        catalogue.connections[1].enabled = false;
        let changed = catalogue.definitions(security).unwrap();
        assert_eq!(
            affected_packages(&original, &changed).unwrap(),
            vec![
                kyubi_core::DeviceId::new("source-a").unwrap(),
                kyubi_core::DeviceId::new("source-b").unwrap()
            ]
        );
        catalogue.runtimes.remove(0);
        assert!(
            catalogue.definitions(security).is_err(),
            "Missing captured runtime must never become a native-entry fallback"
        );
    }

    #[test]
    fn activation_diagnostic_names_the_owned_restart_condition_without_echoing_parser_input() {
        let restart = anyhow::Error::new(StartupComponentPolicyChanged);
        assert!(rejection_reason(&restart).contains("restart the collector"));
        let untrusted = anyhow::anyhow!("PRIVATE_SUBMITTED_CONFIGURATION");
        assert!(!rejection_reason(&untrusted).contains("PRIVATE_SUBMITTED_CONFIGURATION"));
    }
    #[test]
    fn unavailable_source_runtime_rejects_activation_and_keeps_active_snapshot() {
        let (dir, watch) = fixture();
        mapping(&watch, "level");
        let previous = watch.snapshot.clone();
        let mut collection = crate::workspace::capture(&watch.config, &watch.store).unwrap();
        collection.version = 2;
        collection.replace_package_sources(
            kyubi_adapter_contract::installed_sources::InstalledSources {
                runtimes: vec![kyubi_adapter_contract::installed_sources::RuntimeProfile {
                    id: "fixture-runtime".into(),
                    executable: dir.path().join("runtime").to_str().unwrap().into(),
                    sha256: "11".repeat(32),
                    arguments: vec!["{artifact}".into()],
                }],
                ..Default::default()
            },
        );
        let planned = crate::workspace::connection_change(
            &watch.config,
            &watch.store,
            collection,
            None,
            "fixture".into(),
        )
        .unwrap();
        let digest = planned.digest.clone();
        crate::workspace::commit_connection_change(
            &watch.config,
            planned,
            &digest,
            Some("fixture-engineer"),
        )
        .unwrap();
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        let failure = watch.prepare(&candidate).err().unwrap();
        assert!(!failure.is::<StartupComponentPolicyChanged>());
        assert_eq!(watch.snapshot, previous);
        assert!(watch.active.installed.runtimes.is_empty());
    }
    #[test]
    fn restart_bound_component_policy_refuses_activation_and_preserves_the_old_snapshot() {
        use kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner as _;
        let (_dir, watch) = fixture();
        let old_snapshot = watch.snapshot.clone();
        let old_settings = watch.restart_settings.clone();
        let original = std::fs::read_to_string(&watch.config).unwrap();
        let owner = kyubi_ingest_json::server_settings::JsonIngressSettingsOwner;
        let mut draft = owner.read(&original).unwrap();
        draft.values.insert("header_max_bytes".into(), "256".into());
        std::fs::write(&watch.config, owner.overlay(&original, &draft).unwrap()).unwrap();
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        assert!(
            watch
                .prepare(&candidate)
                .err()
                .unwrap()
                .to_string()
                .contains("startup component policy changed")
        );
        assert_eq!(watch.snapshot, old_snapshot);
        assert_eq!(watch.restart_settings, old_settings);
        let restarted = Watch::new(
            &watch.config,
            watch.edge.clone(),
            watch.configured.clone(),
            watch.credentials.clone(),
            Default::default(),
            crate::engine_ports::system_clock(),
            crate::engine_ports::disk(),
        )
        .unwrap();
        assert_eq!(
            restarted.restart_settings[kyubi_ingest_json::server_settings::OWNER_ID].values["header_max_bytes"],
            "256"
        );
    }
    #[test]
    fn desired_runtime_policy_requires_restart_but_ui_edits_do_not_change_active_identity() {
        for supervision in [false, true] {
            use kyubi_adapter_contract::configuration::ConfigurationRepository;
            let (_dir, old) = fixture();
            crate::settings::load(&old.config).unwrap();
            let watch = Watch::new(
                &old.config,
                old.edge.clone(),
                old.configured.clone(),
                old.credentials.clone(),
                Default::default(),
                crate::engine_ports::system_clock(),
                crate::engine_ports::disk(),
            )
            .unwrap();
            let before = watch.snapshot.clone();
            let mut db = kyubi_config::Database::open(
                &crate::settings::path(&watch.config),
                crate::settings::bootstrap(),
                crate::log_view::now(),
            )
            .unwrap();
            let current = db.snapshot().unwrap();
            let mut policy = current.policy;
            policy.ui.freshness_ms = std::num::NonZeroU64::new(700).unwrap();
            let ui = db
                .update(
                    current.revision,
                    policy,
                    ActorId::new("test").unwrap(),
                    crate::log_view::now(),
                )
                .unwrap();
            assert_eq!(
                Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap(),
                before
            );
            if supervision {
                policy.supervision.control_queue = std::num::NonZeroUsize::new(2).unwrap();
            } else {
                policy.runtime.live_queue = std::num::NonZeroUsize::new(17).unwrap();
            }
            db.update(
                ui.revision,
                policy,
                ActorId::new("test").unwrap(),
                crate::log_view::now(),
            )
            .unwrap();
            let candidate =
                Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
            assert_ne!(candidate.digest, before.digest);
            assert!(
                watch
                    .prepare(&candidate)
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("restart")
            );
            assert_eq!(watch.snapshot, before);
        }
    }

    fn fixture() -> (tempfile::TempDir, Watch) {
        use kyubi_adapter_contract::adapter::PackageRepository;
        use kyubi_adapter_contract::{
            adapter_source::{WireChannel, WireProtocol},
            installed_sources::{InstalledConnection, SourcePolicy},
        };
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        let state = dir.path().join("state");
        std::fs::create_dir(&state).unwrap();
        let package = dir.path().join("package");
        std::fs::create_dir(&package).unwrap();
        let artifact = b"Inert reload-validation fixture; never executed";
        std::fs::write(package.join("fixture.bin"), artifact).unwrap();
        let manifest = serde_json::json!({
            "format_version": 1, "id":"reload-fixture", "version":"1.0.0",
            "publisher":"Disposable reload fixture", "contract":"source-v3",
            "protocols":["fixture"], "platforms":[format!("{}-{}",std::env::consts::OS,std::env::consts::ARCH)],
            "resources":"signals", "capabilities":["read"],
            "performance":serde_json::from_str::<serde_json::Value>(include_str!("../../../testdata/source-rating.json")).unwrap(),
            "setup":{"device_identity":[{"field":"endpoint","kind":"network_host"}],"id":"reload-fixture","label":"Inert fixture","description":"No process is started by revision validation","fields":[{"id":"endpoint","label":"Endpoint","help":"Inert validation target","required":true,"max_bytes":128,"kind":{"type":"text"}}],"actions":[]},
            "entry":{"kind":"native","artifact":"fixture.bin","arguments":[]},
            "files":[{"path":"fixture.bin","sha256":hash(artifact).to_string(),"bytes":artifact.len()}]
        });
        let manifest: kyubi_adapter_contract::adapter::AdapterManifest =
            serde_json::from_value(manifest).unwrap();
        std::fs::write(
            package.join("adapter.toml"),
            toml::to_string(&manifest).unwrap(),
        )
        .unwrap();
        let mut repository = kyubi_config::packages::DirectoryPackages::in_state(
            &state,
            crate::settings::bootstrap().packages,
        )
        .unwrap();
        let reviewed = repository.review(package.to_str().unwrap()).unwrap();
        let installed = repository
            .install(package.to_str().unwrap(), &reviewed.review)
            .unwrap();
        let connection = InstalledConnection {
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            id: "plc".into(),
            adapter: installed.manifest.id.clone(),
            version: installed.manifest.version.clone(),
            digest: installed.digest,
            runtime: None,
            enabled: true,
            settings: kyubi_adapter_contract::connection_setup::SetupDraft {
                adapter: installed.manifest.setup.id,
                values: [("endpoint".into(), "fixture://reload".into())]
                    .into_iter()
                    .collect(),
            },
            channels: vec![WireChannel {
                protocol: WireProtocol {
                    namespace: "fixture".into(),
                },
                address: "sensor-a".into(),
                encoding: "f64be".into(),
                settings: Default::default(),
            }],
            policy: kyubi_config::input::parse_toml::<SourcePolicy>(
                kyubi_config::installed_sources::DEFAULTS,
            )
            .unwrap(),
        };
        let text = format!(
            r#"[edge]
id="test-edge"
state_dir={:?}
log_dir={:?}
"#,
            state,
            state.join("raw")
        );
        let mut document: toml::Value = toml::from_str(&crate::context_fixture::with_schema(
            &text,
            &["isa95"],
            &[("enterprise", "gis"), ("site", "pbg")],
        ))
        .unwrap();
        document.as_table_mut().unwrap().insert(
            "source".into(),
            toml::Value::try_from(vec![connection]).unwrap(),
        );
        std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
        let channels = crate::workspace::load(&config).unwrap();
        let configured = crate::workspace::sources(&channels);
        let watch = Watch::new(
            &config,
            EdgeId::new("test-edge").unwrap(),
            configured,
            Arc::new(crate::credential_tests::provider()),
            Default::default(),
            crate::engine_ports::system_clock(),
            crate::engine_ports::disk(),
        )
        .unwrap();
        (dir, watch)
    }
    fn mapping(watch: &Watch, signal: &str) {
        let rows = vec![
            RawMappingRow {
                row: 2,
                device: "plc".into(),
                address: "sensor-a".into(),
                equipment: "tk-201".into(),
                signal: signal.into(),
                status: "confirmed".into(),
                ..Default::default()
            }
            .with_cells([
                ("site", "pbg".into()),
                ("area", "mixing".into()),
                ("unit", "u200".into()),
            ]),
        ];
        let bytes = kyubi_mapping_csv::write_mapping(&schema_fixture::schema(), &rows).unwrap();
        crate::mapping_bundle::store(&watch.store, &bytes, None).unwrap();
    }
    #[test]
    fn polling_probe_changes_for_bundle_switch_and_file_edits() {
        let (_dir, watch) = fixture();
        let initial = Probe::capture(&watch.config, &watch.store).unwrap();
        assert!(initial == Probe::capture(&watch.config, &watch.store).unwrap());
        mapping(&watch, "level");
        let imported = Probe::capture(&watch.config, &watch.store).unwrap();
        assert!(initial != imported);
        let held = crate::mapping_bundle::current(&watch.store).unwrap();
        let mut bytes = std::fs::read(&held.mapping).unwrap();
        bytes.push(b' ');
        std::fs::write(held.mapping, bytes).unwrap();
        assert!(imported != Probe::capture(&watch.config, &watch.store).unwrap());
    }
    #[test]
    fn mapping_is_live_but_fixed_edge_changes_are_rejected_without_mutating_active() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        assert_ne!(candidate.digest, watch.snapshot.digest);
        assert!(watch.prepare(&candidate).is_ok());
        let before = watch.snapshot.clone();
        let text = std::fs::read_to_string(&watch.config)
            .unwrap()
            .replace("site = \"pbg\"", "site = \"other\"");
        std::fs::write(&watch.config, text).unwrap();
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        assert!(watch.prepare(&candidate).is_err());
        assert_eq!(watch.snapshot, before);
    }
    #[test]
    fn invalid_mapping_and_uncommitted_import_never_replace_active() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let held = crate::mapping_bundle::current(&watch.store).unwrap();
        std::fs::write(held.mapping, b"not,a,mapping\n").unwrap();
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        assert!(watch.prepare(&candidate).is_err());
        crate::mapping_bundle::write_marker(&watch.store, b"pending").unwrap();
        assert!(
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).is_err()
        );
    }
    #[test]
    fn a_valid_looking_mutated_bundle_cannot_borrow_its_original_import_approval() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let held = crate::mapping_bundle::current(&watch.store).unwrap();
        let bytes = std::fs::read(&held.mapping).unwrap();
        let change = kyubi_context_contract::context_audit::MappingChange {
            by: ActorId::new("engineer").unwrap(),
            at: crate::log_view::now(),
            file: "review.csv".into(),
            added: 1,
            changed: 0,
            removed: 0,
            approved: Default::default(),
            provenance: Some(kyubi_context_contract::context_audit::Provenance {
                transaction: "fixture".into(),
                bundle: "0001".into(),
                digest: crate::mapping_commit::digest_of(&bytes),
            }),
        };
        crate::mapping_history::append(
            &crate::mapping_history::dir_beside(&watch.store),
            &watch.edge,
            change,
        )
        .unwrap();
        assert!(
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs)
                .unwrap()
                .imported
                .is_some()
        );
        let changed = String::from_utf8(bytes)
            .unwrap()
            .replace("level", "other-level");
        std::fs::write(held.mapping, changed).unwrap();
        assert!(
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).is_err()
        );
    }
    #[test]
    fn collection_revision_is_validated_without_mutating_active() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let held = crate::mapping_bundle::current(&watch.store).unwrap();
        let bytes = std::fs::read(held.mapping).unwrap();
        let mut collection = crate::workspace::capture(&watch.config, &watch.store).unwrap();
        collection.version = 2;
        collection.installed = Some(crate::workspace::load(&watch.config).unwrap().installed);
        let name = crate::mapping_bundle::stage_revision(
            &watch.store,
            &bytes,
            None,
            Some(&serde_json::to_vec(&collection).unwrap()),
        )
        .unwrap();
        crate::mapping_bundle::switch(&watch.store, &name).unwrap();
        crate::mapping_history::append(
            &crate::mapping_history::dir_beside(&watch.store),
            &watch.edge,
            kyubi_context_contract::context_audit::MappingChange {
                by: ActorId::new("engineer").unwrap(),
                at: crate::log_view::now(),
                file: "workspace.csv".into(),
                added: 1,
                changed: 0,
                removed: 0,
                approved: Default::default(),
                provenance: Some(kyubi_context_contract::context_audit::Provenance {
                    transaction: "collection-fixture".into(),
                    bundle: name.clone(),
                    digest: crate::mapping_bundle::revision_digest(&watch.store, &name)
                        .unwrap()
                        .unwrap(),
                }),
            },
        )
        .unwrap();
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        assert_ne!(watch.snapshot.digest, candidate.digest);
        assert!(watch.prepare(&candidate).is_ok());
    }
    /// Stage `installed` as the next collection revision, as an engineer's change does.
    fn revise(
        watch: &Watch,
        installed: kyubi_adapter_contract::installed_sources::InstalledSources,
        transaction: &str,
    ) {
        let held = crate::mapping_bundle::current(&watch.store).unwrap();
        let bytes = std::fs::read(held.mapping).unwrap();
        let mut collection = crate::workspace::capture(&watch.config, &watch.store).unwrap();
        collection.version = 2;
        // Each connection keeps its retained catalogue: what it selects, for a new one.
        for connection in &installed.connections {
            collection
                .source_catalog
                .entry(connection.id.clone())
                .or_insert_with(|| connection.channels.clone());
        }
        collection.installed = Some(installed);
        let name = crate::mapping_bundle::stage_revision(
            &watch.store,
            &bytes,
            None,
            Some(&serde_json::to_vec(&collection).unwrap()),
        )
        .unwrap();
        crate::mapping_bundle::switch(&watch.store, &name).unwrap();
        crate::mapping_history::append(
            &crate::mapping_history::dir_beside(&watch.store),
            &watch.edge,
            kyubi_context_contract::context_audit::MappingChange {
                by: ActorId::new("engineer").unwrap(),
                at: crate::log_view::now(),
                file: "workspace.csv".into(),
                added: 1,
                changed: 0,
                removed: 0,
                approved: Default::default(),
                provenance: Some(kyubi_context_contract::context_audit::Provenance {
                    transaction: transaction.into(),
                    bundle: name.clone(),
                    digest: crate::mapping_bundle::revision_digest(&watch.store, &name)
                        .unwrap()
                        .unwrap(),
                }),
            },
        )
        .unwrap();
    }
    /// One output that cannot start (its package is not installed) never blocks a later live
    /// change: a source edited and a source added beside it apply; the output is held by its
    /// own host.
    #[test]
    fn a_held_output_never_blocks_a_live_change_to_the_sources() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let mut installed = crate::workspace::load(&watch.config).unwrap().installed;
        let source = installed.connections[0].clone();
        let mut output = source.clone();
        output.resource = kyubi_adapter_contract::adapter::ResourceKind::Sink;
        output.id = "lake".into();
        output.adapter = "not-installed-output".into();
        output.channels.clear();
        installed.connections.push(output);
        revise(&watch, installed.clone(), "held-output");
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        watch
            .prepare(&candidate)
            .expect("a held output does not refuse the revision it is in");
        // A source edited, and another added, beside the held output.
        installed.connections[0]
            .settings
            .values
            .insert("endpoint".into(), "fixture://reload-edited".into());
        let mut added = source;
        added.id = "plc-2".into();
        installed.connections.push(added);
        revise(&watch, installed, "edited-source");
        let candidate =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        let prepared = watch
            .prepare(&candidate)
            .expect("the sources' change applies while the output is held");
        assert!(
            prepared
                .channels
                .installed
                .connections
                .iter()
                .any(|c| c.id == "plc-2")
        );
    }
    #[tokio::test]
    async fn readiness_timeout_is_sealed_and_retained_in_the_status_cache() {
        let (dir, watch) = fixture();
        let state = watch.state.clone();
        let stop = CancellationToken::new();
        let (sources, _supervisor) = crate::run_sources::channel(
            stop.clone(),
            crate::settings::bootstrap(),
            crate::engine_ports::system_clock(),
        )
        .unwrap();
        let error = sources
            .ready(
                &[kyubi_core::DeviceId::new("silent-source").unwrap()],
                Duration::from_millis(1),
            )
            .await
            .unwrap_err();
        let reason = format!(
            "{}; previous worker configuration restored and ready",
            readiness_cause(&error)
        );
        let expected = reason.clone();
        let (tx, mut rx) = mpsc::channel::<AuditRequest>(1);
        let cfg = WalConfig::builder(
            dir.path().join("timeout-wal"),
            LogId::raw(watch.edge.clone()),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let task = tokio::spawn(async move {
            watch
                .audit(
                    &watch.snapshot,
                    ActivationOutcome::Restored,
                    &reason,
                    Some(watch.snapshot.digest),
                    &tx,
                    &stop,
                )
                .await
                .unwrap()
        });
        let request = rx.recv().await.unwrap();
        let sealed = writer.append(request.events.clone()).await.unwrap();
        request
            .sealed
            .send(RecordRef {
                log: writer.log().clone(),
                seq: sealed[0].id(),
            })
            .unwrap();
        task.await.unwrap();
        writer.close().await.unwrap();
        let reader =
            crate::log_view::open(&dir.path().join("timeout-wal"), &Default::default()).unwrap();
        let rows = reader
            .rows_since_blocking(None, Limit::new(1).unwrap())
            .unwrap();
        let Some(Ok(event)) = rows[0].open::<RuntimeConfigChange>() else {
            panic!("missing runtime audit")
        };
        assert_eq!(event.reason, expected);
        assert!(kyubi_core::verify(reader.log(), rows).unwrap().is_some());
        let status: serde_json::Value =
            serde_json::from_slice(&std::fs::read(state.join("runtime-status.json")).unwrap())
                .unwrap();
        assert_eq!(status["reason"], expected);
        assert_eq!(status["outcome"], "Restored");
    }
    #[tokio::test]
    async fn activation_waits_for_durable_ack_and_names_the_actual_raw_boundary() {
        let (dir, watch) = fixture();
        let (tx, mut rx) = mpsc::channel::<AuditRequest>(1);
        let cfg = WalConfig::builder(
            dir.path().join("wal"),
            LogId::raw(watch.edge.clone()),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let snapshot = watch.snapshot.clone();
        let task = tokio::spawn(async move {
            watch
                .audit(
                    &snapshot,
                    ActivationOutcome::Started,
                    "test startup",
                    None,
                    &tx,
                    &stop,
                )
                .await
                .unwrap()
        });
        let request = rx.recv().await.unwrap();
        cancel.cancel();
        assert!(!task.is_finished());
        let envelopes = writer.append(request.events.clone()).await.unwrap();
        let reference = RecordRef {
            log: writer.log().clone(),
            seq: envelopes[0].id(),
        };
        request.sealed.send(reference.clone()).unwrap();
        assert_eq!(task.await.unwrap(), reference);
        writer.close().await.unwrap();
        let reader = crate::log_view::open(&dir.path().join("wal"), &Default::default()).unwrap();
        let rows = reader
            .rows_since_blocking(None, Limit::new(10).unwrap())
            .unwrap();
        assert_eq!(rows[0].record(), &request.events[0]);
        assert!(kyubi_core::verify(reader.log(), rows).unwrap().is_some());
    }
    #[test]
    fn signed_output_language_and_wording_changes_refresh_publication() {
        let (_dir, watch) = fixture();
        let capture = || {
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs)
                .unwrap()
                .digest
        };
        let directory = crate::output_contracts::folder(&watch.config);
        std::fs::create_dir_all(&directory).unwrap();
        let contract = directory.join("export.json");
        let initial = capture();
        kyubi_fs::save(&contract, br#"{"version":1,"language":"pt"}"#).unwrap();
        let selected = capture();
        assert_ne!(initial, selected);
        kyubi_fs::save(&contract, br#"{"version":2,"language":"pt"}"#).unwrap();
        assert_eq!(selected, capture());
        kyubi_fs::save(&contract, br#"{"version":3,"language":"de"}"#).unwrap();
        let changed = capture();
        assert_ne!(selected, changed);
        let decisions = crate::site_language::folder(&crate::state::dir(&watch.config));
        std::fs::create_dir_all(&decisions).unwrap();
        kyubi_fs::save(&decisions.join("fixture.toml"), b"decisions = []").unwrap();
        assert_ne!(changed, capture());
    }

    #[test]
    fn context_uses_the_sealed_approval_time_and_exact_immutable_mapping_bundle() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let bundle = crate::mapping_bundle::current_name(&watch.store)
            .unwrap()
            .unwrap();
        let file = crate::mapping_bundle::mapping_path(&watch.store, &bundle);
        let bytes = std::fs::read(&file).unwrap();
        let digest = crate::mapping_commit::digest_of(&bytes);
        crate::mapping_history::append(
            &crate::mapping_history::dir_beside(&watch.store),
            &watch.edge,
            kyubi_context_contract::context_audit::MappingChange {
                by: ActorId::new("engineer").unwrap(),
                at: kyubi_core::TimestampMs::new(1000),
                file: "review.csv".into(),
                added: 1,
                changed: 0,
                removed: 0,
                approved: Default::default(),
                provenance: Some(kyubi_context_contract::context_audit::Provenance {
                    transaction: "context".into(),
                    bundle,
                    digest: digest.clone(),
                }),
            },
        )
        .unwrap();
        let snapshot =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        let candidate = watch.prepare(&snapshot).unwrap();
        let context = candidate.context.unwrap();
        assert_eq!(context.version, digest);
        assert_eq!(context.valid_from, 1000);
        let points: Vec<_> = context
            .things
            .iter()
            .filter(|t| t.entity == "point")
            .collect();
        assert_eq!(points.len(), 1);
        assert!(points[0].fields["measure"].is_none());
        // A relation a person confirmed is another context: the set-up reads as changed, and
        // the context it seals has a version of its own.
        crate::context_links::write(
            &watch.store,
            &[kyubi_context::context_mapping::ConfirmedLink {
                relation: "feeds".into(),
                from: vec![("equipment".into(), "a".into())],
                to: vec![("equipment".into(), "b".into())],
            }],
        )
        .unwrap();
        let linked =
            Snapshot::capture(&watch.config, &watch.store, &watch.owners, &watch.logs).unwrap();
        assert_ne!(linked.digest, snapshot.digest, "a links change reloads");
        let relinked = capture_context(&watch, &linked, &watch.active)
            .unwrap()
            .unwrap();
        assert!(relinked.version.starts_with(&format!("{digest}+")));
        crate::context_links::write(&watch.store, &[]).unwrap();
        mapping(&watch, "pressure");
        let repeated = capture_context(&watch, &snapshot, &watch.active)
            .unwrap()
            .unwrap();
        assert_eq!(
            repeated, context,
            "A newer current pointer cannot change an already approved context set"
        );
    }
    #[test]
    fn a_group_confirmation_that_fixes_the_past_dates_its_meanings_from_then() {
        let (_dir, watch) = fixture();
        mapping(&watch, "level");
        let bundle = crate::mapping_bundle::current_name(&watch.store)
            .unwrap()
            .unwrap();
        let file = crate::mapping_bundle::mapping_path(&watch.store, &bundle);
        let digest = crate::mapping_commit::digest_of(&std::fs::read(&file).unwrap());
        let history = crate::mapping_history::dir_beside(&watch.store);
        // The confirmation's parts, then its change: fixed from 400, confirmed at 1000.
        let parts = kyubi_context::names_confirmed::NamesConfirmed::parts(
            "engineer",
            1000,
            "Sure",
            &"ab".repeat(32),
            &[("plc-1".to_owned(), "D:100".to_owned())],
            Some(400),
            kyubi_context::names_confirmed::PartLimits {
                tags_per_part: 2048,
                max_parts: 64,
                text_bytes: 1024,
            },
        );
        crate::mapping_history::append_records(
            &history,
            &watch.edge,
            parts.iter().map(|p| Record::of(p).unwrap()).collect(),
        )
        .unwrap();
        crate::mapping_history::append(
            &history,
            &watch.edge,
            kyubi_context_contract::context_audit::MappingChange {
                by: ActorId::new("engineer").unwrap(),
                at: kyubi_core::TimestampMs::new(1000),
                file: "kyubi-web.csv".into(),
                added: 1,
                changed: 0,
                removed: 0,
                approved: Default::default(),
                provenance: Some(kyubi_context_contract::context_audit::Provenance {
                    transaction: "context".into(),
                    bundle,
                    digest,
                }),
            },
        )
        .unwrap();
        let owners: kyubi_core::KindOwners = Arc::new(kyubi_context::owners());
        let snapshot =
            Snapshot::capture(&watch.config, &watch.store, &owners, &watch.logs).unwrap();
        let candidate = watch.prepare(&snapshot).unwrap();
        assert_eq!(
            candidate.context.unwrap().valid_from,
            400,
            "from the time asked"
        );
        assert_eq!(candidate.plain_at, Some(1000));
    }

    #[test]
    fn a_correction_that_would_reorder_a_meaning_takes_effect_from_the_change_instead() {
        let mut before = kyubi_context_contract::testing::snapshot("approved", 600, "temperature");
        before.transition(None).unwrap();
        // Corrected from 400, but the meaning it replaces began at 600: not applied in order.
        let mut corrected = kyubi_context_contract::testing::snapshot("next", 400, "pressure");
        assert!(corrected.clone().transition(Some(&before)).is_err());
        transition_corrected(&mut corrected, Some(&before), Some(1000)).unwrap();
        assert_eq!(corrected.valid_from, 1000);
        assert!(corrected.closed.iter().all(|r| r.valid_to == Some(1000)));
        // No fallback without a correction: refused as before.
        let mut plain = kyubi_context_contract::testing::snapshot("next", 400, "pressure");
        assert!(transition_corrected(&mut plain, Some(&before), None).is_err());
    }

    #[tokio::test]
    async fn context_uses_the_same_durable_receipt_and_replay_does_not_seal_a_second_transition() {
        let (dir, watch) = fixture();
        let cfg = WalConfig::builder(
            dir.path().join("context-wal"),
            LogId::raw(watch.edge.clone()),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let reader = writer.reader();
        let (tx, mut rx) = mpsc::channel::<AuditRequest>(1);
        let stop = CancellationToken::new();
        let mut context =
            kyubi_context_contract::testing::snapshot("approved", 1000, "temperature");
        context.transition(None).unwrap();
        let wanted = context.clone();
        let sender = tx.clone();
        let child_stop = stop.clone();
        let hint_config = watch.config.clone();
        let task = tokio::spawn(async move {
            seal_context(
                &Some(context),
                &None,
                &sender,
                &child_stop,
                &context_hint(&hint_config),
            )
            .await
        });
        let request = rx.recv().await.unwrap();
        assert!(!task.is_finished());
        validate_batch(&request.events).unwrap();
        let sealed = writer.append(request.events).await.unwrap();
        request
            .sealed
            .send(RecordRef {
                log: writer.log().clone(),
                seq: sealed[0].id(),
            })
            .unwrap();
        task.await.unwrap().unwrap();
        writer.close().await.unwrap();
        assert_eq!(
            previous_context(&watch, &reader, Some(&wanted))
                .await
                .unwrap(),
            Some(wanted.clone())
        );
        seal_context(
            &Some(wanted.clone()),
            &Some(wanted),
            &tx,
            &stop,
            &context_hint(&watch.config),
        )
        .await
        .unwrap();
        assert!(rx.try_recv().is_err());
    }

    /// The position hint names one record; it is used only when that record is a context
    /// record of this very log, and anything else (another log, a record that is not there, an
    /// unreadable file) falls back to searching the log.
    #[tokio::test]
    async fn the_context_hint_is_trusted_only_for_a_context_record_of_this_log() {
        let (dir, watch) = fixture();
        let cfg = WalConfig::builder(
            dir.path().join("context-wal"),
            LogId::raw(watch.edge.clone()),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let reader = writer.reader();
        let mut context =
            kyubi_context_contract::testing::snapshot("approved", 1000, "temperature");
        context.transition(None).unwrap();
        let sealed = writer
            .append(vec![Record::of(&context.clone()).unwrap()])
            .await
            .unwrap();
        writer.close().await.unwrap();
        let hint = context_hint(&watch.config);
        std::fs::create_dir_all(hint.parent().unwrap()).unwrap();
        let at = RecordRef {
            log: reader.log().clone(),
            seq: sealed[0].id(),
        };
        remember_context(&hint, &at);
        assert_eq!(
            hinted_context(&hint, &reader, 4096).unwrap(),
            Some(context.clone())
        );
        // Will send reads the same record to show the context tables it writes.
        assert_eq!(
            hinted_record(&hint, &reader, 4096).unwrap().map(|e| e.id()),
            Some(sealed[0].id())
        );
        let other = RecordRef {
            log: LogId::raw(EdgeId::new("another-edge").unwrap()),
            seq: sealed[0].id(),
        };
        remember_context(&hint, &other);
        assert_eq!(hinted_context(&hint, &reader, 4096).unwrap(), None);
        remember_context(
            &hint,
            &RecordRef {
                log: reader.log().clone(),
                seq: SeqId::new(7).unwrap(),
            },
        );
        assert_eq!(hinted_context(&hint, &reader, 4096).unwrap(), None);
        std::fs::write(&hint, b"\xff not a position").unwrap();
        assert_eq!(hinted_context(&hint, &reader, 4096).unwrap(), None);
        // Without a usable hint the search still finds it.
        assert_eq!(
            previous_context(&watch, &reader, Some(&context))
                .await
                .unwrap(),
            Some(context)
        );
    }

    /// A start with no context reads none of the log looking for an earlier one (it used to
    /// read the whole log at every start when no context was ever sealed). The log here cannot
    /// be read at all, so any search fails the call; with a context the search still runs.
    #[tokio::test]
    async fn a_start_without_a_context_reads_none_of_the_log_for_an_earlier_one() {
        let (dir, watch) = fixture();
        let folder = dir.path().join("context-wal");
        let cfg = WalConfig::builder(
            &folder,
            LogId::raw(watch.edge.clone()),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let reader = writer.reader();
        let mut readings =
            kyubi_context_contract::testing::snapshot("approved", 1000, "temperature");
        readings.transition(None).unwrap();
        writer
            .append(vec![Record::of(&readings.clone()).unwrap()])
            .await
            .unwrap();
        writer.close().await.unwrap();
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "seg") {
                std::fs::write(&path, b"").unwrap();
            }
        }
        assert_eq!(previous_context(&watch, &reader, None).await.unwrap(), None);
        assert!(
            previous_context(&watch, &reader, Some(&readings))
                .await
                .is_err()
        );
    }
}
