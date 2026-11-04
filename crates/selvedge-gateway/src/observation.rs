use crate::config::Config;
use anyhow::{Result, ensure};
use selvedge_core::command::CommandObservation;
use selvedge_core::{ChannelId, EdgeId, Limit, LogId, PayloadEncoding, Record, RecordRef, SeqId};
use selvedge_wal::{Manifest, WalConfig, WalReader};
use std::collections::HashMap;
use std::sync::Arc;
pub(crate) struct Observations {
    reader: WalReader,
    cursor: Option<SeqId>,
    pub latest: HashMap<ChannelId, CommandObservation>,
    epochs: HashMap<selvedge_core::DeviceId, selvedge_core::RunId>,
}
impl Observations {
    pub fn open(config: &Config) -> Result<Self> {
        let manifest = Manifest::decode(&std::fs::read(config.raw_dir.join("MANIFEST"))?)?;
        ensure!(
            manifest.log == LogId::raw(EdgeId::new(&config.edge)?),
            "foreign raw log"
        );
        let cfg = WalConfig::builder(
            &config.raw_dir,
            manifest.log,
            manifest.mode,
            Arc::new(crate::Alarms),
        )
        .build()?;
        Ok(Self {
            reader: WalReader::open_detached(cfg)?,
            cursor: None,
            latest: HashMap::new(),
            epochs: HashMap::new(),
        })
    }
    pub fn refresh(&mut self, config: &Config) -> Result<()> {
        // Limit work per tick. The cache becomes unavailable while catching up.
        let rows = self
            .reader
            .rows_since_blocking(self.cursor, Limit::new(1000)?)?;
        for row in &rows {
            if let Record::SourceLifecycle(event) = row.record() {
                use selvedge_core::source_lifecycle::{SourceTransition, source_origin};
                if config
                    .points
                    .iter()
                    .any(|p| p.device == event.device.as_str())
                {
                    self.latest.retain(|channel, _| {
                        !config.points.iter().any(|p| {
                            p.device == event.device.as_str()
                                && p.target().is_ok_and(|t| t.id() == *channel)
                        })
                    });
                    match &event.transition {
                        SourceTransition::Opened => {
                            self.epochs.remove(&event.device);
                            if config.points.iter().any(|p| {
                                p.device == event.device.as_str()
                                    && source_origin(selvedge_core::Protocol::OpcUa, &p.endpoint)
                                        == event.origin
                            }) {
                                self.epochs.insert(
                                    event.device.clone(),
                                    selvedge_core::RunId::new(row.id().get()),
                                );
                            }
                        }
                        SourceTransition::Closed(reference)
                        | SourceTransition::Failed(reference) => {
                            ensure!(
                                &reference.log == self.reader.log() && reference.seq < row.id(),
                                "invalid source epoch reference"
                            );
                            if self
                                .epochs
                                .get(&event.device)
                                .is_some_and(|epoch| epoch.get() == reference.seq.get())
                            {
                                self.epochs.remove(&event.device);
                            }
                        }
                    }
                }
            }

            if let Record::DataGap(gap) = row.record() {
                self.latest.remove(&gap.channel);
            }
            if let Record::RawPayload(r) = row.record() {
                let channel = r.channel.id();
                if config
                    .points
                    .iter()
                    .any(|p| p.target().is_ok_and(|t| t.id() == channel))
                {
                    if self.epochs.get(&r.channel.device) == Some(&r.run)
                        && r.channel.encoding == PayloadEncoding::I16Be
                        && r.payload.as_bytes().len() == 2
                        && r.late.is_none()
                    {
                        let bytes = r.payload.as_bytes();
                        self.latest.insert(
                            channel,
                            CommandObservation {
                                record: RecordRef {
                                    log: self.reader.log().clone(),
                                    seq: row.id(),
                                },
                                channel,
                                quality: r.source_quality.map(|q| q.class),
                                value: i16::from_be_bytes([bytes[0], bytes[1]]),
                                at: r.t_wall,
                            },
                        );
                    } else {
                        self.latest.remove(&channel);
                    }
                }
            }
            self.cursor = Some(row.id());
        }
        ensure!(rows.len() < 1000, "raw reader catching up");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Point;
    use selvedge_core::source_lifecycle::{
        SourceHistory, SourceLifecycle, SourceTransition, source_origin,
    };
    use selvedge_core::{
        ActorId, DeviceId, Hash32, LogStore, MonoNs, Payload, RawReading, RunId, TimestampMs,
    };
    use selvedge_wal::{LogMode, Sealing, WalWriter};
    #[tokio::test]
    async fn readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart() {
        let temp = tempfile::tempdir().unwrap();
        let target = selvedge_core::testing::command::target();
        let config = Config {
            edge: "test-edge".into(),
            raw_dir: temp.path().join("raw"),
            write_dir: temp.path().join("write"),
            pki_dir: temp.path().join("pki"),
            kill_switch: temp.path().join("kill"),
            acknowledge_insecure_simulator: true,
            broker_host: "127.0.0.1".into(),
            broker_port: 1883,
            gateway_user: "gateway".into(),
            password_env: "TEST_PASSWORD".into(),
            requesters: vec!["consumer-a".into()],
            approvers: vec!["operator-b".into()],
            points: vec![Point {
                alias: "point".into(),
                device: target.device.to_string(),
                endpoint: "opc.tcp://127.0.0.1:50000".into(),
                address: target.address.to_string(),
                minimum: -100,
                maximum: 100,
                max_step: 10,
                ttl_ms: 1000,
                observation_age_ms: 1000,
                write_timeout_ms: 1000,
                confirmation_timeout_ms: 1000,
            }],
        };
        let log = LogId::raw(EdgeId::new(&config.edge).unwrap());
        let cfg = WalConfig::builder(
            &config.raw_dir,
            log.clone(),
            LogMode::Sealing,
            Arc::new(crate::Alarms),
        )
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let event = |endpoint: &str, transition| {
            Record::SourceLifecycle(SourceLifecycle {
                by: ActorId::new("run").unwrap(),
                device: DeviceId::new("opc-plc").unwrap(),
                origin: source_origin(selvedge_core::Protocol::OpcUa, endpoint),
                selected: Hash32::from_bytes([1; 32]),
                history: SourceHistory::Legacy,
                at: TimestampMs::new(100),
                transition,
            })
        };
        let reading = |epoch| {
            Record::RawPayload(RawReading {
                channel: target.clone(),
                payload: Payload::from(42_i16.to_be_bytes().to_vec()),
                run: RunId::new(epoch),
                t_wall: TimestampMs::new(101),
                t_mono: MonoNs::new(1),
                t_origin: None,
                source_id: None,
                source_quality: None,
                late: None,
            })
        };
        // Legacy unbound data cannot authorize a write.
        writer.append(vec![reading(1)]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        let mut view = Observations::open(&config).unwrap();
        view.refresh(&config).unwrap();
        assert!(view.latest.is_empty());
        let correct = &config.points[0].endpoint;
        let opened = writer
            .append(vec![event(correct, SourceTransition::Opened)])
            .await
            .unwrap()[0]
            .id();
        writer.append(vec![reading(opened.get())]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert_eq!(view.latest[&target.id()].value, 42);
        // A gateway restart reconstructs the same binding from the raw chain.
        view = Observations::open(&config).unwrap();
        view.refresh(&config).unwrap();
        assert_eq!(view.latest.len(), 1);
        writer
            .append(vec![
                event(
                    correct,
                    SourceTransition::Closed(RecordRef {
                        log: log.clone(),
                        seq: opened,
                    }),
                ),
                reading(opened.get()),
            ])
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert!(view.latest.is_empty());
        let wrong = writer
            .append(vec![event(
                "opc.tcp://127.0.0.1:50001",
                SourceTransition::Opened,
            )])
            .await
            .unwrap()[0]
            .id();
        writer.append(vec![reading(wrong.get())]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert!(view.latest.is_empty());
        let next = writer
            .append(vec![event(correct, SourceTransition::Opened)])
            .await
            .unwrap()[0]
            .id();
        writer.append(vec![reading(opened.get())]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert!(
            view.latest.is_empty(),
            "old epoch rejected even at same endpoint"
        );
        writer.append(vec![reading(next.get())]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert_eq!(view.latest.len(), 1);
        writer
            .append(vec![event(
                correct,
                SourceTransition::Failed(RecordRef {
                    log: log.clone(),
                    seq: next,
                }),
            )])
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert!(view.latest.is_empty());
        writer.close().await.unwrap();
        let rows = view
            .reader
            .rows_since_blocking(None, Limit::new(100).unwrap())
            .unwrap();
        assert!(selvedge_core::verify(&log, rows).unwrap().is_some());
    }
}
