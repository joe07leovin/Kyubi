//! CLI presentation/composition over shared source planning and existing workspace commits.
use anyhow::{Context as _, Result, ensure};
use kyubi_adapter_contract::{
    adapter::{EntryPoint, PackageRepository},
    installed_sources::{InstalledConnection, RuntimeProfile, SourceCandidate, SourcePolicy},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write as _,
    path::Path,
    sync::Arc,
    time::Duration,
};

/// The guard a settings change runs under: a retained connection draft must already be applied.
pub use crate::commands::workspace_ui::retained_connection_guard;

/// The current candidate as `connections export` writes it.
pub fn exported(config: &Path) -> Result<SourceCandidate> {
    let channels = kyubi_collector::workspace::load(config)?;
    Ok(SourceCandidate {
        version: 1,
        expected: kyubi_collector::workspace::collection_head(
            config,
            &kyubi_collector::state::store(config),
        )?,
        runtimes: channels.installed.runtimes,
        connections: channels.installed.connections,
    })
}
fn write_new(file: &Path, document: &SourceCandidate) -> Result<()> {
    let text = toml::to_string_pretty(document)?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .context("Choose a new candidate file in an existing directory")?;
    kyubi_fs::owner_only(file)?;
    output.write_all(text.as_bytes())?;
    output.sync_all()?;
    kyubi_fs::sync_dir(
        file.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    println!(
        "Candidate saved. Edit its declared settings and channels, then use connections review. Nothing activated."
    );
    Ok(())
}
fn read(config: &Path, file: &Path) -> Result<(SourceCandidate, String)> {
    let policy = kyubi_collector::settings::effective(config)?;
    let bytes = kyubi_config::input::read_bounded(file, policy.runtime.runtime_input_max_bytes)
        .context("Cannot read source candidate within the input budget")?;
    let text = String::from_utf8(bytes).context("Source candidate must be UTF-8")?;
    let candidate = kyubi_config::input::parse_toml(&text).map_err(anyhow::Error::new)?;
    Ok((candidate, text))
}
fn review(
    config: &Path,
    file: &Path,
    credentials: &dyn kyubi_credentials::CredentialProvider,
) -> Result<(
    kyubi_integration::sources::Review,
    Vec<kyubi_config::installed_sources::Launch>,
    String,
)> {
    let (candidate, text) = read(config, file)?;
    review_candidate(config, candidate, text, credentials, None)
}

/// Review a candidate already in hand: the same checks as `connections review`. Reading and
/// the outputs the candidate adds or changes are checked as a whole, and `also` (the
/// connection a person tests); an unchanged output that cannot start is held by its host and
/// never refuses the candidate. The launches are those of the checked connections.
pub fn review_candidate(
    config: &Path,
    candidate: SourceCandidate,
    text: String,
    credentials: &dyn kyubi_credentials::CredentialProvider,
    also: Option<&str>,
) -> Result<(
    kyubi_integration::sources::Review,
    Vec<kyubi_config::installed_sources::Launch>,
    String,
)> {
    let policy = kyubi_collector::settings::effective(config)?;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    let packages = repository.installed().map_err(anyhow::Error::msg)?;
    let head = kyubi_collector::workspace::collection_head(
        config,
        &kyubi_collector::state::store(config),
    )?;
    let current = kyubi_collector::workspace::load(config).ok();
    let checked = |desired: &kyubi_adapter_contract::installed_sources::InstalledSources| {
        kyubi_collector::output_checks::admitted(
            desired,
            current.as_ref().map(|c| &c.installed),
            also,
        )
    };
    let review = kyubi_integration::sources::review(
        &candidate,
        &text,
        &head,
        &packages,
        policy.admission,
        &checked,
    )
    .map_err(anyhow::Error::msg)?;
    let part = checked(&review.desired);
    part.validate_readiness(policy.runtime.handover_timeout_ms)
        .map_err(anyhow::Error::msg)?;
    let launches = kyubi_config::installed_sources::resolve_all(
        &kyubi_collector::state::dir(config),
        &part,
        policy.packages,
        policy.packages.executable_bytes,
    )
    .map_err(anyhow::Error::msg)?;
    for launch in &launches {
        for requirement in &launch.package.manifest.credentials {
            if let Some(reference) = launch
                .connection
                .settings
                .values
                .get(&requirement.field)
                .filter(|value| !value.is_empty())
            {
                credentials.validate(reference)?;
            }
        }
    }
    Ok((review, launches, text))
}
fn show(
    review: &kyubi_integration::sources::Review,
    launches: &[kyubi_config::installed_sources::Launch],
) {
    println!(
        "Desired installed connections: {}",
        review.desired.connections.len()
    );
    for profile in &review.desired.runtimes {
        println!(
            "Runtime {}: {}\n  SHA-256: {}\n  Fixed invocation arguments:",
            profile.id, profile.executable, profile.sha256
        );
        for argument in &profile.arguments {
            println!("    {argument}");
        }
    }
    for source in &review.desired.connections {
        if let Some(launch) = launches.iter().find(|l| l.connection.id == source.id) {
            for field in &launch.package.manifest.setup.fields {
                if !matches!(
                    field.kind,
                    kyubi_adapter_contract::connection_setup::SetupValueKind::Reference
                ) {
                    println!(
                        "  {}: {}",
                        field.label,
                        source
                            .settings
                            .values
                            .get(&field.id)
                            .map(String::as_str)
                            .unwrap_or("not configured")
                    );
                }
            }
            for credential in &launch.package.manifest.credentials {
                println!(
                    "Credential field {}: {} Â· {:?} Â· at most {} value bytes (value hidden)",
                    credential.field,
                    source
                        .settings
                        .values
                        .get(&credential.field)
                        .map(String::as_str)
                        .unwrap_or("not configured"),
                    credential.purpose,
                    credential.value_max_bytes
                );
            }
        }
        if source.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink {
            println!(
                "Destination {}: {} / {} | requested: {} | package SHA-256: {}",
                source.id, source.adapter, source.version, source.enabled, source.digest
            );
            if let Some(policy) = launches
                .iter()
                .find(|launch| launch.connection.id == source.id)
                .and_then(|launch| launch.package.manifest.sink.as_ref())
                .map(|sink| &sink.policy)
            {
                println!(
                    "  Batch: {} sealed records | in flight: {} | confirmation: {} ms | retry: {} ms | idle maintenance: {} ms",
                    policy.batch_records,
                    policy.in_flight,
                    policy.ack_timeout_ms,
                    policy.retry_ms,
                    policy.idle_ms
                );
                println!(
                    "  Frame bytes: request {}, response {} | JSON depth {}",
                    policy.request_bytes, policy.response_bytes, policy.json_depth
                );
            }
            continue;
        }
        println!(
            "Source {}: {} / {} Â· {} selected Â· collection {} Â· poll {} ms",
            source.id,
            source.adapter,
            source.version,
            source.channels.len(),
            if source.enabled {
                "requested"
            } else {
                "disabled"
            },
            source.policy.interval_ms
        );
        println!(
            "  Package SHA-256: {}\n  Runtime: {}",
            source.digest,
            source.runtime.as_deref().unwrap_or("native executable")
        );
        let p = &source.policy;
        println!(
            "  Reconnect delay: {} ms; request deadline: {} ms; close deadline: {} ms",
            p.reconnect_ms, p.request_timeout_ms, p.close_timeout_ms
        );
        println!(
            "  Frame bytes: request {}, response {}; pipe buffer {} bytes",
            p.request_bytes, p.response_bytes, p.io_buffer_bytes
        );
        println!(
            "  Limits: {} channels, {} samples/read, {} bytes/value, {} cursor bytes, {} JSON levels",
            p.channels, p.values, p.payload_bytes, p.cursor_bytes, p.json_depth
        );
        for channel in &source.channels {
            println!(
                "  Selected: {} Â· {} Â· {}",
                channel.protocol.namespace, channel.address, channel.encoding
            );
        }
    }
    println!(
        "Review digest: {}\nStored desired revisions and observed activation are separate. The collector validates changed sources before activation; inspect activation and fresh readings. No writes.",
        review.digest
    );
}

/// The command asks only for live-read and discovery capabilities; composition
/// supplies both from the same immutable factory with independent sessions.
pub struct ProbeServices {
    /// Reads a sample.
    pub source: Arc<dyn kyubi_adapter_contract::adapter_capabilities::SourceFactory>,
    /// Lists what the source offers.
    pub browse: Arc<dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory>,
    /// Checks the package's declared settings.
    pub setup: Arc<dyn kyubi_adapter_contract::adapter_capabilities::SetupFactory>,
}

/// Add one inactive connection on an installed package to `candidate`, with the package's
/// declared defaults: the same step as `connections template`. Nothing is started.
pub fn add_connection(
    config: &Path,
    candidate: &mut SourceCandidate,
    adapter: &String,
    version: &String,
    id: &String,
    program: Option<&std::path::PathBuf>,
) -> Result<()> {
    let policy = kyubi_collector::settings::effective(config)?;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    let package = repository
        .installed()
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|p| &p.manifest.id == adapter && &p.manifest.version == version)
        .context("Install the selected adapter/version first")?;
    ensure!(
        candidate.connections.iter().all(|c| &c.id != id),
        "Connection already exists; export and edit its current candidate instead"
    );
    let runtime = if let EntryPoint::Runtime { runtime, .. } = &package.manifest.entry {
        if !candidate.runtimes.iter().any(|p| &p.id == runtime) {
            let program = program.as_ref().context(
                "Provide --program with an absolute runtime executable for the new profile",
            )?;
            let executable = std::path::absolute(program)?;
            let sha256 = kyubi_config::installed_sources::fingerprint(
                &executable,
                policy.packages.executable_bytes,
            )
            .map_err(anyhow::Error::msg)?;
            candidate.runtimes.push(RuntimeProfile {
                id: runtime.clone(),
                executable: executable
                    .to_str()
                    .context("Runtime path must be UTF-8")?
                    .into(),
                sha256,
                arguments: vec!["{artifact}".into()],
            });
        }
        Some(runtime.clone())
    } else {
        None
    };
    let mut source_policy: SourcePolicy =
        kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS)
            .map_err(anyhow::Error::new)?;
    if let Some(interval) = package.manifest.outage_heartbeat_ms {
        source_policy.outage_heartbeat_ms = interval;
    }
    candidate.connections.push(InstalledConnection {
        resource: package.manifest.resources,
        id: id.clone(),
        adapter: adapter.clone(),
        version: version.clone(),
        digest: package.digest,
        runtime,
        enabled: true,
        settings: kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: adapter.clone(),
            values: package
                .manifest
                .setup
                .fields
                .iter()
                .map(|f| (f.id.clone(), f.default.clone().unwrap_or_default()))
                .collect::<BTreeMap<_, _>>(),
        },
        channels: Vec::new(),
        policy: source_policy,
    });
    Ok(())
}

