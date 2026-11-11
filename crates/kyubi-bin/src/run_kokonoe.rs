//! Composition of independently installed delivery packages over the sealed read port.
use crate::{channels::Channels, kokonoe_config::KokonoeConfig};
use anyhow::{Context as _, Result, ensure};
use kyubi_core::{
    ChannelMapping, EdgeId, LogReplaySource, Sink, SourceChannel,
    adapter::ResourceKind,
    adapter_sink::{DeliveryPolicy, MappingRow, PositionStore},
    credentials::CredentialProvider,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio_util::sync::CancellationToken;
pub(crate) const DIR: &str = "kokonoe";
pub(crate) struct Prepared {
    sinks: Vec<(String, kyubi_sink_process::ProcessSink)>,
    bound: Duration,
}
#[derive(Clone)]
pub(crate) struct Pinned {
    destinations: KokonoeConfig,
    channels: Channels,
    path: PathBuf,
    configured: Vec<SourceChannel>,
    mappings: Vec<ChannelMapping>,
    positions: Option<PathBuf>,
    credentials: Option<Arc<dyn CredentialProvider>>,
    metrics: Option<Arc<crate::ops_metrics::Metrics>>,
    policy: kyubi_core::configuration::PublishingPolicy,
}
impl Pinned {
    pub fn capture_startup(
        config: &KokonoeConfig,
        channels: &Channels,
        configured: &[SourceChannel],
        edge: &EdgeId,
        path: &Path,
    ) -> Self {
        Self::capture(config, channels, configured, edge, path).unwrap_or_else(|_| Self {
            destinations: config.clone(),
            channels: channels.clone(),
            path: path.into(),
            configured: configured.to_vec(),
            mappings: vec![],
            positions: None,
            credentials: None,
            metrics: None,
            policy: Default::default(),
        })
    }
    pub fn capture(
        config: &KokonoeConfig,
        channels: &Channels,
        configured: &[SourceChannel],
        _edge: &EdgeId,
        path: &Path,
    ) -> Result<Self> {
        let mappings = crate::mapping_bundle::current(&crate::state::store(path))
            .and_then(|b| crate::log_view::mappings_at(&b.mapping, channels, configured))?;
        Ok(Self {
            destinations: config.clone(),
            channels: channels.clone(),
            path: path.into(),
            configured: configured.to_vec(),
            mappings,
            positions: None,
            credentials: None,
            metrics: None,
            policy: Default::default(),
        })
    }
    pub fn with_positions(mut self, path: PathBuf) -> Self {
        self.positions = Some(path);
        self
    }
    pub fn with_credentials(mut self, provider: Arc<dyn CredentialProvider>) -> Result<Self> {
        self.credentials = Some(provider);
        Ok(self)
    }
    pub fn with_policy(mut self, policy: kyubi_core::configuration::PublishingPolicy) -> Self {
        self.policy = policy;
        self
    }
    pub fn observed(mut self, metrics: Arc<crate::ops_metrics::Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }
    pub fn build(&self) -> Result<Prepared> {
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
        let mut installed = self.channels.installed.clone();
        installed.connections = self.destinations.clone();
        installed.runtimes.retain(|runtime| {
            installed
                .connections
                .iter()
                .any(|destination| destination.runtime.as_ref() == Some(&runtime.id))
        });
        let launches = kyubi_config::installed_sources::resolve_all(
            &crate::state::dir(&self.path),
            &installed,
            settings.packages,
            settings.admission.max_capacity,
        )
        .map_err(anyhow::Error::msg)?;

        ensure!(
            self.destinations.len() <= settings.runtime.max_source_workers.get(),
            "Installed destinations exceed the configured worker budget"
        );
        let admission = Arc::new(kyubi_process::Admission::new(
            settings.runtime.max_source_workers,
        )?);
        let mut sinks = vec![];
        let mut bound = Duration::from_millis(self.policy.shutdown_slack_ms.get());
        let mappings = mapping_rows(&self.configured, &self.mappings);
        for launch in launches {
            let id = launch.connection.id.clone();
            let namespace = namespace(&launch)?;
            let positions: Arc<dyn PositionStore> = Arc::new(
                kyubi_sink_process::FilePositions::new(root.join("positions").join(namespace)),
            );
            let (host, policy) = host(
                &self.path,
                launch,
                provider,
                &root,
                mappings.clone(),
                admission.clone(),
            )?;
            bound = bound.max(
                Duration::from_millis(policy.ack_timeout_ms.get())
                    .saturating_add(Duration::from_millis(self.policy.shutdown_slack_ms.get())),
            );
            let mut sink = kyubi_sink_process::ProcessSink::new(
                id.clone(),
                policy,
                Arc::new(host),
                positions.clone(),
            )?;
            if let Some(metrics) = &self.metrics {
                sink = sink.observed(metrics.face(&id));
            }
            sinks.push((id, sink));
        }
        Ok(Prepared { sinks, bound })
    }
}
fn mapping_rows(configured: &[SourceChannel], mappings: &[ChannelMapping]) -> Vec<MappingRow> {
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
                    for (key, value) in [
                        ("enterprise", path.enterprise()),
                        ("site", path.site()),
                        ("area", path.area()),
                        ("unit", path.unit()),
                        ("equipment", path.equipment()),
                        ("signal", path.signal()),
                    ] {
                        fields.insert(key.into(), value.to_string());
                    }
                }
                if let Some(unit) = &mapping.uom {
                    fields.insert("uom".into(), unit.to_string());
                }
            }
            MappingRow {
                channel: channel.id().to_string(),
                fields,
            }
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
/// Resolve one pinned package. Same composition is used by review/test and running delivery.
pub(crate) fn host(
    config: &Path,
    launch: kyubi_config::installed_sources::Launch,
    provider: &dyn CredentialProvider,
    root: &Path,
    mappings: Vec<MappingRow>,
    admission: Arc<kyubi_process::Admission>,
) -> Result<(kyubi_sink_process::Host, DeliveryPolicy)> {
    let manifest = &launch.package.manifest;
    ensure!(
        manifest.resources == ResourceKind::Sink
            && manifest.contract == kyubi_core::adapter_sink::CONTRACT,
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
    let mut credentials = kyubi_core::credentials::CredentialValues::new();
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
    let directory = root.join("packages").join(identity);
    let mut environment =
        kyubi_config::installed_sources::environment(&directory.join("temporary"))
            .map_err(anyhow::Error::msg)?;
    environment.insert(
        kyubi_core::adapter_source::DATA_DIRECTORY_ENV.into(),
        directory.as_os_str().to_owned(),
    );
    environment.insert(
        kyubi_core::adapter_sink::DESTINATION_ID_ENV.into(),
        launch.connection.id.into(),
    );
    environment.insert(
        kyubi_core::adapter_source::COLLECTOR_ID_ENV.into(),
        crate::workspace::load(config)?
            .edge_id(None)?
            .to_string()
            .into(),
    );
    let host = kyubi_sink_process::Host::new(
        kyubi_sink_process::Configuration {
            package: launch.package,
            process: kyubi_process::ProcessSpec {
                executable: launch.executable,
                arguments: launch.arguments,
                environment,
            },
            policy: delivery.clone(),
            settings: launch.connection.settings,
            mappings,
            credentials,
        },
        &ceiling,
        admission,
    )?;
    Ok((host, delivery))
}
/// Per-destination shutdown evidence; protocol details stay inside the package.
pub(crate) struct Report {
    pub drained: bool,
    pub offline_acked: bool,
    pub position: Option<kyubi_core::SeqId>,
}
pub(crate) struct KokonoeTasks {
    stop: CancellationToken,
    tasks: Vec<(
        String,
        tokio::task::JoinHandle<Option<Report>>,
        tokio::task::AbortHandle,
    )>,
    bound: Duration,
}
impl KokonoeTasks {
    pub fn spawn(prepared: Prepared, reader: &dyn LogReplaySource) -> Self {
        let stop = CancellationToken::new();
        let tasks = prepared
            .sinks
            .into_iter()
            .map(|(id, mut sink)| {
                let mut reader = reader.reader();
                let stopped = stop.clone();
                let inner = tokio::spawn(async move {
                    let result = sink
                        .run(&mut *reader, Box::pin(stopped.cancelled_owned()))
                        .await;
                    Some(Report {
                        drained: sink.position() >= reader.head().map(|head| head.id()),
                        offline_acked: result.is_ok(),
                        position: sink.position(),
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
            bound: prepared.bound,
        }
    }
    pub async fn finish(mut self) -> Vec<(String, Option<Report>)> {
        self.stop.cancel();
        let deadline = tokio::time::Instant::now() + self.bound;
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
