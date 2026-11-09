//! CLI presentation/composition over shared source planning and existing workspace commits.
use anyhow::{Context as _, Result, ensure};
use kyubi_core::{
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

fn exported(config: &Path) -> Result<SourceCandidate> {
    let channels = crate::workspace::load(config)?;
    Ok(SourceCandidate {
        version: 1,
        expected: crate::workspace::collection_head(config, &crate::state::store(config))?,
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
    let policy = crate::settings::effective(config)?;
    let bytes = kyubi_config::input::read_bounded(file, policy.runtime.runtime_input_max_bytes)
        .context("Cannot read source candidate within the input budget")?;
    let text = String::from_utf8(bytes).context("Source candidate must be UTF-8")?;
    let candidate = kyubi_config::input::parse_toml(&text).map_err(anyhow::Error::new)?;
    Ok((candidate, text))
}
fn review(
    config: &Path,
    file: &Path,
) -> Result<(
    kyubi_integration::sources::Review,
    Vec<kyubi_config::installed_sources::Launch>,
    String,
)> {
    let (candidate, text) = read(config, file)?;
    let current = crate::workspace::load(config)?;
    let policy = crate::settings::effective(config)?;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &crate::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    let packages = repository.installed().map_err(anyhow::Error::msg)?;
    let head = crate::workspace::collection_head(config, &crate::state::store(config))?;
    let review =
        kyubi_integration::sources::review(&candidate, &text, &head, &packages, policy.admission)
            .map_err(anyhow::Error::msg)?;
    ensure!(
        !review.desired.connections.iter().any(|s| current
            .opcua
            .devices
            .iter()
            .any(|n| n.id.as_str() == s.id)),
        "Installed and existing native connections need distinct IDs"
    );
    let launches = kyubi_config::installed_sources::resolve_all(
        &crate::state::dir(config),
        &review.desired,
        policy.packages,
        policy.admission.max_capacity,
    )
    .map_err(anyhow::Error::msg)?;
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
            for credential in &launch.package.manifest.credentials {
                println!(
                    "Credential field {}: {} · {:?} · at most {} value bytes (value hidden)",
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
        println!(
            "Source {}: {} / {} · {} selected · collection {} · poll {} ms",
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
                "  Selected: {} · {} · {}",
                channel.protocol.namespace, channel.address, channel.encoding
            );
        }
    }
    println!(
        "Review digest: {}\nStored desired revisions and observed activation are separate. Installed-source changes require collector restart. No writes.",
        review.digest
    );
}

/// Convert an admitted infrastructure launch into the existing process host; no protocol dispatch.
pub(crate) fn host(
    launch: kyubi_config::installed_sources::Launch,
    admission: Arc<kyubi_process::Admission>,
) -> Result<(kyubi_source_process::Host, InstalledConnection)> {
    let connection = launch.connection;
    let p = &connection.policy;
    let credentials = kyubi_security::credentials::capture(
        &launch.package.manifest.credentials,
        &connection.settings,
        &kyubi_security::credentials::EnvironmentCredentials,
        p.request_bytes,
    )?;
    let host = kyubi_source_process::Host::new(
        kyubi_process::ProcessSpec {
            executable: launch.executable,
            arguments: launch.arguments,
            environment: kyubi_config::installed_sources::environment(),
        },
        launch.package,
        kyubi_source_process::Limits {
            request_timeout_ms: p.request_timeout_ms,
            close_timeout_ms: p.close_timeout_ms,
            request_bytes: p.request_bytes,
            response_bytes: p.response_bytes,
            io_buffer_bytes: p.io_buffer_bytes,
            channels: p.channels,
            values: p.values,
            payload_bytes: p.payload_bytes,
            cursor_bytes: p.cursor_bytes,
        },
        admission,
    )?
    .with_credentials(credentials);
    Ok((host, connection))
}

async fn probe(
    config: &Path,
    launches: Vec<kyubi_config::installed_sources::Launch>,
    trust: bool,
    discovery: Option<(&str, Option<String>)>,
) -> Result<()> {
    let policy = crate::settings::effective(config)?;
    let pool = Arc::new(kyubi_process::Admission::new(
        policy.runtime.max_source_workers,
    )?);
    ensure!(
        trust || launches.iter().all(|l| l.connection.runtime.is_none()),
        "Review runtime executable/invocation, then explicitly use --trust-runtime for execution"
    );
    let mut found = false;
    for launch in launches {
        if let Some((id, _)) = &discovery {
            if launch.connection.id != *id {
                continue;
            }
            ensure!(
                launch
                    .package
                    .manifest
                    .capabilities
                    .contains(&kyubi_core::adapter::ReadCapability::Browse),
                "Adapter does not implement browsing; declare addresses and encodings in the candidate"
            );
            found = true;
        } else if !launch.connection.enabled || launch.connection.channels.is_empty() {
            continue;
        }
        let (host, source) = host(launch, pool.clone())?;
        println!(
            "Testing source {}: opening the adapter and awaiting selected readings…",
            source.id
        );
        let operation = async {
            let mut session = host.start().await?;
            let device = kyubi_core::DeviceId::new(&source.id)?;
            session
                .open(
                    device.clone(),
                    source.settings.clone(),
                    if discovery.is_some() {
                        Vec::new()
                    } else {
                        source.channels.clone()
                    },
                )
                .await?;
            if let Some((_, cursor)) = &discovery {
                let (channels, next) = session.browse(cursor.clone()).await?;
                for channel in channels {
                    println!(
                        "{} | {} | {}",
                        channel.protocol.namespace, channel.address, channel.encoding
                    );
                }
                if let Some(next) = next {
                    println!("Continuation: {next}");
                }
            } else {
                let mut unseen = source
                    .channels
                    .iter()
                    .map(|c| c.source_channel(&device).map(|c| c.id()))
                    .collect::<std::result::Result<BTreeSet<_>, _>>()?;
                while !unseen.is_empty() {
                    for sample in session.read().await? {
                        unseen.remove(&sample.channel.source_channel(&device)?.id());
                    }
                    if !unseen.is_empty() {
                        tokio::time::sleep(Duration::from_millis(source.policy.interval_ms.get()))
                            .await;
                    }
                }
                println!(
                    "Tested source {}: {} selected channels received. Nothing collected or activated.",
                    source.id,
                    source.channels.len()
                );
            }
            session.close().await?;
            Ok::<_, anyhow::Error>(())
        };
        tokio::time::timeout(
            Duration::from_millis(policy.runtime.handover_timeout_ms.get()),
            operation,
        )
        .await
        .context("Source test exceeded readiness deadline; previous revision retained")??;
    }
    ensure!(
        discovery.is_none() || found,
        "Selected installed source ID was not found"
    );
    Ok(())
}

pub(crate) fn command(config: &Path, args: &crate::cli::ConnectionsCommand) -> Result<()> {
    use crate::cli::ConnectionsCommand;
    crate::channels::Channels::load(config)?;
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
            let policy = crate::settings::effective(config)?;
            let repository = kyubi_config::packages::DirectoryPackages::in_state(
                &crate::state::dir(config),
                policy.packages,
            )
            .map_err(anyhow::Error::msg)?;
            let package = repository
                .installed()
                .map_err(anyhow::Error::msg)?
                .into_iter()
                .find(|p| &p.manifest.id == adapter && &p.manifest.version == version)
                .context("Install the selected adapter/version first")?;
            let mut candidate = exported(config)?;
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
                        policy.admission.max_capacity,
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
            let source_policy: SourcePolicy =
                kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS)
                    .map_err(anyhow::Error::new)?;
            candidate.connections.push(InstalledConnection {
                id: id.clone(),
                adapter: adapter.clone(),
                version: version.clone(),
                digest: package.digest,
                runtime,
                enabled: true,
                settings: kyubi_core::connection_setup::SetupDraft {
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
            write_new(file, &candidate)?;
            println!(
                "Complete runtime argv and required fields; declare channels or use discover when advertised. {{artifact}} is a standalone runtime argument."
            );
        }
        ConnectionsCommand::Review { file } => {
            let (review, launches, _) = review(config, file)?;
            show(&review, &launches);
        }
        ConnectionsCommand::Test {
            file,
            trust_runtime,
        } => {
            let (_, launches, _) = review(config, file)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(probe(config, launches, *trust_runtime, None))?;
        }
        ConnectionsCommand::Discover {
            file,
            id,
            cursor,
            trust_runtime,
        } => {
            let (_, launches, _) = review(config, file)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(probe(
                    config,
                    launches,
                    *trust_runtime,
                    Some((id, cursor.clone())),
                ))?;
        }
        ConnectionsCommand::Apply {
            file,
            confirm,
            trust_runtime,
            by,
        } => {
            let store = crate::state::store(config);
            if let Some(parent) = store.parent() {
                std::fs::create_dir_all(parent)?;
            }
            {
                let _lock = crate::mapping_export::lock_destination(&store)?;
                crate::mapping_commit::reconcile(&store, &mut std::io::stderr())?;
            }
            let (approved, launches, text) = review(config, file)?;
            ensure!(
                &approved.digest == confirm,
                "Candidate/configuration/runtime changed; review again"
            );
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(probe(config, launches, *trust_runtime, None))?;
            let (final_review, _, final_text) = review(config, file)?;
            ensure!(
                final_review.digest == approved.digest && final_text == text,
                "Candidate, package or runtime changed during testing; review again"
            );
            let mut collection = crate::workspace::capture(config, &store)?;
            collection.version = 2;
            collection.installed = Some(final_review.desired);
            let planned=crate::workspace::connection_change(config,&store,collection,Some(text),"Installed-source desired revision stored. Restart collector; inspect activation/readings separately. No device writes.".into())?;
            ensure!(
                planned.collection_base == approved.expected,
                "Workspace changed during testing; review again"
            );
            let digest = planned.digest.clone();
            println!(
                "{}",
                crate::workspace::commit_connection_change(
                    config,
                    planned,
                    &digest,
                    by.as_deref()
                )?
            );
        }
    }
    Ok(())
}
