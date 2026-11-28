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
use kyubi_core::{Hash32, LogId, LogKind, RowReader};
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
    kyubi_collector::state::store(config).with_file_name("rules")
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
    credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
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
                    // Ended and joined once the bus has stopped.
                    let watchdog = match running.watchdog() {
                        Ok(watchdog) => Some(watchdog),
                        Err(error) => {
                            tracing::warn!("rules runtime: no watchdog: {error}");
                            None
                        }
                    };
                    loop {
                        // Wake just past the next whole interval of the wall clock, not one
                        // interval after the last step: a step's own time made the ticks drift
                        // and skip a second now and then, and a skipped boundary second was a
                        // checkpoint not sealed, so a restart replayed back to the one before
                        // (audit N11).
                        let wait = until_next(kyubi_collector::log_view::now().get(), interval);
                        tokio::select! {
                            () = stop.cancelled() => break,
                            () = tokio::time::sleep(wait) => {}
                        }
                        if let Err(error) =
                            running.step(kyubi_collector::log_view::now().get()).await
                        {
                            // The bookmark is not advanced; the next tick tries again.
                            tracing::warn!("rules runtime: {error:#}");
                        }
                    }
                    let closed = running.close().await;
                    if let Some(watchdog) = watchdog {
                        watchdog.end();
                    }
                    let _ = finished.send(closed);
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

/// From `now_ms` to just past the next whole multiple of `interval` (the tick a capture then
/// rounds down to is that multiple).
fn until_next(now_ms: i64, interval: Duration) -> Duration {
    let every = i64::try_from(interval.as_millis())
        .unwrap_or(i64::MAX)
        .max(1);
    // Exactly on a whole interval (the step ended there): that one is the next tick.
    let to_next = match now_ms.rem_euclid(every) {
        0 => 0,
        into => every - into,
    };
    Duration::from_millis(u64::try_from(to_next).unwrap_or(0) + 1)
}

/// The bus's watchdog thread, and the sender whose drop ends it.
struct Watchdog {
    alive: std::sync::mpsc::Sender<()>,
    thread: std::thread::JoinHandle<()>,
}

impl Watchdog {
    /// End the watchdog and wait for its thread.
    fn end(self) {
        drop(self.alive);
        if self.thread.join().is_err() {
            tracing::warn!("rules runtime: the watchdog thread panicked");
        }
    }
}

/// An open host: the engine bus (with the rules engine on it) and the logs it reads.
pub(crate) struct Running {
    config: PathBuf,
    owners: kyubi_core::KindOwners,
    bus: kyubi_engine::Bus,
    raw: LogId,
    definitions: LogId,
    readers: host::Readers,
    interval: Duration,
    /// The outputs reading the rules log (packages declaring the rules capability).
    outputs: Option<kyubi_collector::run_kokonoe::KokonoeTasks>,
    /// A live reader of the rules log (its writer is the bus's), for the outputs.
    rules: kyubi_wal::WalReader,
    /// A live reader of the formula results' log, when the site binds formulas.
    formulas: Option<kyubi_wal::WalReader>,
    /// The outputs listed for the formula results.
    formula_outputs: Option<kyubi_collector::run_kokonoe::KokonoeTasks>,
    /// One engine call longer than this is said by the watchdog.
    stall: Duration,
    /// Shutdown waits this long for each engine to finish.
    finish: Duration,
}

/// The rules log as the bus holds it: the engine's own log, closed on stop.
struct RulesLog(WalWriter<Sealing>);

impl kyubi_core::LogReplay for RulesLog {
    fn log(&self) -> &LogId {
        kyubi_core::LogReplay::log(&self.0)
    }
    fn replay(
        &self,
        from: kyubi_core::SeqId,
    ) -> kyubi_core::BoxStream<'_, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>> {
        kyubi_core::LogReplay::replay(&self.0, from)
    }
    fn head(&self) -> Option<kyubi_core::ChainHead> {
        kyubi_core::LogReplay::head(&self.0)
    }
}

#[async_trait::async_trait]
impl kyubi_core::LogStore for RulesLog {
    async fn append(
        &mut self,
        records: Vec<kyubi_core::Record>,
    ) -> Result<Vec<kyubi_core::Envelope>, kyubi_core::LogStoreError> {
        kyubi_core::LogStore::append(&mut self.0, records).await
    }
}

impl kyubi_engine::EngineLog for RulesLog {
    fn close(self: Box<Self>) -> kyubi_engine::EngineFuture<'static, Result<(), String>> {
        Box::pin(async move { self.0.close().await.map_err(|e| e.to_string()) })
    }
}

