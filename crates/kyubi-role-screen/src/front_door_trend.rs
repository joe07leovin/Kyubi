//! The trend read side behind the door: a `kyubi-trend` thread follows the sealed log through the
//! shared follower (the same one the profiler uses) and keeps the buckets; a trend query reads
//! them. It starts where the last run kept it, else from the log's first record (audit N11). Settings: config/trend.toml or the site's copy.

use std::path::Path;
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use anyhow::Context as _;
use kyubi_engine_api as api;
use kyubi_profiler::read::Follower;
use kyubi_trend::{Query, Refused, Settings, Signal, Trends};

/// The read side and its follower thread.
pub(crate) struct TrendSide {
    trends: RwLock<Trends>,
}

impl TrendSide {
    /// Start following the log for this configuration; the thread ends when `stop` closes.
    ///
    /// # Errors
    /// The trend settings are not valid, or the thread cannot start.
    pub(crate) fn start(
        config: &Path,
        refresh: Duration,
        page: kyubi_core::Limit,
        stop: mpsc::Receiver<()>,
        owners: &kyubi_core::KindOwners,
    ) -> anyhow::Result<Arc<Self>> {
        let owners = owners.clone();
        let settings = Settings::for_config(config).map_err(anyhow::Error::msg)?;
        let side = Arc::new(Self {
            trends: RwLock::new(Trends::new(settings)),
        });
        let policy = kyubi_collector::settings::effective(config)?;
        let dir = kyubi_collector::log_view::log_dir(config, None);
        let worker = Arc::downgrade(&side);
        let config = config.to_owned();
        let keep = crate::front_door_resume::KEEP_EVERY;
        std::thread::Builder::new()
            .name("kyubi-trend".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() else {
                    return;
                };
                let mut reader = None;
                let mut follower = Follower::default();
                let mut bookmark = crate::front_door_resume::Bookmark::new(&config, "trend", keep);
                loop {
                    if reader.is_none() {
                        reader = kyubi_collector::log_view::open_with_policy(
                            &dir,
                            policy.storage,
                            &owners,
                        )
                        .ok();
                        if let (Some(reader), Some(side)) = (&reader, worker.upgrade())
                            && let Ok(mut trends) = side.trends.write()
                        {
                            follower = runtime.block_on(bookmark.open(
                                &mut *trends,
                                reader,
                                Follower::default(),
                            ));
                        }
                    }
                    let Some(side) = worker.upgrade() else {
                        return;
                    };
                    let mut caught_up = true;
                    if let Some(reader) = &reader
                        && let Ok(mut trends) = side.trends.write()
                    {
                        // A bounded page under the lock; a failed read changes nothing and is
                        // tried again on the next turn.
                        if let Ok(step) =
                            runtime.block_on(follower.advance(&mut *trends, reader, page))
                        {
                            caught_up = step.caught_up;
                        }
                        runtime.block_on(bookmark.keep(&follower, &*trends, reader));
                    }
                    drop(side);
                    let wait = if caught_up { refresh } else { Duration::ZERO };
                    match stop.recv_timeout(wait) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                }
            })
            .context("cannot start the trend read side")?;
        Ok(side)
    }

    /// Answer a trend query from the read side, or refuse it with the API's fixed words.
    pub(crate) fn look(
        &self,
        signals: &[api::SignalRef],
        from_ms: i64,
        to_ms: i64,
        points: std::num::NonZeroUsize,
    ) -> Result<api::TrendView, api::Error> {
        let points = u32::try_from(points.get()).map_err(|_| api::Error::Budget)?;
        let trends = self.trends.read().map_err(|_| api::Error::Unavailable)?;
        let longest = trends.settings().limits.max_name_bytes;
        let signals = signals
            .iter()
            .map(|s| Signal::checked(&s.source, &s.address, longest))
            .collect::<Result<Vec<_>, _>>()
            .map_err(refused)?;
        let answers = trends
            .query(&Query {
                signals,
                from_ms,
                to_ms,
                points,
            })
            .map_err(refused)?;
        Ok(api::TrendView {
            series: answers
                .into_iter()
                .map(|a| api::TrendSeries {
                    signal: api::SignalRef {
                        source: a.signal.source,
                        address: a.signal.point,
                    },
                    width_ms: a.width_ms,
                    buckets: a
                        .buckets
                        .into_iter()
                        .map(|b| api::TrendBucket(b.start_ms, b.min, b.max, b.avg, b.last, b.count))
                        .collect(),
                })
                .collect(),
        })
    }

    #[cfg(test)]
    pub(crate) fn signals(&self) -> usize {
        self.trends.read().map(|t| t.signals()).unwrap_or(0)
    }
}

/// The read side's refusal as the API's fixed error vocabulary: never its text.
fn refused(refused: Refused) -> api::Error {
    match refused {
        Refused::NoSignals | Refused::BadSignal | Refused::EmptyRange => api::Error::InvalidRequest,
        Refused::UnknownSignal { .. } => api::Error::NotFound,
        Refused::TooManySignals { .. } | Refused::RangeTooLong { .. } | Refused::Points { .. } => {
            api::Error::Budget
        }
    }
}