/// Recheck exact bytes, runtime and packages, test readiness, review again and store the
/// desired configuration: `connections apply`. With `confirm`, the first review must match it.
#[allow(clippy::too_many_arguments)]
pub fn apply_candidate(
    config: &Path,
    candidate: SourceCandidate,
    text: String,
    confirm: Option<&String>,
    trust_runtime: bool,
    credentials: &dyn kyubi_credentials::CredentialProvider,
    owners: &kyubi_core::KindOwners,
    on_found: &mut (
             dyn FnMut(&kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel) -> bool
                 + Send
         ),
    build: impl FnOnce(
        &Path,
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Result<ProbeServices>,
    by: Option<&str>,
) -> Result<String> {
    let store = kyubi_collector::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    {
        let _lock = kyubi_collector::files::lock_destination(&store)?;
        kyubi_collector::mapping_commit::reconcile(&store, &mut std::io::stderr())?;
    }
    let (approved, launches, text) =
        review_candidate(config, candidate.clone(), text, credentials, None)?;
    if let Some(confirm) = confirm {
        ensure!(
            &approved.digest == confirm,
            "Candidate/configuration/runtime changed; review again"
        );
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(probe(
            config,
            launches,
            trust_runtime,
            ProbeContext {
                credentials,
                owners,
                preview: None,
            },
            None,
            on_found,
            build,
        ))?;
    let (final_review, _, final_text) =
        review_candidate(config, candidate, text.clone(), credentials, None)?;
    ensure!(
        final_review.digest == approved.digest && final_text == text,
        "Candidate, package or runtime changed during testing; review again"
    );
    let mut collection = kyubi_collector::workspace::capture(config, &store)?;
    collection.version = 2;
    collection.replace_package_sources(final_review.desired);
    let planned=kyubi_collector::workspace::connection_change(config,&store,collection,Some(text),"Source desired revision stored. A running collector audits validation and affected-source handover; inspect activation and fresh readings separately. No device writes.".into())?;
    ensure!(
        planned.collection_base == approved.expected,
        "Workspace changed during testing; review again"
    );
    let digest = planned.digest.clone();
    kyubi_collector::workspace::commit_connection_change(config, planned, &digest, by)
}

/// The command line's view of a found channel: one line each, never a stop.
pub(crate) fn print_found(
    named: &kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel,
) -> bool {
    let name = if named.name.is_empty() {
        &named.channel.address
    } else {
        &named.name
    };
    println!(
        "{} | {} | {} | {}",
        named.channel.protocol.namespace, named.channel.address, named.channel.encoding, name
    );
    true
}

/// Page one independent capability session and always attempt its close.
/// Both active-source browsing and candidate discovery use this same path.
pub(crate) async fn discover(
    factory: &dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory,
    definition: &kyubi_adapter_contract::adapter_capabilities::SourceDefinition,
    mut cursor: Option<String>,
    found: &mut (
             dyn FnMut(&kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel) -> bool
                 + Send
         ),
) -> Result<()> {
    let mut browse = factory.browse(definition).await?;
    let discovered = async {
        loop {
            let page = browse.page(cursor).await?;
            let mut more = true;
            for (_, named) in page.channels {
                more &= found(&named);
            }
            for issue in page.issues {
                eprintln!("Discovery omitted {}: {}", issue.resource, issue.reason);
            }
            match page.next {
                // The caller's bound reached: stop paging, an incomplete snapshot as declared.
                Some(_) if !more => break,
                Some(next) => cursor = Some(next),
                None => {
                    if !page.complete { println!("Discovery stopped at declared source limits; this is an incomplete snapshot."); }
                    break;
                }
            }
        }
        Ok::<_, anyhow::Error>(())
    }.await;
    let closed = browse.close().await;
    discovered?;
    closed?;
    Ok(())
}

/// What a probe is given from its process: the one credential provider and the record-kind
/// owners the program built.
#[derive(Clone, Copy)]
pub struct ProbeContext<'a> {
    /// The process's credential provider.
    pub credentials: &'a dyn kyubi_credentials::CredentialProvider,
    /// The owners of record kinds the core does not open.
    pub owners: &'a kyubi_core::KindOwners,
    /// Where a test keeps the newest readings it saw, for a preview; none keeps nothing.
    pub preview: Option<&'a Preview>,
}

/// One reading a connection test saw, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The channel's address.
    pub address: String,
    /// The value as text (a number, a flag, text, or a short hex).
    pub value: String,
    /// The reading's own time, else when it arrived (Unix ms).
    pub at_ms: i64,
}

