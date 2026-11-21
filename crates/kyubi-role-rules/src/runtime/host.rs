//! The rules runtime host, a service of `run`. Every tick it takes the sealed positions of the
//! site's raw log and definitions log, lets the rules engine evaluate the rules those logs
//! define (approved versions arrive as RuleDefinition records, pauses as RuleRunState), and
//! seals what the engine produced in the site's rules log, beside the state store. On start it
//! recovers a partial tail of the rules log, so nothing is sealed twice.
//!
//! A backlog (a new host on an old raw log, or a host that was stopped) is read in bounded
//! steps: at most the engine's input budget per tick, so a tick never refuses for size.

use super::{Settings, model::SiteModel};
use kyubi_base::role::{BoxFuture, Context, Service, Start};
use kyubi_core::{Hash32, Limit, LogId, LogKind, RowReader};
use kyubi_rules_contract::rules::{Position, Tick};
use kyubi_rules_engine::{host, runtime::Engine};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use sha2::{Digest as _, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// The site's rules log folder: beside the state store, as the definitions log is.
pub(crate) fn dir(config: &Path) -> PathBuf {
    kyubi_base::state::store(config).with_file_name("rules")
}

/// The host, as a service of `run`.
pub(crate) struct Host;

impl Service for Host {
    fn name(&self) -> &str {
        "the rules runtime"
    }
    fn prepare(&self, context: &Context) -> anyhow::Result<Option<Box<dyn Start>>> {
        // Settings are read before collection starts: a bad file stops `run` with its reason.
        let settings = Settings::load(&context.config)?;
        Ok(Some(Box::new(Prepared {
            config: context.config.clone(),
            owners: context.owners.clone(),
            settings,
            credentials: context.credentials.clone(),
        })))
    }
}

struct Prepared {
    config: PathBuf,
    owners: kyubi_core::KindOwners,
    settings: Settings,
    credentials: Arc<dyn kyubi_core::credentials::CredentialProvider>,
}

impl Start for Prepared {
    fn start(self: Box<Self>, stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
        // The engine's log writer is not shared between threads: the host runs on its own
        // thread and runtime; `run` waits on it through these two channels.
        let (opened, is_open) = tokio::sync::oneshot::channel::<anyhow::Result<()>>();
        let (finished, is_finished) = tokio::sync::oneshot::channel::<anyhow::Result<()>>();
        let spawned = std::thread::Builder::new()
            .name("rules-runtime".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = opened.send(Err(error.into()));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let mut running =
                        match Running::open(&self.config, &self.owners, self.settings).await {
                            Ok(mut running) => {
                                // The rules log's outputs (rule actions): started once the log
                                // is open; a destination that cannot start stops `run` with
                                // its reason, as the raw log's outputs do.
                                if let Err(error) = running.deliver(self.credentials.clone()) {
                                    let _ = opened.send(Err(error));
                                    return;
                                }
                                let _ = opened.send(Ok(()));
                                running
                            }
                            Err(error) => {
                                let _ = opened.send(Err(error));
                                return;
                            }
                        };
                    let interval = running.interval();
                    loop {
                        tokio::select! {
                            () = stop.cancelled() => break,
                            () = tokio::time::sleep(interval) => {}
                        }
                        if let Err(error) = running.step(kyubi_base::log_view::now().get()).await {
                            // The bookmark is not advanced; the next tick tries again.
                            tracing::warn!("rules runtime: {error:#}");
                        }
                    }
                    let _ = finished.send(running.close().await);
                });
            });
        Box::pin(async move {
            spawned?;
            is_open
                .await
                .map_err(|_| anyhow::anyhow!("the rules runtime stopped while opening"))??;
            Ok(Box::pin(async move {
                is_finished
                    .await
                    .map_err(|_| anyhow::anyhow!("the rules runtime stopped"))?
            }) as BoxFuture<()>)
        })
    }
}

/// An open host: the engine, its readers and the rules log writer.
pub(crate) struct Running {
    config: PathBuf,
    owners: kyubi_core::KindOwners,
    engine: Engine,
    model: Arc<SiteModel>,
    writer: WalWriter<Sealing>,
    raw: LogId,
    definitions: LogId,
    readers: host::Readers,
    last: Option<i64>,
    /// Records read from a log in one go.
    page: Limit,
    /// The outputs reading the rules log (packages declaring the rules capability).
    outputs: Option<kyubi_base::run_kokonoe::KokonoeTasks>,
}

fn wal(dir: &Path, log: LogId, owners: &kyubi_core::KindOwners) -> anyhow::Result<WalConfig> {
    Ok(WalConfig::builder(
        dir,
        log,
        LogMode::Sealing,
        Arc::new(kyubi_base::log_view::NoAlarms),
    )
    .owners(owners.clone())
    .build()?)
}

