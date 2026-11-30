//! The screens' read sides on the raw log (flows, and the log's own account): one thread
//! follows the sealed log through the shared follower, feeding each side one record at a time;
//! a look reads them. They start where the last run kept them, else from the log's first
//! record; learning, which keeps nothing of its own here, reads the newest `scan_records`
//! (audit N11).

use std::path::Path;
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use crate::front_door::approvals::WriteSide;
use anyhow::Context as _;
use kyubi_core::Envelope;
use kyubi_profiler::read::{Feed, Follower};
use kyubi_screen_reads::{FlowSettings, Flows, Kept, WriteSettings};

/// Every read side the follower feeds.
pub(crate) struct Sides {
    pub flows: Flows,
    pub kept: Kept,
}

impl Feed for Sides {
    fn feed(&mut self, envelope: &Envelope) {
        self.flows.feed(envelope);
        self.kept.feed(envelope);
    }
}

impl crate::front_door_resume::Resume for Sides {
    fn save(&self) -> Vec<u8> {
        let flows = self.flows.save();
        let mut bytes = (flows.len() as u64).to_be_bytes().to_vec();
        bytes.extend_from_slice(&flows);
        bytes.extend_from_slice(&self.kept.save());
        bytes
    }
    fn resume(&mut self, saved: &[u8]) -> bool {
        let Some((len, rest)) = saved.split_first_chunk::<8>() else {
            return false;
        };
        let Some(len) = usize::try_from(u64::from_be_bytes(*len))
            .ok()
            .filter(|len| *len <= rest.len())
        else {
            return false;
        };
        let (flows, kept) = rest.split_at(len);
        let (mut new_flows, mut new_kept) = (self.flows.clone(), self.kept.clone());
        if !(new_flows.resume(flows) && new_kept.resume(kept)) {
            return false;
        }
        (self.flows, self.kept) = (new_flows, new_kept);
        true
    }
}

/// The learning engine and what it needs to start again: its packs, and the signal-to-word
/// bindings of the mapping, set (again) once the screens have read the mapping.
pub(crate) struct LearningSide {
    pub engine: kyubi_learning::Learning,
    packs: Vec<kyubi_learning::Pack>,
    max_versions: usize,
    /// New bindings to start the engine again with (rebuilt from the logs).
    pending: Option<std::collections::HashMap<(String, String), String>>,
}

/// The read sides and their follower thread.
pub(crate) struct ScreenReads {
    sides: RwLock<Sides>,
    /// The learning engine, followed on its own (it starts again when the mapping changes).
    learning: RwLock<LearningSide>,
    /// From the write gateway's own log, when this box has one.
    writes: RwLock<WriteSide>,
}

