use crate::config::{Config, PointRules as _};
use anyhow::{Result, ensure};
use kyubi_command_contract::command::CommandObservation;
use kyubi_core::{ChannelId, EdgeId, Limit, LogId, Record, RecordRef, SeqId};
use kyubi_wal::{Manifest, WalConfig, WalReader};
use std::collections::HashMap;
use std::sync::Arc;
pub(crate) struct Observations {
    reader: WalReader,
    cursor: Option<SeqId>,
    rows: std::num::NonZeroU32,
    pub latest: HashMap<ChannelId, CommandObservation>,
    /// Business records the reader recorded for a business point: (point alias, the record's
    /// id) to where it is sealed. Bounded by the `business_limits.created_ids` setting.
    pub created: HashMap<(String, String), RecordRef>,
    // Private catch-up state is never used for command authorization.
    retained: HashMap<ChannelId, CommandObservation>,
    epochs: HashMap<kyubi_core::DeviceId, kyubi_core::RunId>,
    /// Channels read beside the points' own (a handshake's permissive), each with its device.
    extra: HashMap<ChannelId, String>,
}
impl Observations {
    #[cfg(test)]
    pub fn open(config: &Config) -> Result<Self> {
        Self::open_with_settings(
            config,
            Default::default(),
            Default::default(),
            &Default::default(),
        )
    }
    pub fn open_with_settings(
        config: &Config,
        policy: kyubi_adapter_contract::configuration::GatewayPolicy,
        storage: kyubi_adapter_contract::configuration::StoragePolicy,
        owners: &kyubi_core::KindOwners,
    ) -> Result<Self> {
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
        .plaintext("the gateway process holds no site cipher")
        .policy(storage)
        .owners(owners.clone())
        .build()?;
        Ok(Self {
            reader: WalReader::open_detached(cfg)?,
            cursor: None,
            rows: policy.observation_rows,
            latest: HashMap::new(),
            created: HashMap::new(),
            retained: HashMap::new(),
            epochs: HashMap::new(),
            extra: HashMap::new(),
        })
    }
    /// Also read these channels (each on its device), as the signed policy names them now.
    pub fn watch_also(&mut self, extra: HashMap<ChannelId, String>) {
        self.retained
            .retain(|channel, _| !self.extra.contains_key(channel) || extra.contains_key(channel));
        self.extra = extra;
    }
    pub fn refresh(&mut self, config: &Config) -> Result<()> {
        self.latest.clear();
        // The head before the read: the rows come from a snapshot at or after it, and a record
        // sealed while they are read (another device's reading) is the next refresh's, not a
        // reason to call this one behind.
        let before = self.reader.durable_head()?.map(|head| head.id());
        // Limit work per tick. The cache becomes unavailable while catching up.
        let rows = self
            .reader
            .rows_since_blocking(self.cursor, Limit::new(self.rows.get())?)?;
        for row in &rows {
            if let Record::SourceLifecycle(event) = row.record()
                && !matches!(
                    event.transition,
                    kyubi_core::source_lifecycle::SourceTransition::ReadFailed { .. }
                        | kyubi_core::source_lifecycle::SourceTransition::StillDown { .. }
                        | kyubi_core::source_lifecycle::SourceTransition::Recovered { .. }
                        | kyubi_core::source_lifecycle::SourceTransition::Revised
                )
            {
                use kyubi_core::source_lifecycle::{SourceTransition, source_origin};
                if config
                    .points
                    .iter()
                    .any(|p| p.device == event.device.as_str())
                {
                    let extra = &self.extra;
                    self.retained.retain(|channel, _| {
                        !config.points.iter().any(|p| {
                            p.device == event.device.as_str()
                                && p.watches(config.adapter_of(p), channel)
                        }) && extra
                            .get(channel)
                            .is_none_or(|device| device != event.device.as_str())
                    });
                    match &event.transition {
                        SourceTransition::ReadFailed { .. }
                        | SourceTransition::StillDown { .. }
                        | SourceTransition::Recovered { .. }
                        | SourceTransition::Revised => {}
                        SourceTransition::Opened => {
                            self.epochs.remove(&event.device);
                            if config.points.iter().any(|p| {
                                p.device == event.device.as_str()
                                    && source_origin(config.adapter_of(p), &p.endpoint)
                                        == event.origin
                            }) {
                                self.epochs.insert(
                                    event.device.clone(),
                                    kyubi_core::RunId::new(row.id().get()),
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
                self.retained.remove(&gap.channel);
            }
            if let Some(Ok(business)) = row.open::<kyubi_business::business::BusinessObservation>()
                && business.operation == kyubi_adapter_contract::submission::Operation::Upsert
                && business.validate().is_ok()
            {
                let identity = &business.identity;
                for point in &config.points {
                    if point.record.as_ref().is_some_and(|b| {
                        b.scope == identity.scope.as_str()
                            && b.instance == identity.instance.as_str()
                            && b.entity_kind == identity.entity_kind.as_str()
                    }) {
                        let capacity = config.business_limits.map_or(0, |l| l.created_ids.get());
                        if self.created.len() >= capacity
                            && let Some(oldest) = self.created.keys().next().cloned()
                        {
                            // Only ids awaited within a settle time matter; one lost here ends
                            // as not reached, never as reached.
                            self.created.remove(&oldest);
                        }
                        self.created.insert(
                            (
                                point.alias.clone(),
                                identity.external_id.as_str().to_owned(),
                            ),
                            RecordRef {
                                log: self.reader.log().clone(),
                                seq: row.id(),
                            },
                        );
                    }
                }
            }
            if let Some(r) = kyubi_observation_contract::latest(row.record())? {
                let channel = r.channel.id();
                if self.extra.contains_key(&channel)
                    || config
                        .points
                        .iter()
                        .any(|p| p.watches(config.adapter_of(p), &channel))
                {
                    // The reading's value in its own encoding, the same value model a command
                    // seals: a read-back matches only the exact value.
                    let value = r
                        .channel
                        .encoding
                        .decode_scalar(r.payload.as_bytes())
                        .and_then(|v| {
                            kyubi_command_contract::command::value::raw(r.channel.encoding, v)
                        });
                    if let Some(value) = value
                        && self.epochs.get(&r.channel.device) == Some(&r.run)
                        && r.late.is_none()
                    {
                        self.retained.insert(
                            channel,
                            CommandObservation {
                                record: RecordRef {
                                    log: self.reader.log().clone(),
                                    seq: row.id(),
                                },
                                channel,
                                quality: r.source_quality.map(|q| q.class),
                                value,
                                at: r.t_wall,
                            },
                        );
                    } else {
                        self.retained.remove(&channel);
                    }
                }
            }
            self.cursor = Some(row.id());
        }
        // An exact full page can already reach the head. Keep private accumulated
        // evidence across pages, and publish it only once the verified head is caught up:
        // the cursor reached the head as it was before the read, and is not past the head now.
        let after = self.reader.durable_head()?.map(|head| head.id());
        if !caught_up(before, self.cursor, after) {
            self.latest.clear();
            return Err(anyhow::anyhow!("raw reader catching up"));
        }
        self.latest = self.retained.clone();
        Ok(())
    }
}

/// Whether a read is caught up: its cursor reached the head as it was before the read (rows
/// sealed during the read are the next read's), and is not past the head after it (a head that
/// went back is never trusted).
fn caught_up(before: Option<SeqId>, cursor: Option<SeqId>, after: Option<SeqId>) -> bool {
    before <= cursor && cursor <= after
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Point;
    use kyubi_core::source_lifecycle::{
        SourceHistory, SourceLifecycle, SourceTransition, source_origin,
    };
    use kyubi_core::{
        ActorId, DeviceId, Hash32, LogStore, MonoNs, Payload, RawReading, RunId, TimestampMs,
    };
    use kyubi_wal::{LogMode, Sealing, WalWriter};
    #[tokio::test]
    async fn reporting_readback_is_bound_to_the_configured_endpoint_and_open_epoch_across_restart()
    {
        let temp = tempfile::tempdir().unwrap();
        let mut target = kyubi_command_contract::testing::target();
        target.adapter = "opcua".into();
        let declaration = kyubi_adapter_contract::adapter_write::Declaration {
            adapter: Some("opcua".into()),
            frame_bytes: std::num::NonZeroUsize::MIN,
            open_ms: std::num::NonZeroU64::MIN,
        };
        let launch = crate::config::Launch {
            owner: "driver".into(),
            spec: kyubi_process::ProcessSpec {
                executable: "/nonexistent".into(),
                arguments: Vec::new(),
                environment: Default::default(),
                checked: Vec::new(),
            },
            declaration,
        };
        let config = Config {
            fence_file: None,
            lease: None,
            peer_write_log: None,
            resolved_operating: None,
            launches: Some(crate::config::Launches {
                driver: launch.clone(),
                intake: launch,
                business: None,
            }),
            business_driver: None,
            business_limits: None,
            driver: crate::config::DriverPin {
                credentials: Vec::new(),
                adapter: "driver".into(),
                version: "1".into(),
                digest: "d".into(),
                settings: None,
            },
            intake: crate::config::IntakePin {
                adapter: "intake".into(),
                version: "1".into(),
                digest: "i".into(),
                settings: toml::Table::new(),
            },
            edge: "test-edge".into(),
            raw_dir: temp.path().join("raw"),
            write_dir: temp.path().join("write"),
            packages: temp.path().join("packages"),
            driver_dir: temp.path().join("drivers"),
            kill_switch: temp.path().join("kill"),
            approval_policy: temp.path().join("approval.json"),
            acknowledge_insecure_simulator: true,
            gateway_user: "gateway".into(),
            username: "env:TEST_USERNAME".into(),
            password: "env:TEST_PASSWORD".into(),
            points: vec![Point {
                alias: "point".into(),
                device: target.device.to_string(),
                endpoint: "opc.tcp://127.0.0.1:50000".into(),
                address: target.address.to_string(),
                datatype: "i16be".into(),
                unit: None,
                minimum: -100.0,
                maximum: 100.0,
                max_step: 10.0,
                ttl_ms: 1000,
                observation_age_ms: 1000,
                write_timeout_ms: 1000,
                confirmation_timeout_ms: 1000,
                writes_per_s: 4,
                pv: None,
                pv_datatype: None,
                tolerance: 0.0,
                settle_ms: 0,
                alarm_not_reached: false,
                record: None,
                resolution: None,
                deadband: 0.0,
                readback_tolerance: None,
            }],
        };
        let log = LogId::raw(EdgeId::new(&config.edge).unwrap());
        let cfg = WalConfig::builder(
            &config.raw_dir,
            log.clone(),
            LogMode::Sealing,
            Arc::new(crate::Alarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let event = |endpoint: &str, transition| {
            Record::SourceLifecycle(SourceLifecycle {
                by: ActorId::new("run").unwrap(),
                device: DeviceId::new("opc-plc").unwrap(),
                origin: source_origin("opcua", endpoint),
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
        // A one-record budget must accumulate privately, never expose a partial
        // cache, and become ready even when the final page exactly fills the budget.
        let policy = kyubi_adapter_contract::configuration::GatewayPolicy {
            observation_rows: std::num::NonZeroU32::new(1).unwrap(),
            ..Default::default()
        };
        let mut limited = Observations::open_with_settings(
            &config,
            policy,
            Default::default(),
            &Default::default(),
        )
        .unwrap();
        for _ in 0..2 {
            assert!(limited.refresh(&config).is_err());
            assert!(limited.latest.is_empty());
        }
        limited.refresh(&config).unwrap();
        assert_eq!(limited.latest[&target.id()].value, 42);
        // A fold receipt is a new, independent observation, never a reuse of baseline time.
        let Record::RawPayload(mut latest) = reading(opened.get()) else {
            panic!("fixture")
        };
        latest.t_wall = TimestampMs::new(102);
        latest.t_mono = MonoNs::new(2);
        let mut receipt = kyubi_observation_contract::testing::receipt(latest, 12);
        receipt.baseline = view.latest[&target.id()].record.seq;
        let receipt_id = writer
            .append(vec![Record::of(&receipt).unwrap()])
            .await
            .unwrap()[0]
            .id();
        writer.record_acked_head().await.unwrap();
        view.refresh(&config).unwrap();
        assert_eq!(view.latest[&target.id()].record.seq, receipt_id);
        assert_eq!(view.latest[&target.id()].at, TimestampMs::new(102));
        // Health pulses never create a new epoch or erase already sealed readback.
        for transition in [
            SourceTransition::StillDown {
                cause: kyubi_core::GapCause::Disconnected,
                since: TimestampMs::new(100),
                attempts: 3,
            },
            SourceTransition::Recovered {
                since: TimestampMs::new(100),
            },
        ] {
            writer
                .append(vec![event(correct, transition)])
                .await
                .unwrap();
            writer.record_acked_head().await.unwrap();
            view.refresh(&config).unwrap();
            assert_eq!(view.latest[&target.id()].value, 42);
        }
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
        assert!(kyubi_core::verify(&log, rows).unwrap().is_some());
    }

    #[test]
    fn a_record_sealed_during_the_read_leaves_the_read_caught_up() {
        let seq = |n: u64| Some(SeqId::new(n).unwrap());
        // Read to 5 while another device's reading made the head 6: caught up as of the read.
        assert!(caught_up(seq(5), seq(5), seq(6)));
        assert!(caught_up(seq(5), seq(6), seq(6)));
        assert!(caught_up(None, None, None));
        assert!(caught_up(None, seq(1), seq(1)));
        // A page that stopped short of the head before the read is still catching up.
        assert!(!caught_up(seq(5), seq(4), seq(6)));
        assert!(!caught_up(seq(1), None, seq(1)));
        // A head that went back behind the cursor is never trusted.
        assert!(!caught_up(seq(5), seq(5), seq(4)));
    }
}