/// The newest readings a test saw, at most `keep`.
#[derive(Debug)]
pub struct Preview {
    keep: usize,
    seen: std::sync::Mutex<std::collections::VecDeque<Seen>>,
}

impl Preview {
    /// Keep at most `keep` readings, the newest.
    pub fn new(keep: usize) -> Self {
        Self {
            keep,
            seen: std::sync::Mutex::new(std::collections::VecDeque::with_capacity(keep)),
        }
    }
    fn see(&self, reading: &kyubi_core::RawReading) {
        let Ok(mut seen) = self.seen.lock() else {
            return;
        };
        if self.keep == 0 {
            return;
        }
        if seen.len() == self.keep {
            seen.pop_front();
        }
        seen.push_back(Seen {
            address: reading.channel.address.to_string(),
            value: kyubi_collector::log_view::payload_preview_with_policy(
                reading.channel.encoding,
                reading.payload.as_bytes(),
                kyubi_adapter_contract::configuration::InspectionPolicy::default(),
            ),
            at_ms: reading.t_origin.unwrap_or(reading.t_wall).get(),
        });
    }
    /// The readings kept, newest first.
    pub fn newest(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .map(|s| s.iter().rev().cloned().collect())
            .unwrap_or_default()
    }
}

impl std::fmt::Debug for ProbeContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProbeContext").finish_non_exhaustive()
    }
}

