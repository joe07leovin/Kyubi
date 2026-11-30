//! Host-owned outage accounting. Time is supplied by the caller for deterministic checks.
use kyubi_core::{ChannelId, DataGap, GapCause, TimestampMs, source_lifecycle::SourceTransition};
use std::{collections::BTreeSet, num::NonZeroU64};

struct Loss {
    cause: GapCause,
    since: TimestampMs,
    attempts: u64,
    next: u64,
    recovered: bool,
}

pub(crate) struct Outages {
    interval: NonZeroU64,
    loss: Option<Loss>,
    open: BTreeSet<ChannelId>,
}
impl Outages {
    pub fn new(interval: NonZeroU64) -> Self {
        Self {
            interval,
            loss: None,
            open: BTreeSet::new(),
        }
    }
    pub fn loss(
        &mut self,
        cause: GapCause,
        at: TimestampMs,
        elapsed: u64,
        channels: impl IntoIterator<Item = (ChannelId, TimestampMs)>,
    ) -> Vec<DataGap> {
        if let Some(loss) = self.loss.as_mut().filter(|loss| !loss.recovered) {
            loss.attempts = loss.attempts.saturating_add(1);
            return Vec::new();
        }
        self.loss = Some(Loss {
            cause,
            since: at,
            attempts: 1,
            next: elapsed.saturating_add(self.interval.get()),
            recovered: false,
        });
        channels
            .into_iter()
            .filter_map(|(channel, last_seen)| {
                self.open.insert(channel).then_some(DataGap {
                    channel,
                    cause,
                    last_seen,
                    detected_at: at,
                    lost: None,
                })
            })
            .collect()
    }
    pub fn heartbeat(&mut self, elapsed: u64) -> Option<SourceTransition> {
        let loss = self.loss.as_mut()?;
        if loss.recovered || elapsed < loss.next {
            return None;
        }
        loss.next = elapsed.saturating_add(self.interval.get());
        Some(SourceTransition::StillDown {
            cause: loss.cause,
            since: loss.since,
            attempts: loss.attempts,
        })
    }
    pub fn reading(&mut self, channel: ChannelId) -> Option<SourceTransition> {
        self.open.remove(&channel);
        let loss = self.loss.as_mut().filter(|loss| !loss.recovered)?;
        loss.recovered = true;
        Some(SourceTransition::Recovered { since: loss.since })
    }
    pub fn since(&self) -> Option<TimestampMs> {
        self.loss
            .as_ref()
            .filter(|loss| !loss.recovered)
            .map(|loss| loss.since)
    }
    pub fn next(&self) -> Option<u64> {
        self.loss
            .as_ref()
            .filter(|loss| !loss.recovered)
            .map(|loss| loss.next)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    fn channels() -> Vec<(ChannelId, TimestampMs)> {
        (0..1000)
            .map(|n| {
                let channel = kyubi_adapter_contract::adapter_source::WireChannel {
                    protocol: kyubi_adapter_contract::adapter_source::WireProtocol {
                        namespace: "fixture".into(),
                    },
                    address: n.to_string(),
                    encoding: "bytes".into(),
                    settings: Default::default(),
                }
                .source_channel(&kyubi_core::DeviceId::new("fixture").unwrap())
                .unwrap();
                (channel.id(), TimestampMs::new(10))
            })
            .collect()
    }
    #[tokio::test]
    async fn thousand_channels_repeated_loss_has_bounded_evidence_and_individual_recovery() {
        let channels = channels();
        let mut state = Outages::new(1000.try_into().unwrap());
        let mut gaps = Vec::new();
        let mut beats = Vec::new();
        for elapsed in (0..=60000).step_by(100) {
            gaps.extend(state.loss(
                if elapsed == 0 {
                    GapCause::Silence
                } else {
                    GapCause::Disconnected
                },
                TimestampMs::new(100 + elapsed as i64),
                elapsed,
                channels.clone(),
            ));
            beats.extend(state.heartbeat(elapsed));
        }
        assert_eq!(gaps.len(), 1000);
        assert_eq!(beats.len(), 60);
        assert!(
            gaps.iter()
                .all(|g| g.cause == GapCause::Silence && g.last_seen == TimestampMs::new(10))
        );
        assert!(matches!(
            beats.last(),
            Some(SourceTransition::StillDown {
                cause: GapCause::Silence,
                attempts: 601,
                ..
            })
        ));
        use kyubi_core::{
            LogStore, Record,
            source_lifecycle::{SourceHistory, SourceLifecycle},
        };
        struct Alarms;
        impl kyubi_core::AlarmSink for Alarms {
            fn raise(&self, _: kyubi_core::Alarm) {}
        }
        let directory = tempfile::tempdir().unwrap();
        let config = kyubi_wal::WalConfig::builder(
            directory.path(),
            kyubi_core::LogId::raw(kyubi_core::EdgeId::new("outage-test").unwrap()),
            kyubi_wal::LogMode::Sealing,
            std::sync::Arc::new(Alarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(config)
            .await
            .unwrap();
        let mut records = gaps
            .iter()
            .cloned()
            .map(Record::DataGap)
            .collect::<Vec<_>>();
        records.extend(beats.iter().cloned().map(|transition| {
            Record::SourceLifecycle(SourceLifecycle {
                by: kyubi_core::ActorId::new("fixture").unwrap(),
                device: kyubi_core::DeviceId::new("fixture").unwrap(),
                origin: kyubi_core::Hash32::from_bytes([1; 32]),
                selected: kyubi_core::Hash32::from_bytes([2; 32]),
                history: SourceHistory::Legacy,
                at: TimestampMs::new(60100),
                transition,
            })
        }));
        let mut sealed = 0;
        for chunk in records.chunks(64) {
            for envelope in writer.append(chunk.to_vec()).await.unwrap() {
                assert_eq!(
                    kyubi_core::Envelope::decode(&envelope.to_bytes()).unwrap(),
                    envelope
                );
                sealed += 1;
            }
        }
        assert_eq!(
            sealed, 1060,
            "1000 gaps plus exactly 60 source-wide heartbeats are sealed"
        );
        assert!(matches!(
            state.reading(channels[0].0),
            Some(SourceTransition::Recovered { .. })
        ));
        assert!(state.since().is_none());
        assert!(
            state.heartbeat(70000).is_none(),
            "first good reading ends source outage"
        );
        for (channel, _) in &channels[1..channels.len() - 1] {
            assert!(state.reading(*channel).is_none());
        }
        // The final channel never returns; its original gap must stay open.
        assert!(state.reading(channels[0].0).is_none());
        assert!(state.heartbeat(120000).is_none());
        let next = state.loss(
            GapCause::Disconnected,
            TimestampMs::new(120000),
            120000,
            channels.clone(),
        );
        assert_eq!(
            next.len(),
            999,
            "a later outage seals gaps for returned channels, leaving the missing channel's original gap"
        );
        assert!(
            !next
                .iter()
                .any(|gap| gap.channel == channels.last().unwrap().0)
        );
        let second = next.into_iter().map(Record::DataGap).collect::<Vec<_>>();
        let mut second_sealed = 0;
        for batch in second.chunks(64) {
            second_sealed += writer.append(batch.to_vec()).await.unwrap().len();
        }
        assert_eq!(second_sealed, 999);
        writer.close().await.unwrap();
    }
}