pub(super) fn wal(
    dir: &Path,
    log: LogId,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<WalConfig> {
    Ok(wal_builder(dir, log, owners).build()?)
}

fn wal_builder(
    dir: &Path,
    log: LogId,
    owners: &kyubi_core::KindOwners,
) -> kyubi_wal::WalConfigBuilder {
    kyubi_collector::at_rest::chosen(WalConfig::builder(
        dir,
        log,
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    ))
    .owners(owners.clone())
}

pub(super) fn fresh_engine(
    site: kyubi_rules_contract::rules::SiteId,
    log: LogId,
    settings: Settings,
) -> anyhow::Result<Engine> {
    Ok(Engine::new(
        site,
        log,
        Vec::new(),
        crate::book::shipped_pack()?,
        settings.policy,
        Hash32::from_bytes(Sha256::digest(settings.text.as_bytes()).into()),
    )?)
}

impl Running {
    /// Open the rules log, register the rules engine on the bus, recover its tail and return
    /// the host ready to tick.
    ///
    /// # Errors
    /// The configuration, the site's spelling, a log or the recovery fails.
    pub(crate) async fn open(
        config: &Path,
        owners: &kyubi_core::KindOwners,
        settings: Settings,
    ) -> anyhow::Result<Self> {
        Self::open_with_rules_log(config, owners, settings, |builder| builder).await
    }

    async fn open_with_rules_log(
        config: &Path,
        owners: &kyubi_core::KindOwners,
        settings: Settings,
        configure: impl FnOnce(kyubi_wal::WalConfigBuilder) -> kyubi_wal::WalConfigBuilder,
    ) -> anyhow::Result<Self> {
        let channels = kyubi_collector::workspace::load(config)?;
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
        let writer = WalWriter::<Sealing>::open(
            configure(wal_builder(&rules_dir, log(LogKind::Rules), owners)).build()?,
        )
        .await?;
        let page = settings.reads.page();
        let engine = fresh_engine(site, log(LogKind::Rules), settings)?;
        let interval =
            Duration::from_millis(u64::try_from(engine.policy().tick_interval).unwrap_or(1000));
        let rules = kyubi_rules_engine::engine::RulesEngine::new(
            engine,
            model,
            log(LogKind::Raw),
            log(LogKind::Definitions),
            page,
            super::EngineLimits::load(config)?,
        );
        let mut bus = kyubi_engine::Bus::new();
        // The health guard first (audit N08): a keep engine and the bus's governor, stepped
        // before the engines it governs, sealing what it sees and does in its own log beside
        // the rules log.
        let health = kyubi_health::settings::Settings::for_config(config)?;
        let budget = health.engine;
        let times = health.bus_times()?;
        let health_dir = rules_dir.join("health");
        std::fs::create_dir_all(&health_dir)?;
        let health_log =
            WalWriter::<Sealing>::open(wal(&health_dir, log(LogKind::Derived), owners)?).await?;
        let started = std::time::Instant::now();
        let guard = kyubi_health::engine::HealthEngine::new(
            health,
            Box::new(kyubi_health::probe::System),
            kyubi_collector::log_view::log_dir(config, None),
            Box::new(move || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)),
            Box::new(|| kyubi_collector::log_view::now().get()),
            budget.memory_bytes,
            budget.cpu_ms_per_s,
        );
        bus.register(Box::new(guard), Box::new(RulesLog(health_log)))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        bus.govern("health").map_err(|e| anyhow::anyhow!("{e}"))?;
        let rules_reader = writer.reader();
        bus.register(Box::new(rules), Box::new(RulesLog(writer)))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        // The formula engine, when the site binds formulas: its results in their own log.
        let formulas = match super::formulas::engine(
            config,
            &kyubi_collector::workspace::sources(&channels),
            log(LogKind::Raw),
        )? {
            Some(engine) => {
                let formulas_dir = super::formulas::packs(config).join("results");
                std::fs::create_dir_all(&formulas_dir)?;
                let writer =
                    WalWriter::<Sealing>::open(wal(&formulas_dir, log(LogKind::Derived), owners)?)
                        .await?;
                let reader = writer.reader();
                bus.register(Box::new(engine), Box::new(RulesLog(writer)))
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                Some(reader)
            }
            None => None,
        };
        let mut running = Self {
            config: config.to_owned(),
            owners: owners.clone(),
            bus,
            raw: log(LogKind::Raw),
            definitions: log(LogKind::Definitions),
            readers: host::Readers::new(),
            interval,
            outputs: None,
            rules: rules_reader,
            formulas,
            formula_outputs: None,
            stall: Duration::from_millis(times.stall_ms.get()),
            finish: Duration::from_millis(times.finish_ms.get()),
        };
        running.refresh_readers();
        running
            .bus
            .start(&running.readers)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(running)
    }

    fn interval(&self) -> Duration {
        self.interval
    }

    /// Open a log that exists now and was not open yet (the definitions log appears with the
    /// first proposal; the raw log with the first reading).
    fn refresh_readers(&mut self) {
        for (log, dir) in [
            (
                self.raw.clone(),
                kyubi_collector::log_view::log_dir(&self.config, None),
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

    /// One tick at wall time `now_ms` through the bus: the rules engine reads what changed in
    /// its logs and seals its records; nothing when no time has passed since the last tick.
    ///
    /// # Errors
    /// A log cannot be read, the engine refuses the tick, or the rules log cannot be written.
    /// Bytes each engine on the bus holds now (the soak test's evidence).
    #[cfg(test)]
    pub(crate) fn held(&self) -> Vec<(String, u64)> {
        self.bus.held()
    }

    pub(crate) async fn step(&mut self, now_ms: i64) -> anyhow::Result<usize> {
        self.refresh_readers();
        let step = self
            .bus
            .step(kyubi_core::TimestampMs::new(now_ms), &self.readers)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(step.iter().map(|(_, sealed)| sealed).sum())
    }

    /// Start the configured outputs whose package declares the rules capability on the rules
    /// log, through the same delivery host as the raw log's outputs (positions per output and
    /// log, retries, set-aside). None configured: nothing starts.
    pub(crate) fn deliver(
        &mut self,
        credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    ) -> anyhow::Result<()> {
        let channels = kyubi_collector::workspace::load(&self.config)?;
        let Some(kokonoe) = &channels.kokonoe else {
            return Ok(());
        };
        let edge = channels.edge_id(None)?;
        let configured = kyubi_collector::workspace::sources(&channels);
        let prepared = kyubi_collector::run_kokonoe::Pinned::capture(
            kokonoe,
            &channels,
            &configured,
            &edge,
            &self.config,
            &self.owners,
        )?
        .rules_only()
        .with_credentials(credentials.clone())?
        .build()?;
        self.outputs = Some(kyubi_collector::run_kokonoe::KokonoeTasks::spawn(
            prepared,
            &self.rules,
        ));
        // The outputs listed for the formula results read their log the same way.
        let listed = super::formulas::outputs(&self.config)?;
        if let Some(reader) = &self.formulas
            && !listed.is_empty()
        {
            let prepared = kyubi_collector::run_kokonoe::Pinned::capture(
                kokonoe,
                &channels,
                &configured,
                &edge,
                &self.config,
                &self.owners,
            )?
            .only(listed)
            .with_positions(super::formulas::packs(&self.config).join("positions"))
            .with_credentials(credentials)?
            .build()?;
            self.formula_outputs = Some(kyubi_collector::run_kokonoe::KokonoeTasks::spawn(
                prepared, reader,
            ));
        }
        Ok(())
    }

    async fn close(self) -> anyhow::Result<()> {
        if let Some(outputs) = self.formula_outputs {
            for (output, report) in outputs.finish().await {
                if report.is_none() {
                    tracing::warn!(output = %output, "a formula results output did not stop cleanly");
                }
            }
        }
        if let Some(outputs) = self.outputs {
            for (output, report) in outputs.finish().await {
                if report.is_none() {
                    tracing::warn!(output = %output, "the rules log's output did not stop cleanly");
                }
            }
        }
        // Each engine gets the settings' time to finish; one that does not is said and its log
        // and every later one still close.
        let finish = self.finish;
        let deadline: &dyn Fn() -> kyubi_engine::EngineFuture<'static, ()> =
            &move || Box::pin(tokio::time::sleep(finish));
        self.bus
            .stop_within(Some(deadline))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Watch the bus from its own thread: while one engine has been in a single call for longer
    /// than the settings' stall time, say which engine and which call, once per stall time. The
    /// thread ends when the returned sender is dropped (the host's thread ends).
    fn watchdog(&self) -> std::io::Result<Watchdog> {
        let (alive, ended) = std::sync::mpsc::channel::<()>();
        let watch = self.bus.watch();
        let stall = self.stall;
        let thread = std::thread::Builder::new()
            .name("rules-watchdog".into())
            .spawn(move || {
                // Woken by the host ending, or once per stall time to look.
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    ended.recv_timeout(stall)
                {
                    if let Some(busy) = watch.busy()
                        && busy.since.elapsed() >= stall
                    {
                        tracing::warn!(
                            engine = %busy.engine,
                            call = busy.call,
                            seconds = busy.since.elapsed().as_secs(),
                            "an engine has not returned from one call; the bus waits for it"
                        );
                    }
                }
            })?;
        Ok(Watchdog { alive, thread })
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