/// Test a connection: read a sample, never write (`connections test`).
pub async fn probe(
    config: &Path,
    launches: Vec<kyubi_config::installed_sources::Launch>,
    trust: bool,
    context: ProbeContext<'_>,
    discovery: Option<(&str, Option<String>)>,
    on_found: &mut (
             dyn FnMut(&kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel) -> bool
                 + Send
         ),
    build: impl FnOnce(
        &Path,
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Result<ProbeServices>,
) -> Result<()> {
    let ProbeContext {
        credentials,
        owners,
        preview,
    } = context;
    use kyubi_adapter_contract::{
        adapter_capabilities::{SourceContext, SourceDefinition},
        operations::LinkState,
    };
    use kyubi_core::SourceEvent;
    let policy = kyubi_collector::settings::effective(config)?;
    let edge = kyubi_collector::channels::Channels::load(config)?.edge_id(None)?;
    let services = build(config, edge.clone(), policy)?;
    ensure!(
        trust
            || launches
                .iter()
                .all(|launch| launch.connection.runtime.is_none()),
        "Review runtime executable/invocation, then explicitly use --trust-runtime for execution"
    );
    let (alarms, counts, finish, task) = kyubi_collector::run_alarms::start_with_policy(
        kyubi_collector::engine_ports::system_clock(),
        policy.runtime,
    );
    let admission = Arc::new(kyubi_process::Admission::new(
        policy.runtime.max_source_workers,
    )?);
    let result = async {
        let mut found = false;
        for launch in launches {
            if launch.connection.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink {
                ensure!(discovery.is_none(), "Delivery packages expose settings validation, not source discovery");
                if launch.connection.enabled {
                    let id=launch.connection.id.clone();
                    let root=std::path::absolute(kyubi_collector::state::dir(config).join(kyubi_collector::run_kokonoe::DIR))?;
                    let (host,_)=kyubi_collector::run_kokonoe::host(&edge,launch,credentials,&root,vec![],admission.clone(),owners)?;
                    host.validate().await?;
                    // The same open and version rule the running output uses; nothing delivered.
                    let versions = host.check(&kyubi_core::LogId::raw(edge.clone())).await?;
                    let announced = versions
                        .iter()
                        .map(|v| format!("{} {}", v.label, v.version.as_deref().unwrap_or("not announced")))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("Destination {id}: connected; {} accepted; no records delivered or progress changed.", if announced.is_empty() { "no version declared".to_owned() } else { announced });
                }
                continue;
            }
            if let Some((id, _)) = &discovery {
                if launch.connection.id != *id { continue; }
                found = true;
            } else if !launch.connection.enabled || launch.connection.channels.is_empty() { continue; }
            let definition = SourceDefinition { connection: launch.connection, runtime_profile: launch.runtime, security: policy.security };
            println!("Testing source {}: opening the adapter; device readiness is checked separately...", definition.connection.id);
            let operation = async {
                if let Some((_, cursor)) = &discovery {
                    discover(services.browse.as_ref(), &definition, cursor.clone(), &mut *on_found).await?;
                } else {
                    let device = kyubi_core::DeviceId::new(&definition.connection.id)?;
                    let mut unseen = definition.connection.channels.iter().map(|wire| wire.source_channel(&device).map(|channel| channel.id()))
                        .collect::<std::result::Result<BTreeSet<_>, _>>()?;
                    let observed = Arc::new(kyubi_collector::ops_metrics::LinkMetrics::new(kyubi_collector::engine_ports::system_clock()));
                    let origin=kyubi_integration::sources::origin(&definition.connection,definition.runtime_profile.as_ref()).map_err(anyhow::Error::msg)?;
                    let log=kyubi_core::LogId::raw(edge.clone());
                    let directory=kyubi_collector::channels::Channels::load(config)?.log_dir();
                    let position=if directory.join(kyubi_wal::names::MANIFEST_FILE).try_exists()? {
                        let reader=kyubi_collector::log_view::open_with_policy(&directory,policy.storage,owners)?;
                        ensure!(kyubi_core::LogReplay::log(&reader)==&log,"Connection test found a foreign source log");
                        kyubi_core::source_position::last_sealed(&reader,&device,origin).await?
                    } else {None};
                    let context = SourceContext {
                        position,
                        lifecycle: Some(kyubi_core::source_lifecycle::SourceLifecycle {
                            by:kyubi_core::ActorId::new("connection-test")?,device:device.clone(),origin,selected:origin,
                            history:kyubi_core::source_lifecycle::SourceHistory::Legacy,at:kyubi_collector::log_view::now(),
                            transition:kyubi_core::source_lifecycle::SourceTransition::Opened,
                        }),
                        run: kyubi_core::RunId::new(0), last_seen: BTreeMap::new(), observer: observed.clone(),
                        log: kyubi_core::LogId::raw(edge.clone()), alarms: alarms.clone(),
                    };
                    let sources = services.source.clone();
                    let captured = definition.clone();
                    let mut source = tokio::task::spawn_blocking(move || sources.source(&captured, context)).await??;
                    let selected_count = unseen.len();
                    let required = definition.connection.policy.readiness;
                    // A failure the source retries (the package stopped, the device refused) is
                    // not the end of the test, but it is the cause when the deadline passes.
                    let last_failure = std::sync::Mutex::new(None::<String>);
                    let remember = |error: &kyubi_core::SourceError| {
                        if let Ok(mut last) = last_failure.lock() {
                            *last = Some(failure_text(error).to_string());
                        }
                    };
                    let readiness = async {
                    let opened = std::time::Instant::now();
                    if let Err(error) = source.connect().await {
                        if error.is_terminal() { return Err(error.into()); }
                        remember(&error);
                    }
                    println!("Source {} opened in {:.3}s; waiting for {:?} selected-channel readiness.", definition.connection.id,opened.elapsed().as_secs_f64(),required);
                    let (stop, stopped) = tokio::sync::oneshot::channel();
                    let mut events = source.run(Box::pin(async move { let _ = stopped.await; }));
                    let mut replayable=false;
                    while !required.satisfied(selected_count, selected_count-unseen.len()) {
                        let item = std::future::poll_fn(|cx| events.as_mut().poll_next(cx)).await.context("Source ended before all selected channels were read")?;
                        match item {
                            Ok(SourceEvent::Reading(reading)) => {
                                if let Some(p) = preview { p.see(&reading); }
                                unseen.remove(&reading.channel.id());
                            },
                            Ok(SourceEvent::Batch {events,..}) => {
                                for event in events {if let SourceEvent::Reading(reading)=event {
                                    if let Some(p) = preview { p.see(&reading); }
                                    unseen.remove(&reading.channel.id());
                                }}
                                replayable=true;
                                break;
                            },
                            Ok(_) => {},
                            Err(error) if error.is_terminal() => return Err(error.into()),
                            // Existing source supervision keeps transient attempts bounded by this test's deadline.
                            Err(error) => remember(&error),
                        }
                    }
                    ensure!(observed.snapshot().link.is_some_and(|link| link.state == LinkState::Up),
                        "Readings arrived but the source did not attest a live device session; nothing activated");
                    println!("Source {} readiness in {:.3}s: {} of {} selected channels observed.", definition.connection.id,opened.elapsed().as_secs_f64(),selected_count-unseen.len(),selected_count);
                    Ok::<_, anyhow::Error>((stop, events, replayable))
                    };
                    let (stop, mut events, replayable) = tokio::time::timeout(
                        Duration::from_millis(policy.runtime.handover_timeout_ms.get()), readiness,
                    ).await.with_context(|| format!("Source test exceeded readiness deadline; {} of {} selected channels unread: {}; previous revision retained{}", unseen.len(), selected_count,
                        definition.connection.channels.iter().filter(|wire|wire.source_channel(&device).is_ok_and(|channel|unseen.contains(&channel.id()))).map(|wire|wire.address.as_str()).collect::<Vec<_>>().join(", "),
                        last_failure.lock().ok().and_then(|last| last.clone()).map(|cause| format!("; last source failure: {cause}")).unwrap_or_default()))??;
                    if replayable {
                        drop(stop);drop(events);drop(source);
                        println!("Tested source {}: replayable batch received; disconnected without acknowledging new items. Full selected-channel readiness is checked during collection. Nothing collected or activated.",definition.connection.id);
                        return Ok::<_,anyhow::Error>(());
                    }
                    let _ = stop.send(());
                    tokio::time::timeout(Duration::from_millis(policy.runtime.handover_timeout_ms.get()), async {
                        while let Some(item) = std::future::poll_fn(|cx| events.as_mut().poll_next(cx)).await {
                            if let SourceEvent::Reading(reading)=item? {
                                if let Some(p) = preview { p.see(&reading); }
                                unseen.remove(&reading.channel.id());
                            }
                        }
                        Ok::<_, anyhow::Error>(())
                    }).await.context("Source test drain/close deadline exceeded; previous revision retained")??;
                    println!("Tested source {}: {} of {} selected channels received and adapter closed (readiness: {:?}). Nothing collected or activated.",
                        definition.connection.id, selected_count-unseen.len(), selected_count, required);
                    for wire in &definition.connection.channels {
                        if wire.source_channel(&device).is_ok_and(|channel|unseen.contains(&channel.id())) {
                            println!("Not yet observed: {} (partial readiness was explicitly selected; this channel is not confirmed ready)", wire.address);
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            };
            if discovery.is_some() {
                tokio::time::timeout(Duration::from_millis(policy.runtime.handover_timeout_ms.get()), operation)
                    .await.context("Source discovery deadline exceeded; previous revision retained")??;
            } else { operation.await?; }
        }
        ensure!(discovery.is_none() || found, "Selected installed source ID was not found");
        Ok::<_, anyhow::Error>(())
    }.await;
    let _ = finish.send(());
    task.await?;
    result?;
    ensure!(
        counts.dropped() == 0,
        "Source test lost diagnostic evidence; nothing activated"
    );
    Ok(())
}
pub(crate) fn command(
    config: &Path,
    args: &crate::cli::ConnectionsCommand,
    credentials: &dyn kyubi_credentials::CredentialProvider,
    owners: &kyubi_core::KindOwners,
    build: impl FnOnce(
        &Path,
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Result<ProbeServices>,
) -> Result<()> {
    use crate::cli::ConnectionsCommand;
    kyubi_collector::channels::Channels::load(config)?;
    match args {
        ConnectionsCommand::List => {
            let snapshot = exported(config)?;
            for source in &snapshot.connections {
                println!(
                    "{} | {} / {} | {} selected | configured, not a live-status check",
                    source.id,
                    source.adapter,
                    source.version,
                    source.channels.len()
                );
            }
            if snapshot.connections.is_empty() {
                println!(
                    "No installed-source connections. Use connections template; existing native connections are unchanged."
                );
            }
        }
        ConnectionsCommand::Export { file } => write_new(file, &exported(config)?)?,
        ConnectionsCommand::Template {
            file,
            adapter,
            version,
            id,
            program,
        } => {
            let mut candidate = exported(config)?;
            add_connection(
                config,
                &mut candidate,
                adapter,
                version,
                id,
                program.as_ref(),
            )?;
            write_new(file, &candidate)?;
            println!(
                "Complete runtime argv and required fields; declare channels or use discover when advertised. {{artifact}} is a standalone runtime argument."
            );
        }
        ConnectionsCommand::Review { file } => {
            let (review, launches, _) = review(config, file, credentials)?;
            show(&review, &launches);
        }
        ConnectionsCommand::Test {
            file,
            trust_runtime,
        } => {
            let (_, launches, _) = review(config, file, credentials)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(probe(
                    config,
                    launches,
                    *trust_runtime,
                    ProbeContext {
                        credentials,
                        owners,
                        preview: None,
                    },
                    None,
                    &mut print_found,
                    build,
                ))?;
        }
        ConnectionsCommand::Discover {
            file,
            id,
            cursor,
            trust_runtime,
        } => {
            let (_, launches, _) = review(config, file, credentials)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(probe(
                    config,
                    launches,
                    *trust_runtime,
                    ProbeContext {
                        credentials,
                        owners,
                        preview: None,
                    },
                    Some((id, cursor.clone())),
                    &mut print_found,
                    build,
                ))?;
        }
        ConnectionsCommand::Prepare {
            file,
            id,
            action,
            confirm,
            trust_runtime,
            by,
        } => {
            let (planned, mut launches, text) = review(config, file, credentials)?;
            let launch = launches
                .drain(..)
                .find(|launch| &launch.connection.id == id)
                .context("Unknown source in the reviewed candidate")?;
            ensure!(
                *trust_runtime || launch.runtime.is_none(),
                "Review the runtime executable/invocation, then use --trust-runtime for execution"
            );
            let policy = kyubi_collector::settings::effective(config)?;
            let definition = kyubi_adapter_contract::adapter_capabilities::SourceDefinition {
                connection: launch.connection,
                runtime_profile: launch.runtime,
                security: policy.security,
            };
            let context = kyubi_adapter_contract::adapter_capabilities::SetupContext {
                connection: id.clone(),
                actor: kyubi_collector::mapping_history::who(by.as_deref())?.to_string(),
                configuration: kyubi_collector::mapping_commit::digest_of(&serde_json::to_vec(&(
                    &planned.digest,
                    policy,
                ))?),
                now_ms: kyubi_collector::log_view::now().get(),
            };
            let edge = kyubi_collector::channels::Channels::load(config)?.edge_id(None)?;
            let services = build(config, edge, policy)?;
            tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
                let mut setup=services.setup.setup(&definition.instance()).await?;
                let operation=async {
                    let Some(action)=action else {
                        let mut table=crate::style::table(&["Action","Purpose"]);
                        for action in &setup.declaration().actions {table.add_row([&action.id,&action.label]);}
                        println!("{table}\nChoose --action to review. No preparation action executed or collection activated.");
                        return Ok::<_,anyhow::Error>(());
                    };
                    let proposal=setup.review(definition.connection.settings.clone(),action.clone(),context.clone()).await?;
                    let binding=kyubi_collector::mapping_commit::digest_of(&serde_json::to_vec(&(
                        &context.configuration,&context.actor,id,action,&text,&proposal.digest,
                    ))?);
                    println!("{}",proposal.report.summary);
                    let mut table=crate::style::table(&["Detail","Proposed action"]);
                    for (label,value) in &proposal.report.details {table.add_row([label,value]);}
                    println!("{table}\nReview digest: {binding}");
                    if let Some(expected)=confirm {
                        ensure!(expected==&binding,"Preparation/candidate/policy changed; review again");
                        let store=kyubi_collector::state::store(config);
                        let _lock=kyubi_collector::files::lock_destination(&store)?;
                        let (current,_,current_text)=review(config,file,credentials)?;
                        ensure!(current.digest==planned.digest && current_text==text
                            && kyubi_collector::settings::effective(config)?==policy,
                            "Workspace, candidate or policy changed during review; review again");
                        let report=setup.confirm(definition.connection.settings.clone(),action.clone(),context,proposal.digest).await?;
                        println!("{}",report.summary);
                        let mut details=crate::style::table(&["Detail","Result"]);
                        for (label,value) in report.details {details.add_row([label,value]);}
                        println!("{details}\nPreparation settled. Collection activation and command approval remain separate.");
                    } else {
                        println!("Review only. Use --confirm with this digest to approve this exact local action.");
                    }
                    Ok(())
                }.await;
                let closed=setup.close().await;
                operation?;
                closed?;
                Ok::<_,anyhow::Error>(())
            })?;
        }
        ConnectionsCommand::Apply {
            file,
            confirm,
            trust_runtime,
            by,
        } => {
            let (candidate, text) = read(config, file)?;
            println!(
                "{}",
                apply_candidate(
                    config,
                    candidate,
                    text,
                    Some(confirm),
                    *trust_runtime,
                    credentials,
                    owners,
                    &mut print_found,
                    build,
                    by.as_deref()
                )?
            );
        }
    }
    Ok(())
}

/// A source failure as text with its causes, for a message that outlives the error.
fn failure_text(error: &kyubi_core::SourceError) -> anyhow::Error {
    let mut text = error.to_string();
    let mut cause = std::error::Error::source(error);
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    anyhow::Error::msg(text.replace(['\r', '\n'], " "))
}

#[cfg(test)]
mod failure_text_tests {
    #[test]
    fn a_stopped_package_keeps_how_and_why_in_the_test_message() {
        let stopped = kyubi_source_process::Error::Said(
            Box::new(kyubi_source_process::Error::Io),
            "source process connection closed; the adapter stopped with exit code 7; it said: no CA"
                .into(),
        );
        let error = kyubi_core::SourceError::ProcessCrashed(Box::new(stopped));
        assert_eq!(
            super::failure_text(&error).to_string(),
            "source process crashed: source process connection closed; the adapter stopped \
             with exit code 7; it said: no CA"
        );
    }
}