impl Running {
    /// Open the rules log, recover its tail and return the host ready to tick.
    ///
    /// # Errors
    /// The configuration, the site's spelling, a log or the recovery fails.
    pub(crate) async fn open(
        config: &Path,
        owners: &kyubi_core::KindOwners,
        settings: Settings,
    ) -> anyhow::Result<Self> {
        let channels = kyubi_base::workspace::load(config)?;
        let edge = channels.edge_id(None)?;
        let site = super::plans::site(edge.as_str()).ok_or_else(|| {
            anyhow::anyhow!("the edge id {edge} cannot be spelled as a rules site (a-z, 0-9, -)")
        })?;
        let model = Arc::new(SiteModel::new(&channels.context.pack.projection));
        let log = |kind| LogId {
            edge: edge.clone(),
            kind,
        };
        let rules_dir = dir(config);
        std::fs::create_dir_all(&rules_dir)?;
        let writer =
            WalWriter::<Sealing>::open(wal(&rules_dir, log(LogKind::Rules), owners)?).await?;
        let page = settings.reads.page();
        let mut digest = Sha256::new();
        digest.update(settings.text.as_bytes());
        let engine = Engine::new(
            site,
            log(LogKind::Rules),
            Vec::new(),
            crate::book::shipped_pack()?,
            settings.policy,
            Hash32::from_bytes(digest.finalize().into()),
        )?;
        let mut running = Self {
            config: config.to_owned(),
            owners: owners.clone(),
            engine,
            model,
            writer,
            raw: log(LogKind::Raw),
            definitions: log(LogKind::Definitions),
            readers: host::Readers::new(),
            last: None,
            page,
            outputs: None,
        };
        running.refresh_readers();
        host::recover(
            &mut running.engine,
            &running.readers,
            &mut running.writer,
            running.model.clone(),
            running.page,
        )
        .await?;
        Ok(running)
    }

    fn interval(&self) -> Duration {
        Duration::from_millis(u64::try_from(self.engine.policy().tick_interval).unwrap_or(1000))
    }

    /// Open a log that exists now and was not open yet (the definitions log appears with the
    /// first proposal; the raw log with the first reading).
    fn refresh_readers(&mut self) {
        for (log, dir) in [
            (
                self.raw.clone(),
                kyubi_base::log_view::log_dir(&self.config, None),
            ),
            (self.definitions.clone(), crate::book::dir(&self.config)),
        ] {
            if self.readers.contains_key(&log) || !dir.exists() {
                continue;
            }
            match wal(&dir, log.clone(), &self.owners).map(WalReader::open_detached) {
                Ok(Ok(reader)) => {
                    self.readers
                        .insert(log, Arc::new(reader) as Arc<dyn RowReader>);
                }
                Ok(Err(error)) => {
                    tracing::warn!("rules runtime: cannot read {}: {error}", dir.display())
                }
                Err(error) => {
                    tracing::warn!("rules runtime: cannot read {}: {error}", dir.display())
                }
            }
        }
    }

    /// One tick at wall time `now_ms`: positions up to each log's head, at most the engine's
    /// input budget in all; nothing when no time has passed since the last tick.
    ///
    /// # Errors
    /// A log cannot be read, the engine refuses the tick, or the rules log cannot be written.
    pub(crate) async fn step(&mut self, now_ms: i64) -> anyhow::Result<usize> {
        self.refresh_readers();
        let interval = self.engine.policy().tick_interval.max(1);
        let event_time = now_ms.div_euclid(interval) * interval;
        if self.last.is_some_and(|last| event_time <= last) {
            return Ok(0);
        }
        let mut budget = u64::try_from(self.engine.policy().input_records_per_tick).unwrap_or(0);
        let done: std::collections::BTreeMap<LogId, u64> = self
            .engine
            .positions()
            .into_iter()
            .map(|p| (p.log, p.seq))
            .collect();
        let mut positions = Vec::new();
        // Definitions first: a rule approved before a reading is known when the reading is read.
        for log in [&self.definitions, &self.raw] {
            let Some(reader) = self.readers.get(log) else {
                continue;
            };
            let head = reader.head().await?.map_or(0, |h| h.id().get());
            let from = done.get(log).copied().unwrap_or(0);
            let to = head.min(from.saturating_add(budget));
            budget -= to.saturating_sub(from);
            if to > 0 || done.contains_key(log) {
                positions.push(Position {
                    log: log.clone(),
                    seq: to,
                });
            }
        }
        positions.sort_by(|a, b| a.log.cmp(&b.log));
        let sealed = host::advance(
            &mut self.engine,
            Tick {
                event_time,
                positions,
            },
            &self.readers,
            &mut self.writer,
            self.model.clone(),
            self.page,
        )
        .await?;
        self.last = Some(event_time);
        Ok(sealed.len())
    }

    /// Start the configured outputs whose package declares the rules capability on the rules
    /// log, through the same delivery host as the raw log's outputs (positions per output and
    /// log, retries, set-aside). None configured: nothing starts.
    pub(crate) fn deliver(
        &mut self,
        credentials: Arc<dyn kyubi_core::credentials::CredentialProvider>,
    ) -> anyhow::Result<()> {
        let channels = kyubi_base::workspace::load(&self.config)?;
        let Some(kokonoe) = &channels.kokonoe else {
            return Ok(());
        };
        let edge = channels.edge_id(None)?;
        let configured = kyubi_base::workspace::sources(&channels);
        let prepared = kyubi_base::run_kokonoe::Pinned::capture(
            kokonoe,
            &channels,
            &configured,
            &edge,
            &self.config,
            &self.owners,
        )?
        .rules_only()
        .with_credentials(credentials)?
        .build()?;
        self.outputs = Some(kyubi_base::run_kokonoe::KokonoeTasks::spawn(
            prepared,
            &self.writer.reader(),
        ));
        Ok(())
    }

    async fn close(self) -> anyhow::Result<()> {
        if let Some(outputs) = self.outputs {
            for (output, report) in outputs.finish().await {
                if report.is_none() {
                    tracing::warn!(output = %output, "the rules log's output did not stop cleanly");
                }
            }
        }
        self.writer.close().await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