impl ScreenReads {
    /// Start following the raw log for this configuration; the thread ends when `stop` closes.
    ///
    /// # Errors
    /// The settings cannot be read or the thread cannot start.
    pub(crate) fn start(
        config: &Path,
        log: kyubi_core::LogId,
        write_dir: Option<std::path::PathBuf>,
        screens: &crate::front_door::Screens,
        stop: mpsc::Receiver<()>,
        owners: &kyubi_core::KindOwners,
    ) -> anyhow::Result<Arc<Self>> {
        let owners = owners.clone();
        let refresh = Duration::from_millis(screens.refresh_ms.get());
        let page = kyubi_core::Limit::new(
            u32::try_from(screens.follow_records.get()).unwrap_or(u32::MAX),
        )?;
        let (flows, writes): (FlowSettings, WriteSettings) = (screens.flows, screens.writes);
        let packs = crate::front_door_learning::packs(config);
        let max_versions = screens.learning_versions.get();
        let scan = screens.scan_records.get();
        // The gateway's settings: its ledger capacity bounds the signatures kept beside it.
        let policy = kyubi_collector::settings::effective(config)?;
        let reads = Arc::new(Self {
            learning: RwLock::new(LearningSide {
                engine: kyubi_learning::Learning::new(
                    packs.clone(),
                    std::collections::HashMap::new(),
                    max_versions,
                ),
                packs,
                max_versions,
                pending: None,
            }),
            sides: RwLock::new(Sides {
                flows: Flows::new(flows),
                kept: Kept::new(log),
            }),
            writes: RwLock::new(WriteSide::new(writes, policy.gateway.ledger_capacity)),
        });
        let dir = kyubi_collector::log_view::log_dir(config, None);
        let worker = Arc::downgrade(&reads);
        let config = config.to_owned();
        let keep = Duration::from_millis(screens.resume_keep_ms.get());
        std::thread::Builder::new()
            .name("screen-reads".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() else {
                    return;
                };
                let mut reader = None;
                let mut follower = Follower::default();
                let mut write_reader = None;
                let mut write_follower = Follower::default();
                let mut learning_follower = Follower::default();
                let mut bookmark = crate::front_door_resume::Bookmark::new(&config, "reads", keep);
                loop {
                    if reader.is_none() {
                        reader = kyubi_collector::log_view::open_with_policy(
                            &dir,
                            policy.storage,
                            &owners,
                        )
                        .ok();
                        if let Some(reader) = &reader {
                            learning_follower =
                                runtime.block_on(crate::front_door_resume::newest(reader, scan));
                            if let Some(reads) = worker.upgrade()
                                && let Ok(mut sides) = reads.sides.write()
                            {
                                follower = runtime.block_on(bookmark.open(
                                    &mut *sides,
                                    reader,
                                    Follower::default(),
                                ));
                            }
                        }
                    }
                    let Some(reads) = worker.upgrade() else {
                        return;
                    };
                    let mut caught_up = true;
                    if let Some(reader) = &reader
                        && let Ok(mut sides) = reads.sides.write()
                    {
                        // A bounded page under the lock; a failed read is tried again.
                        if let Ok(step) =
                            runtime.block_on(follower.advance(&mut *sides, reader, page))
                        {
                            caught_up = step.caught_up;
                        }
                        runtime.block_on(bookmark.keep(&follower, &*sides, reader));
                    }
                    if let Some(reader) = &reader
                        && let Ok(mut learning) = reads.learning.write()
                    {
                        if let Some(bindings) = learning.pending.take() {
                            // Start again over the new bindings: the sealed results first (the
                            // learning log), then the newest `scan_records` of the raw log.
                            learning.engine = kyubi_learning::Learning::new(
                                learning.packs.clone(),
                                bindings,
                                learning.max_versions,
                            );
                            learning_follower =
                                runtime.block_on(crate::front_door_resume::newest(reader, scan));
                            match kyubi_collector::learning_log::read(&config, page) {
                                Ok(rows) => {
                                    for row in &rows {
                                        learning.engine.feed(row);
                                    }
                                }
                                Err(e) => tracing::warn!("learning: the learning log: {e:#}"),
                            }
                        }
                        if let Ok(step) = runtime.block_on(learning_follower.advance(
                            &mut learning.engine,
                            reader,
                            page,
                        )) {
                            caught_up &= step.caught_up;
                        }
                    }
                    if let Some(write_dir) = &write_dir {
                        if write_reader.is_none() {
                            write_reader = kyubi_collector::log_view::open_with_policy(
                                write_dir,
                                policy.storage,
                                &owners,
                            )
                            .ok();
                        }
                        if let Some(reader) = &write_reader
                            && let Ok(mut writes) = reads.writes.write()
                            && let Ok(step) =
                                runtime.block_on(write_follower.advance(&mut *writes, reader, page))
                        {
                            caught_up &= step.caught_up;
                        }
                    }
                    drop(reads);
                    let wait = if caught_up { refresh } else { Duration::ZERO };
                    match stop.recv_timeout(wait) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                }
            })
            .context("cannot start the screens' read sides")?;
        Ok(reads)
    }

    /// Start the learning engine again over the mapping's bindings (signal to word).
    pub(crate) fn bind(&self, bindings: std::collections::HashMap<(String, String), String>) {
        if let Ok(mut learning) = self.learning.write() {
            learning.pending = Some(bindings);
        }
    }

    /// Use the learning side under its lock.
    pub(crate) fn with_learning<T>(&self, work: impl FnOnce(&mut LearningSide) -> T) -> Option<T> {
        self.learning
            .write()
            .ok()
            .map(|mut learning| work(&mut learning))
    }

    /// Read the writes side under its lock.
    pub(crate) fn with_writes<T>(&self, read: impl FnOnce(&WriteSide) -> T) -> Option<T> {
        self.writes.read().ok().map(|writes| read(&writes))
    }

    /// Read the sides under their lock.
    pub(crate) fn with<T>(&self, read: impl FnOnce(&Sides) -> T) -> Option<T> {
        self.sides.read().ok().map(|sides| read(&sides))
    }
}
